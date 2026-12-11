#!/usr/bin/env python3
"""The first-start wizard's loops: one short video per extra, from the CC0
photographs in sources/ and what Numa's own models say about them.

    cargo run --release --example wizard_loops -- data/wizard-loops/sources <said>
    python3 data/wizard-loops/make.py <said>

Writes <name>.webm (VP9, Linux), <name>.mp4 (H.264, Apple) and <name>.jpg
(the first frame) here. Every loop ends on its first frame.
"""
import json
import math
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
SOURCES = HERE / "sources"
W, H = 480, 320
FPS = 25
SECONDS = 2.8
N = int(FPS * SECONDS)
WASH = np.array([255, 0, 0], np.float32)
FONT = "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf"

def font(size):
    try:
        return ImageFont.truetype(FONT, size)
    except OSError:
        return ImageFont.load_default()

def smooth(t):
    t = min(max(t, 0.0), 1.0)
    return t * t * (3 - 2 * t)

def ramp(t, start, end):
    """0 before start, 1 after end, eased between."""
    return smooth((t - start) / (end - start))

def bump(t, a, b, c, d):
    """Up from a to b, held, down from c to d."""
    return ramp(t, a, b) * (1 - ramp(t, c, d))

def cover(image, centre=(0.5, 0.5), zoom=1.0):
    """`image` cut to W x H around `centre` (fractions), `zoom` times closer."""
    iw, ih = image.size
    scale = max(W / iw, H / ih) * zoom
    cw, ch = W / scale, H / scale
    left = min(max(centre[0] * iw - cw / 2, 0), iw - cw)
    top = min(max(centre[1] * ih - ch / 2, 0), ih - ch)
    return image.resize((W, H), Image.LANCZOS, box=(left, top, left + cw, top + ch))

def load(name):
    return Image.open(SOURCES / name).convert("RGB")

def mask(said, name, like):
    """A mask the models wrote, at the size of `like`."""
    return Image.open(said / name).convert("L").resize(like.size, Image.BILINEAR)

def arr(image):
    return np.asarray(image, np.float32)

def img(a):
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))

def wash(base, alpha, strength):
    """The design system's mask wash: red at 0.4 times the mask."""
    a = (arr(alpha) / 255.0 * 0.4 * strength)[..., None]
    return base * (1 - a) + WASH * a

def pill(draw, centre, text, size=15, alpha=1.0):
    """A HUD pill: dark ground, white text."""
    f = font(size)
    box = draw.textbbox((0, 0), text, font=f)
    tw, th = box[2] - box[0], box[3] - box[1]
    x, y = centre
    pad_x, pad_y = 12, 7
    rect = (x - tw / 2 - pad_x, y - th / 2 - pad_y, x + tw / 2 + pad_x, y + th / 2 + pad_y + 2)
    draw.rounded_rectangle(rect, radius=(rect[3] - rect[1]) / 2, fill=(20, 20, 20, int(190 * alpha)))
    draw.text((x - tw / 2 - box[0], y - th / 2 - box[1]), text, font=f, fill=(255, 255, 255, int(255 * alpha)))

def overlay(frame, paint):
    """`paint(draw)` on a transparent layer over `frame`."""
    layer = Image.new("RGBA", frame.size, (0, 0, 0, 0))
    paint(ImageDraw.Draw(layer))
    return Image.alpha_composite(frame.convert("RGBA"), layer).convert("RGB")

def wipe(before, after, x):
    """`after` left of x, `before` right of it, with a white line between."""
    out = before.copy()
    xi = int(round(x))
    if xi > 0:
        out[:, :xi] = after[:, :xi]
    if 0 < xi < W:
        out[:, max(xi - 1, 0) : xi + 1] = 255
    return out

def wipe_x(t, a, b, c, d):
    return W * bump(t, a, b, c, d)

def to_cover(said, image, name, centre=(0.5, 0.5), zoom=1.0):
    return cover(mask(said, name, image), centre, zoom)

def sky(said, info):
    photo = load("travel0.jpg")
    base = cover(photo)
    groups = {g["name"]: to_cover(said, photo, g["file"]) for g in info["sky"]}
    sky_m = groups.get("Sky")
    green_m = groups.get("Greenery")
    b = arr(base)
    s = arr(sky_m)[..., None] / 255.0
    g = arr(green_m)[..., None] / 255.0
    grey = b.mean(axis=2, keepdims=True)
    deep_sky = (b - 30) * 0.92
    deep_sky = grey + (deep_sky - grey) * 1.35
    rich_green = grey + (b - grey) * 1.45 + np.array([0, 6, 0])
    edited = b * (1 - s) + deep_sky * s
    edited = edited * (1 - g) + rich_green * g
    for i in range(N):
        t = i / FPS
        e = bump(t, 1.5, 1.9, 2.4, 2.8)
        frame = b * (1 - e) + edited * e
        frame = wash(frame, sky_m, bump(t, 0.2, 0.45, 0.8, 1.0))
        frame = wash(frame, green_m, bump(t, 0.8, 1.0, 1.35, 1.55))
        yield img(frame)

