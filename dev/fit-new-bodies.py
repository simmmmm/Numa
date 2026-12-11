#!/usr/bin/env python3
"""Fit a camera profile for every body that is new on raw.pixls.us.

    dev/fit-new-bodies.py <folder of raws> <folder for results> [--numa <binary>]
                          [--limit <bodies>] [--per-body <raws>] [--list]

Run by hand, from time to time. Three steps, each safe to run again:

1. Reads raw.pixls.us's list of samples and keeps the CC0 ones of bodies the
   folder of raws has no folder for yet: up to --per-body (4) a body, one per
   upload date first (another date is most likely another scene), reduced-size
   and multi-shot modes left out. A body with one sample is left for later:
   one raw cannot test a profile on a scene of its own.
2. Fetches them into <folder of raws>/<make>/<model>/, each checked against
   the site's SHA-256, and notes them in <folder of raws>/manifest.tsv.
3. Runs `numa --fit-profile` on each new body and adds a row to
   <folder for results>/results.tsv; the profiles land in
   <folder for results>/dcp/<make>/<model>/.

A profile is worth shipping when its row says `own scene` and `fitted` is
below both `matrix` and `reference`: the last column says so. Nothing is
installed. --list stops after step 1 and prints what it would fetch.
"""
import argparse, collections, hashlib, json, os, re, subprocess, sys, urllib.parse, urllib.request

LIST = 'https://raw.pixls.us/json/getrepository.php?set=all'
FIRST = ['Fujifilm', 'Sony', 'Canon', 'Nikon']
NOT_A_CAMERA = re.compile(r'COOLSCAN|OpticFilm|LS-5000|Monochrom|Trichr|NIR|DNG Converter|^L16$', re.I)
SKIP_MODE = re.compile(r'sRAW|mRAW|high-?res|pixel ?shift', re.I)
COLUMNS = ['make', 'model', 'raws', 'body', 'fitted_on', 'held_out', 'matrix', 'fitted', 'reference',
           'reference_name', 'scene', 'file', 'verdict']

def samples():
    """Every CC0 sample on the site, by (make, model)."""
    with urllib.request.urlopen(LIST, timeout=120) as response:
        rows = json.load(response)['data']
    found = collections.defaultdict(list)
    for row in rows:
        if 'publicdomain/zero' not in row[5]:
            continue
        url = re.search(r"href='([^']*)'", row[7]).group(1)
        size, unit = re.search(r'&nbsp;\(([\d.]+)(MB|kB)\)', row[7]).groups()
        found[(row[0], row[1])].append(dict(
            id=int(re.search(r'getfile.php/(\d+)/', url).group(1)), mode=row[2], mp=float(row[3] or 0), date=row[6],
            mb=float(size) / (1000 if unit == 'kB' else 1), url=url,
            sha=re.search(r"sha256 Checksum'>([0-9a-f]{64})<", row[7]).group(1)))
    return found

def pick(found, per_body):
    """Up to `per_body` samples of a body, a new upload date first."""
    free = [s for s in found if not SKIP_MODE.search(s['mode'])]
    picked, dates = [], set()
    for s in sorted(free, key=lambda s: -s['id']):
        if len(picked) < per_body and s['date'] not in dates:
            picked.append(s)
            dates.add(s['date'])
    for s in sorted(free, key=lambda s: (-s['mp'], -s['id'])):
        if len(picked) < per_body and s not in picked:
            picked.append(s)
    return picked

def fetch(sample, folder):
    """The sample in `folder`, checked; the path, or None when it is not the site's file."""
    name = f"{sample['id']}-{os.path.basename(sample['url'])}"
    path = os.path.join(folder, name)
    digest = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
    if os.path.exists(path) and digest(path) == sample['sha']:
        return path
    os.makedirs(folder, exist_ok=True)
    urllib.request.urlretrieve(urllib.parse.quote(sample['url'], safe=':/'), path + '.part')
    if digest(path + '.part') != sample['sha']:
        os.remove(path + '.part')
        print(f'  {name}: does not match its SHA-256, left out', file=sys.stderr)
        return None
    os.rename(path + '.part', path)
    return path

def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('raws')
    parser.add_argument('results')
    parser.add_argument('--numa', default='numa')
    parser.add_argument('--limit', type=int, default=0, help='at most this many bodies (0: all)')
    parser.add_argument('--per-body', type=int, default=4)
    parser.add_argument('--list', action='store_true')
    args = parser.parse_args()

    found = samples()
    have = {(make, model) for make in os.listdir(args.raws) if os.path.isdir(os.path.join(args.raws, make))
            for model in os.listdir(os.path.join(args.raws, make))}
    new = []
    for body in sorted(found, key=lambda b: (FIRST.index(b[0]) if b[0] in FIRST else len(FIRST), b)):
        if body in have or NOT_A_CAMERA.search(' '.join(body)) or NOT_A_CAMERA.search(body[1]):
            continue
        picked = pick(found[body], args.per_body)
        if len(picked) >= 2:
            new.append((body, picked))
    if args.limit:
        new = new[:args.limit]
    megabytes = sum(s['mb'] for _, picked in new for s in picked)
    print(f'{len(new)} new bodies, {sum(len(p) for _, p in new)} raws, {megabytes:.0f} MB')
    if args.list:
        for (make, model), picked in new:
            print(f"{make}\t{model}\t{' '.join(str(s['id']) for s in picked)}")
        return

    os.makedirs(args.results, exist_ok=True)
    results = os.path.join(args.results, 'results.tsv')
    if not os.path.exists(results):
        open(results, 'w').write('\t'.join(COLUMNS) + '\n')
    for (make, model), picked in new:
        folder = os.path.join(args.raws, make, model)
        raws = []
        for sample in picked:
            path = fetch(sample, folder)
            if path:
                raws.append(path)
                with open(os.path.join(args.raws, 'manifest.tsv'), 'a') as manifest:
                    manifest.write('\t'.join([make, model, str(sample['mp']), sample['url'], sample['sha']]) + '\n')
        out = os.path.join(args.results, 'dcp', make, model)
        run = subprocess.run([args.numa, '--fit-profile', '--out', out] + sorted(raws), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        row = dict(make=make, model=model, raws=' '.join(str(s['id']) for s in picked))
        result = re.search(r'^RESULT\t(.*)$', run.stdout, re.M)
        if result:
            row.update(zip(['body', 'fitted_on', 'held_out', 'matrix', 'fitted', 'reference', 'reference_name', 'scene', 'file'], result.group(1).split('\t')))
            beaten = [float(row[k]) for k in ('matrix', 'reference') if row[k] != '-']
            if row['scene'] != 'own scene':
                row['verdict'] = 'waits for a raw of another scene'
            else:
                row['verdict'] = 'ships' if all(float(row['fitted']) < other for other in beaten) else 'no nearer the camera'
        else:
            row['verdict'] = (run.stdout.strip().splitlines() or ['no output'])[-1][:200]
        with open(results, 'a') as table:
            table.write('\t'.join(str(row.get(c, '')) for c in COLUMNS) + '\n')
        print(make, model, row.get('matrix', ''), row.get('fitted', ''), row.get('reference', ''), row['verdict'], flush=True)

if __name__ == '__main__':
    main()
