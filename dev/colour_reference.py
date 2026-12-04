#!/usr/bin/env python3
"""IO-044: Numa's colour against RawTherapee's, as CIEDE2000 per file and make.

    dev/colour_reference.py NUMA_DIR RT_DIR OUT_DIR FILE...

NUMA_DIR holds what `tests/colour_reference.rs` wrote; RT_DIR the 16-bit TIFFs
rawtherapee-cli wrote with `dev/colour-reference.pp3` (camera matrix, camera
white balance, no curve, ProPhoto primaries on the sRGB curve). RawTherapee's
frame is brought to the grid's scale and lined up with Numa's (the two crop
differently), and both are compared in boxes of 8 x 8 grid cells, about 40
pixels, with RawTherapee's exposure scaled to Numa's, leaving out boxes that
clip, are near black or straddle an edge.
Writes `table.tsv` and, per file, the two side by side with a map of the
difference.
"""

import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image

PROPHOTO_TO_XYZ = np.array([[0.7976749, 0.1351917, 0.0313534], [0.2880402, 0.7118741, 0.0000857], [0.0, 0.0, 0.8252100]])
D50 = np.array([0.96422, 1.0, 0.82521])
XYZ_D50_TO_SRGB = np.array([[3.1338561, -1.6168667, -0.4906146], [-0.9787684, 1.9161415, 0.0334540], [0.0719453, -0.2289914, 1.4052427]])

BOX = 8
KINDS = ("matrix", "auto", "plain", "single")

def numa(path):
    data = path.read_bytes()
    head, rest = data.split(b"\n", 1)
    w, h, full_w, full_h = map(int, head.split())
    values = np.frombuffer(rest, dtype="<f4")
    return values[: w * h * 3].reshape(h, w, 3).astype(np.float64), values[w * h * 3 :].reshape(h, w).astype(np.float64), (full_w, full_h)

def pool(image, h, w, op=np.add):
    ys = (np.arange(h + 1) * image.shape[0]) // h
    xs = (np.arange(w + 1) * image.shape[1]) // w
    out = op.reduceat(op.reduceat(image, ys[:-1], axis=0), xs[:-1], axis=1)
    if op is np.add:
        counts = np.outer(np.diff(ys), np.diff(xs))
        out = out / (counts[..., None] if out.ndim == 3 else counts)
    return out

def rawtherapee(tif, full):
    size = subprocess.run(["magick", "identify", "-format", "%w %h", str(tif)], capture_output=True, text=True, check=True).stdout
    tw, th = map(int, size.split())
    raw = subprocess.run(["magick", str(tif), "-depth", "16", "-endian", "LSB", "rgb:-"], capture_output=True, check=True).stdout
    encoded = np.frombuffer(raw, dtype="<u2").reshape(th, tw, 3) / 65535.0
    linear = np.where(encoded <= 0.04045, encoded / 12.92, ((encoded + 0.055) / 1.055) ** 2.4)
    return linear, encoded.max(axis=2), tw, th

def lined_up(mean, ref, ref_high, shift=None):
    """The overlap of the two grids, RawTherapee's moved by the shift that
    lines its luminance up best with Numa's."""
    a = np.log(np.maximum((mean @ PROPHOTO_TO_XYZ.T)[..., 1], 1e-5))
    b = np.log(np.maximum((ref @ PROPHOTO_TO_XYZ.T)[..., 1], 1e-5))
    h, w = min(a.shape[0], b.shape[0]), min(a.shape[1], b.shape[1])
    best = (-np.inf, 0, 0) if shift is None else (0, *shift)
    reach = 30 if shift is None else -1
    core_a = a[reach : h - reach, reach : w - reach]
    core_a = core_a - core_a.mean()
    for dy in range(-reach, reach + 1) if shift is None else ():
        for dx in range(-reach, reach + 1):
            core_b = b[reach + dy : h - reach + dy, reach + dx : w - reach + dx]
            if core_b.shape != core_a.shape:
                continue
            score = np.mean(core_a * (core_b - core_b.mean())) / (core_b.std() + 1e-9)
            if score > best[0]:
                best = (score, dy, dx)
    _, dy, dx = best
    ys_a, ys_b = (slice(max(0, -dy), None), slice(max(0, dy), None))
    xs_a, xs_b = (slice(max(0, -dx), None), slice(max(0, dx), None))
    a_part, b_part, high_part = mean[ys_a, xs_a], ref[ys_b, xs_b], ref_high[ys_b, xs_b]
    hh, ww = min(a_part.shape[0], b_part.shape[0]), min(a_part.shape[1], b_part.shape[1])
    return a_part[:hh, :ww], b_part[:hh, :ww], high_part[:hh, :ww], (dy, dx)