def select(said, info):
    photo = load("wildlife3.jpg")
    base = cover(photo)
    picked = to_cover(said, photo, "select.png")
    u, v = info["select"]["click"]
    target = (u * W, v * H)
    start = (W * 0.82, H * 0.85)
    for i in range(N):
        t = i / FPS
        m = ramp(t, 0.1, 0.8)
        frame = wash(arr(base), picked, bump(t, 0.85, 1.0, 2.3, 2.6))
        frame = img(frame)
        x = start[0] + (target[0] - start[0]) * m
        y = start[1] + (target[1] - start[1]) * m
        shown = 1 - ramp(t, 2.3, 2.6)
        x = x if t < 2.0 else target[0] + (start[0] - target[0]) * ramp(t, 2.0, 2.7)
        y = y if t < 2.0 else target[1] + (start[1] - target[1]) * ramp(t, 2.0, 2.7)

        def paint(d, x=x, y=y, t=t, shown=shown):
            ring = ramp(t, 0.8, 1.2)
            if 0 < ring < 1:
                r = 6 + 22 * ring
                d.ellipse((x - r, y - r, x + r, y + r), outline=(255, 255, 255, int(255 * (1 - ring))), width=2)
            cursor = [(0, 0), (0, 17), (4.5, 13), (7.5, 20), (10, 19), (7, 12.5), (12.5, 12.5)]
            pts = [(x + px, y + py) for px, py in cursor]
            d.polygon(pts, fill=(255, 255, 255, 255), outline=(0, 0, 0, 255))

        yield overlay(frame, paint)

def subject(said, info):
    photo = load("wildlife10.jpg")
    base = arr(cover(photo))
    m = to_cover(said, photo, "subject.png")
    a = arr(m)[..., None] / 255.0
    dim = base * 0.35
    for i in range(N):
        t = i / FPS
        d = bump(t, 1.2, 1.6, 2.3, 2.7)
        frame = base * (1 - d * (1 - a)) + dim * d * (1 - a)
        frame = wash(frame, m, bump(t, 0.2, 0.5, 1.1, 1.3))
        yield img(frame)

def hair(said, info):
    photo = load("portrait22.jpg")
    m_full = mask(said, "hair.png", photo)
    centre = (0.28, 0.32)
    for i in range(N):
        t = i / FPS
        zoom = 1.6 + 0.5 * bump(t, 0.0, 1.2, 1.6, 2.8)
        base = arr(cover(photo, centre, zoom))
        a = arr(cover(m_full, centre, zoom))[..., None] / 255.0
        d = bump(t, 0.5, 1.0, 2.0, 2.6)
        back = base * 0.25 + np.array([10, 12, 18]) * 0.75
        frame = base * a + (base * (1 - d) + back * d) * (1 - a)
        yield img(frame)

def faces(said, info):
    photo = load("portrait22.jpg")
    base = cover(photo)
    iw, ih = photo.size
    scale = max(W / iw, H / ih)
    off_x = (iw * scale - W) / 2
    off_y = (ih * scale - H) / 2
    found = sorted(info["faces"]["portrait22.jpg"], key=lambda f: f["box"][0])
    for i in range(N):
        t = i / FPS

        def paint(d, t=t):
            for k, face in enumerate(found):
                x, y, w, h = face["box"]
                a = bump(t, 0.3 + 0.25 * k, 0.5 + 0.25 * k, 2.3, 2.6)
                if a <= 0:
                    continue
                grow = 1 + 0.15 * (1 - a)
                cx, cy = x * scale - off_x + w * scale / 2, y * scale - off_y + h * scale / 2
                hw, hh = w * scale * grow / 2, h * scale * grow / 2
                d.rounded_rectangle((cx - hw, cy - hh, cx + hw, cy + hh), radius=8, outline=(255, 255, 255, int(235 * a)), width=2)
            pill(d, (W / 2, H - 26), f"{len(found)} people", alpha=bump(t, 1.4, 1.7, 2.3, 2.6))

        yield overlay(base, paint)

