#!/usr/bin/env python3
"""LIB-014: how often People puts two people in one group, and splits one.

Reads what `dump_face_crops` (crates/numa-io/src/analysis.rs) wrote: each face
of a labelled set as FaceNet and SFace read it, cut from the 640-pixel frame
and from the larger picture. Embeds them with the two models and runs the same
greedy grouping as `numa_cull::people::groups` over shuffled orders.

    dev/people-thresholds.py OUT FACENET.onnx SFACE.onnx

Needs numpy and onnxruntime.
"""
import csv
import sys
from collections import Counter, defaultdict

import numpy as np
import onnxruntime

out, facenet, sface = sys.argv[1:4]
rows = list(csv.DictReader(open(f"{out}/faces.tsv"), delimiter="\t"))
people = np.array([r["person"] for r in rows])
files = np.array([r["person"] + "/" + r["file"].split("__")[0] for r in rows])
width = np.array([float(r["width"]) for r in rows])

MODELS = {
    "fn": (facenet, lambda a: (a - 127.5) / 128.0),
    "sf": (sface, lambda a: a),
}

def embed(model, source):
    path, scale = MODELS[model]
    session = onnxruntime.InferenceSession(path, providers=["CPUExecutionProvider"])
    name = session.get_inputs()[0].name
    out_rows = []
    for r in rows:
        raw = np.fromfile(f"{out}/{r['n']}_{source}_{model}.rgb", np.uint8).astype(np.float32)
        side = int(round((raw.size / 3) ** 0.5))
        a = raw.reshape(side, side, 3)
        x = scale(a).transpose(2, 0, 1)[None]
        e = session.run(None, {name: x})[0].reshape(-1)
        out_rows.append(e / np.linalg.norm(e))
    return np.array(out_rows)

def groups(e, threshold, order):
    """`numa_cull::people::groups`: join the group most alike on average."""
    members, sums = [], []
    for i in order:
        if sums:
            alike = np.array(sums) @ e[i] / np.array([len(m) for m in members])
            g = int(alike.argmax())
            if alike[g] >= threshold:
                members[g].append(i)
                sums[g] = sums[g] + e[i]
                continue
        members.append([i])
        sums.append(e[i].copy())
    return members

def shown(members):
    """`unnamed_groups`: a group seen in one photograph is not shown."""
    return [m for m in members if len(set(files[m])) >= 2]

def judge(e, threshold, keep, seeds=20):
    """Mixed groups (of those shown), splits (shown groups per person beyond
    one), and what People never shows: faces in no shown group, and people
    with none."""
    mixed = total = extra = persons = hidden = unseen = 0
    everyone = set(people[keep])
    for seed in range(seeds):
        order = np.random.default_rng(seed).permutation(np.flatnonzero(keep))
        g = shown(groups(e, threshold, order))
        total += len(g)
        mixed += sum(len(set(people[m])) > 1 for m in g)
        majority = Counter(Counter(people[m]).most_common(1)[0][0] for m in g)
        persons += len(majority)
        extra += sum(c - 1 for c in majority.values())
        hidden += keep.sum() - sum(len(m) for m in g)
        unseen += len(everyone - set(majority))
    return mixed / max(total, 1), extra / max(persons, 1), total / seeds, hidden / (seeds * keep.sum()), unseen / (seeds * len(everyone))

def pairs(e, keep):
    idx = np.flatnonzero(keep)
    s = e[idx] @ e[idx].T
    same = people[idx][:, None] == people[idx][None, :]
    other_file = files[idx][:, None] != files[idx][None, :]
    upper = np.triu(np.ones_like(same), 1).astype(bool) & other_file
    return s[upper & same], s[upper & ~same]

def recognise(e, threshold, keep, margin=0.05, seeds=20):
    """`numa_cull::people::recognise` with two named faces per person: wrong names and missed names."""
    wrong = missed = asked = 0
    for seed in range(seeds):
        rng = np.random.default_rng(seed)
        named = []
        for p in sorted(set(people[keep])):
            idx = np.flatnonzero(keep & (people == p))
            named += list(rng.choice(idx, min(2, len(idx)), replace=False))
        named = np.array(named)
        named_files = set(files[named])
        for i in np.flatnonzero(keep):
            if files[i] in named_files:
                continue
            s = e[named] @ e[i]
            best = defaultdict(lambda: -1.0)
            for j, v in zip(named, s):
                best[people[j]] = max(best[people[j]], v)
            ranked = sorted(best.items(), key=lambda kv: -kv[1])
            asked += 1
            ok = ranked[0][1] >= threshold and ranked[0][1] - ranked[1][1] >= margin
            if not ok:
                missed += 1
            elif ranked[0][0] != people[i]:
                wrong += 1
    return wrong / asked, missed / asked