def lab(rgb):
    xyz = rgb @ PROPHOTO_TO_XYZ.T / D50
    f = np.where(xyz > 216 / 24389, np.cbrt(xyz), (24389 / 27 * xyz + 16) / 116)
    return np.stack([116 * f[..., 1] - 16, 500 * (f[..., 0] - f[..., 1]), 200 * (f[..., 1] - f[..., 2])], axis=-1)

def de2000(a, b):
    L1, a1, b1 = a[..., 0], a[..., 1], a[..., 2]
    L2, a2, b2 = b[..., 0], b[..., 1], b[..., 2]
    C1, C2 = np.hypot(a1, b1), np.hypot(a2, b2)
    Cm = (C1 + C2) / 2
    G = 0.5 * (1 - np.sqrt(Cm**7 / (Cm**7 + 25.0**7)))
    a1p, a2p = (1 + G) * a1, (1 + G) * a2
    C1p, C2p = np.hypot(a1p, b1), np.hypot(a2p, b2)
    h1p = np.degrees(np.arctan2(b1, a1p)) % 360
    h2p = np.degrees(np.arctan2(b2, a2p)) % 360
    dL, dC = L2 - L1, C2p - C1p
    dh = h2p - h1p
    dh = np.where(dh > 180, dh - 360, np.where(dh < -180, dh + 360, dh))
    dh = np.where(C1p * C2p == 0, 0, dh)
    dH = 2 * np.sqrt(C1p * C2p) * np.sin(np.radians(dh / 2))
    Lm, Cmp = (L1 + L2) / 2, (C1p + C2p) / 2
    hs = h1p + h2p
    hm = np.where(np.abs(h1p - h2p) > 180, np.where(hs < 360, (hs + 360) / 2, (hs - 360) / 2), hs / 2)
    hm = np.where(C1p * C2p == 0, hs, hm)
    T = 1 - 0.17 * np.cos(np.radians(hm - 30)) + 0.24 * np.cos(np.radians(2 * hm)) + 0.32 * np.cos(np.radians(3 * hm + 6)) - 0.20 * np.cos(np.radians(4 * hm - 63))
    SL = 1 + 0.015 * (Lm - 50) ** 2 / np.sqrt(20 + (Lm - 50) ** 2)
    SC, SH = 1 + 0.045 * Cmp, 1 + 0.015 * Cmp * T
    RT = -2 * np.sqrt(Cmp**7 / (Cmp**7 + 25.0**7)) * np.sin(np.radians(60 * np.exp(-(((hm - 275) / 25) ** 2))))
    return np.sqrt((dL / SL) ** 2 + (dC / SC) ** 2 + (dH / SH) ** 2 + RT * (dC / SC) * (dH / SH))

def shown(rgb):
    srgb = np.clip(rgb @ PROPHOTO_TO_XYZ.T @ XYZ_D50_TO_SRGB.T, 0, 1)
    encoded = np.where(srgb <= 0.0031308, srgb * 12.92, 1.055 * srgb ** (1 / 2.4) - 0.055)
    return (encoded * 255 + 0.5).astype(np.uint8)