def eyes(said, info):
    """Three frames in a strip; the one the model calls closed gets the mark."""
    shut, open_ = None, []
    for name, list_ in info["faces"].items():
        for face in list_:
            if face["closed"] is True and shut is None:
                shut = (name, face)
            elif face["closed"] is False:
                open_.append((name, face))
    picks = open_[:2] + ([shut] if shut else open_[2:3])
    tiles = []
    for name, face in picks:
        photo = load(name)
        x, y, w, h = face["box"]
        side = min(max(w, h) * (2.2 if max(w, h) < 300 else 1.3), *photo.size)
        cx, cy = x + w / 2, y + h / 2
        left = min(max(cx - side / 2, 0), photo.width - side)
        top = min(max(cy - side * 0.45, 0), photo.height - side)
        box = (left, top, left + side, top + side)
        tiles.append(photo.resize((144, 144), Image.LANCZOS, box=box))
    for i in range(N):
        t = i / FPS
        frame = Image.new("RGB", (W, H), (34, 34, 38))
        for k, tile in enumerate(tiles):
            x = 24 + k * (144 + 12)
            frame.paste(tile, (x, (H - 144) // 2 - 10))
        flagged = len(tiles) - 1 if shut else None

        def paint(d, t=t):
            for k in range(len(tiles)):
                x = 24 + k * (144 + 12)
                y = (H - 144) // 2 - 10
                if k == flagged:
                    a = bump(t, 0.6, 0.9, 2.3, 2.6)
                    d.rectangle((x, y, x + 144, y + 144), fill=(0, 0, 0, int(90 * a)))
                    pill(d, (x + 72, y + 144 + 22), "Eyes closed", size=13, alpha=a)
                    d.rectangle((x - 1, y - 1, x + 145, y + 145), outline=(255, 255, 255, int(255 * a)), width=2)
        yield overlay(frame, paint)

def animals(said, info):
    photo = load("wildlife4.jpg")
    base = cover(photo)
    name = info["animals"]["wildlife4.jpg"][0]
    m = to_cover(said, photo, "animal-wildlife4.png")
    for i in range(N):
        t = i / FPS
        frame = arr(base)
        if m is not None:
            frame = wash(frame, m, bump(t, 0.3, 0.6, 2.3, 2.6))

        def paint(d, t=t):
            pill(d, (W / 2, 30), name, alpha=bump(t, 0.8, 1.1, 2.3, 2.6))

        yield overlay(img(frame), paint)

def spot(said, info):
    """A dust spot on the sky, and the Remove brush over it."""
    photo = load("travel5.jpg")
    clean = arr(cover(photo))
    yy, xx = np.mgrid[0:H, 0:W]
    cx, cy, r = W * 0.68, H * 0.2, 9
    dust = np.exp(-(((xx - cx) ** 2 + (yy - cy) ** 2) / (2 * r * r)))[..., None]
    dirty = clean * (1 - 0.45 * dust)
    for i in range(N):
        t = i / FPS
        gone = bump(t, 1.1, 1.5, 2.4, 2.8)
        frame = img(dirty * (1 - gone) + clean * gone)

        def paint(d, t=t):
            a = bump(t, 0.5, 0.8, 1.3, 1.6)
            rr = 22
            d.ellipse((cx - rr, cy - rr, cx + rr, cy + rr), outline=(255, 255, 255, int(255 * a)), width=2)

        yield overlay(frame, paint)

def people(said, info):
    """A passer-by at the lake, found and taken out."""
    photo = load("travel9.jpg")
    clean = cover(photo, (0.5, 0.55))
    cut = Image.open(said / "walker.png")
    h = 150
    w = int(cut.width * h / cut.height)
    cut = cut.resize((w, h), Image.LANCZOS)
    px, py = int(W * 0.8), int(H * 0.93) - h
    with_person = clean.copy()
    with_person.paste(cut, (px, py), cut)
    a_clean, a_person = arr(clean), arr(with_person)
    for i in range(N):
        t = i / FPS
        gone = bump(t, 1.2, 1.7, 2.4, 2.8)
        frame = img(a_person * (1 - gone) + a_clean * gone)

        def paint(d, t=t):
            a = bump(t, 0.4, 0.7, 1.2, 1.5)
            d.rounded_rectangle((px - 6, py - 6, px + w + 6, py + h + 6), radius=8, outline=(255, 255, 255, int(255 * a)), width=2)

        yield overlay(frame, paint)

def sharpen(said, info):
    photo = load("travel1.jpg")
    sharp = arr(cover(photo, (0.5, 0.45), 1.8))
    k = 15
    blur = np.zeros_like(sharp)
    for s in range(-k // 2, k // 2 + 1):
        blur += np.roll(sharp, s, axis=1)
    blur /= k
    for i in range(N):
        t = i / FPS
        yield img(wipe(blur, sharp, wipe_x(t, 0.4, 1.3, 2.0, 2.7)))

def enlarge(said, info):
    before = Image.open(said / "enlarge-before.png").convert("RGB").resize((W, H), Image.BILINEAR)
    after = Image.open(said / "enlarge-after.png").convert("RGB").resize((W, H), Image.LANCZOS)
    b, a = arr(before), arr(after)
    for i in range(N):
        t = i / FPS
        frame = img(wipe(b, a, wipe_x(t, 0.4, 1.3, 2.0, 2.7)))

        def paint(d, t=t):
            pill(d, (W / 2, H - 26), "2× the size", size=14, alpha=bump(t, 0.6, 0.9, 2.0, 2.4))

        yield overlay(frame, paint)

def noise(said, info):
    photo = load("event13.jpg")
    clean = arr(cover(photo, (0.5, 0.5), 1.6))
    rng = np.random.default_rng(7)
    lum = clean.mean(axis=2, keepdims=True) / 255.0
    grain = rng.normal(0, 1, (H, W, 1)) * 26 * (1.2 - lum) + rng.normal(0, 1, (H, W, 3)) * 10
    noisy = clean + grain
    for i in range(N):
        t = i / FPS
        yield img(wipe(noisy, clean, wipe_x(t, 0.4, 1.3, 2.0, 2.7)))

def search(said, info):
    names = ["wildlife3.jpg", "travel5.jpg", "food2.jpg", "wildlife10.jpg", "realestate1.jpg", "wildlife4.jpg"]
    birds = {0, 3, 5}
    tw, th, gap = 140, 94, 10
    x0 = (W - (3 * tw + 2 * gap)) // 2
    y0 = 92
    tiles = [cover(load(n)).resize((tw, th), Image.LANCZOS) for n in names]
    word = "bird"
    for i in range(N):
        t = i / FPS
        typed = word[: int(len(word) * ramp(t, 0.3, 1.0) + 0.001)] if t < 2.3 else ""
        fade = bump(t, 1.0, 1.3, 2.2, 2.5)
        frame = Image.new("RGB", (W, H), (34, 34, 38))
        for k, tile in enumerate(tiles):
            x = x0 + (k % 3) * (tw + gap)
            y = y0 + (k // 3) * (th + gap)
            shown = tile if k in birds else Image.blend(tile, Image.new("RGB", tile.size, (34, 34, 38)), 0.8 * fade)
            frame.paste(shown, (x, y))

        def paint(d, t=t, typed=typed):
            field = (x0, 30, W - x0, 66)
            d.rounded_rectangle(field, radius=18, fill=(58, 58, 62, 255))
            f = font(16)
            text = typed if typed else "Search"
            d.text((x0 + 18, 38), text, font=f, fill=(255, 255, 255, 255) if typed else (150, 150, 150, 255))
            if typed and int(t * 4) % 2 == 0:
                tw_ = d.textlength(text, font=f)
                d.line((x0 + 19 + tw_, 38, x0 + 19 + tw_, 58), fill=(255, 255, 255, 255), width=1)

        yield overlay(frame, paint)

LOOPS = [sky, select, subject, hair, faces, eyes, animals, spot, people, sharpen, enlarge, noise, search]

def encode(name, frames_dir):
    common = ["ffmpeg", "-y", "-loglevel", "error", "-framerate", str(FPS), "-i", str(frames_dir / "%03d.png"), "-an", "-pix_fmt", "yuv420p"]
    subprocess.run(common + ["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "38", "-row-mt", "1", "-threads", "4", str(HERE / f"{name}.webm")], check=True)
    subprocess.run(common + ["-c:v", "libx264", "-crf", "27", "-preset", "slow", "-threads", "4", "-movflags", "+faststart", str(HERE / f"{name}.mp4")], check=True)

def main():
    said = Path(sys.argv[1])
    info = json.loads((said / "said.json").read_text())
    only = set(sys.argv[2:])
    for make in LOOPS:
        if only and make.__name__ not in only:
            continue
        frames = list(make(said, info))
        assert len(frames) == N, (make.__name__, len(frames))
        work = Path(tempfile.mkdtemp())
        try:
            for k, frame in enumerate(frames):
                frame.save(work / f"{k:03d}.png")
            frames[0].save(HERE / f"{make.__name__}.jpg", quality=85)
            encode(make.__name__, work)
        finally:
            shutil.rmtree(work)
        sizes = [(HERE / f"{make.__name__}.{ext}").stat().st_size // 1024 for ext in ("webm", "mp4", "jpg")]
        print(f"{make.__name__}: webm {sizes[0]} KB, mp4 {sizes[1]} KB, jpg {sizes[2]} KB")

if __name__ == "__main__":
    main()