EMBEDDED = {(m, s): embed(m, s) for m in MODELS for s in ["frame", "full"]}
sf = EMBEDDED[("sf", "full")]
k1 = np.array([r["file"].endswith("__k1.jpg") for r in rows])
clean_files = set()
for p in sorted(set(people)):
    idx = np.flatnonzero((people == p) & k1)
    link = (sf[idx] @ sf[idx].T) >= 0.40
    seen, best = set(), []
    for start in range(len(idx)):
        if start in seen:
            continue
        stack, part = [start], []
        while stack:
            i = stack.pop()
            if i in seen:
                continue
            seen.add(i)
            part.append(i)
            stack += list(np.flatnonzero(link[i]))
        best = max(best, part, key=len)
    if len(best) >= 3:
        clean_files |= {files[idx[i]] for i in best}
twice = (sf[k1] @ sf[k1].T >= 0.95) & (people[k1][:, None] != people[k1][None, :])
clean_files -= {files[k1][i] for i in np.flatnonzero(twice.any(1))}
clean = np.array([f in clean_files for f in files])

BUCKETS = [("all", clean), ("<40", clean & (width < 40)), ("40-80", clean & (width >= 40) & (width < 80)), (">=80", clean & (width >= 80))]
print(f"{len(rows)} faces, {len(set(people))} people, {len(set(files))} photographs")
print(f"kept {clean.sum()} faces of {len(set(people[clean]))} people in {len(clean_files)} photographs")
for model in ["fn", "sf"]:
    for source in ["frame", "full"]:
        e = EMBEDDED[(model, source)]
        print(f"\n== {model} from {source}")
        for label, keep in BUCKETS:
            if keep.sum() < 10:
                continue
            same, other = pairs(e, keep)
            q = lambda a, p: np.quantile(a, p) if len(a) else float("nan")
            print(
                f"  {label:6} n={keep.sum():4}  same p5/p50 {q(same, .05):.2f}/{q(same, .5):.2f}"
                f"  other p50/p99/p99.9/max {q(other, .5):.2f}/{q(other, .99):.2f}/{q(other, .999):.2f}/{other.max():.2f}"
            )
        shipped = [0.37, 0.42] if model == "fn" else [0.45, 0.5]
        thresholds = sorted(set(np.round(np.arange(0.30, 0.81, 0.05), 2)) | set(shipped))
        for label, keep in BUCKETS:
            if keep.sum() < 10:
                continue
            print(f"  groups {label}: threshold mixed% split/person groups hidden-faces% unseen-people%")
            for t in thresholds:
                m, s, n, h, u = judge(e, t, keep)
                print(f"    {t:.2f}  {100 * m:5.1f}  {s:5.2f}  {n:5.1f}  {100 * h:5.1f}  {100 * u:5.1f}")
        print("  recognise all: threshold wrong% missed%")
        for t in thresholds:
            w, m = recognise(e, t, clean)
            print(f"    {t:.2f}  {100 * w:5.1f}  {100 * m:5.1f}")

for model in MODELS:
    same = (EMBEDDED[(model, "frame")] * EMBEDDED[(model, "full")]).sum(1)[clean]
    print(f"\n{model}: same face, frame against full: p1/p5/p50 " + "/".join(f"{np.quantile(same, q):.2f}" for q in (0.01, 0.05, 0.5)))

if len(sys.argv) > 4:
    e = EMBEDDED[("fn", "full")]
    idx = np.flatnonzero(clean & k1)
    sim = e[idx] @ e[idx].T
    other = (people[idx][:, None] != people[idx][None, :]) & np.triu(np.ones_like(sim, bool), 1)
    top = np.argsort(-np.where(other, sim, -9).ravel())[:30]
    with open(sys.argv[4], "w") as f:
        for t in top:
            a, b = divmod(t, len(idx))
            f.write(f"{rows[idx[a]]['n']}\t{rows[idx[b]]['n']}\t{sim[a, b]:.2f}\t{people[idx[a]]}\t{people[idx[b]]}\n")