def compare(name, numa_dir, rt_dir, out):
    tif = rt_dir / (name + ".tif")
    if not tif.exists():
        return None
    rows = {}
    linear, encoded_high, tw, th = None, None, 0, 0
    for kind in KINDS:
        grid, grid_high, full = numa(numa_dir / f"{name}.{kind}.f32")
        h, w = grid_high.shape
        if linear is None:
            linear, encoded_high, tw, th = rawtherapee(tif, full)
            rh, rw = round(th * h / full[1]), round(tw * w / full[0])
            ref_grid, ref_grid_high = pool(linear, rh, rw), pool(encoded_high, rh, rw, np.maximum)
        mean, ref, ref_high, shift = lined_up(grid, ref_grid, ref_grid_high, rows.get("matrix", {}).get("shift"))
        ys = slice(max(0, -shift[0]), max(0, -shift[0]) + mean.shape[0])
        xs = slice(max(0, -shift[1]), max(0, -shift[1]) + mean.shape[1])
        high = grid_high[ys, xs]
        bh, bw = mean.shape[0] // BOX, mean.shape[1] // BOX
        cut = (slice(0, bh * BOX), slice(0, bw * BOX))
        mean_b, ref_b = pool(mean[cut], bh, bw), pool(ref[cut], bh, bw)
        high_b, ref_high_b = pool(high[cut], bh, bw, np.maximum), pool(ref_high[cut], bh, bw, np.maximum)
        y_numa = (mean_b @ PROPHOTO_TO_XYZ.T)[..., 1]
        y_ref = (ref_b @ PROPHOTO_TO_XYZ.T)[..., 1]
        usable = (ref_high_b < 0.98) & (y_ref > 1e-4) & (y_numa > 1e-4) & (high_b < grid_high.max() * 0.95)
        scale = np.median(y_numa[usable] / y_ref[usable])
        theirs = ref_b * scale
        lab_n, lab_r = lab(mean_b), lab(theirs)
        L_cells = lab(ref[cut] * scale)[..., 0]
        spread = pool(L_cells, bh, bw, np.maximum) - (-pool(-L_cells, bh, bw, np.maximum))
        valid = usable & (spread < 12) & (lab_r[..., 0] > 8) & (lab_r[..., 0] < 92)
        de = de2000(lab_r, lab_n)
        chroma = de2000(lab_r, np.concatenate([lab_r[..., :1], lab_n[..., 1:]], axis=-1))
        d = de[valid]
        rows[kind] = dict(
            mean=d.mean(), p95=np.percentile(d, 95), chroma=chroma[valid].mean(), n=int(valid.sum()), all=d,
            da=(lab_n[..., 1] - lab_r[..., 1])[valid].mean(), db=(lab_n[..., 2] - lab_r[..., 2])[valid].mean(),
            dL=(lab_n[..., 0] - lab_r[..., 0])[valid].mean(), scale=np.log2(scale), shift=shift,
        )
        if kind == "matrix":
            heat = np.clip(np.where(valid, de, 0) / 10, 0, 1)
            heat = (np.stack([heat, heat * 0.3, 1 - heat], -1) * 255 * valid[..., None]).astype(np.uint8)
            heat = np.repeat(np.repeat(heat, BOX, 0), BOX, 1)
            side = np.concatenate([shown(mean[cut]), shown(ref[cut] * scale), heat], axis=1)
            Image.fromarray(side).save(out / f"{name}.side.jpg", quality=88)
            score = np.where(valid, de, -1)
            y, x = np.unravel_index(np.argmax(score), score.shape)
            y0, x0 = max(0, y * BOX - 60), max(0, x * BOX - 90)
            crop = np.concatenate([shown(mean)[y0 : y0 + 120, x0 : x0 + 180], shown(ref * scale)[y0 : y0 + 120, x0 : x0 + 180]], axis=1)
            Image.fromarray(crop).resize((crop.shape[1] * 3, crop.shape[0] * 3), Image.NEAREST).save(out / f"{name}.worst.png")
    return rows

def main():
    numa_dir, rt_dir, out = map(Path, sys.argv[1:4])
    out.mkdir(parents=True, exist_ok=True)
    head = "file\t" + "\t".join(f"{kind} mean\t{kind} p95" for kind in KINDS) + "\tchroma\tda\tdb\tdL\tboxes\tRT exposure (EV)\tshift"
    lines, makes = [head], {}
    for name in sys.argv[4:]:
        rows = compare(name, numa_dir, rt_dir, out)
        if rows is None:
            print(f"{name}: no RawTherapee render")
            continue
        m = rows["matrix"]
        line = name + "\t" + "\t".join(f"{rows[k]['mean']:.2f}\t{rows[k]['p95']:.2f}" for k in KINDS)
        line += f"\t{m['chroma']:.2f}\t{m['da']:+.2f}\t{m['db']:+.2f}\t{m['dL']:+.2f}\t{m['n']}\t{m['scale']:+.2f}\t{m['shift']}"
        print(line, flush=True)
        lines.append(line)
        make = MAKES.get(name.split("-")[0].split(".")[0], name.split("-")[0])
        makes.setdefault(make, []).append(rows)
    lines += ["", "make\tfiles\t" + "\t".join(f"{kind} mean\t{kind} p95" for kind in KINDS)]
    for make, files in sorted(makes.items()):
        cells = []
        for kind in KINDS:
            every = np.concatenate([rows[kind]["all"] for rows in files])
            cells.append(f"{np.mean([rows[kind]['mean'] for rows in files]):.2f}\t{np.percentile(every, 95):.2f}")
        lines.append(f"{make}\t{len(files)}\t" + "\t".join(cells))
    print("\n".join(lines[len(lines) - len(makes) - 1 :]))
    (out / "table.tsv").write_text("\n".join(lines) + "\n")

MAKES = {"ILCE": "Sony", "EOS": "Canon", "Z": "Nikon", "Z6_3": "Nikon", "Z50_2": "Nikon", "DC": "Panasonic", "E": "Olympus/OM", "OM": "Olympus/OM",
         "K": "Pentax", "M10": "Leica", "GR": "Ricoh", "iPhone": "Apple", "Pixel": "Google", "FC4382": "DJI", "Galaxy": "Samsung", "X100S": "Fujifilm (DNG)"}

if __name__ == "__main__":
    main()
