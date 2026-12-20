#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

free_gib() { df -BG --output=avail . | tail -1 | tr -dc 0-9; }
if [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ] && [ ! -e /.dockerenv ] && [ "$(free_gib)" -lt 20 ]; then
    echo "only $(free_gib) GiB free: trimming target/" >&2
    if [ -x dev/clean.sh ]; then dev/clean.sh >&2; fi
    if [ "$(free_gib)" -lt 20 ]; then
        echo "less than 20 GiB free on the disk of $PWD after trimming target/: free some space first" >&2
        exit 1
    fi
fi

if cargo nextest --version >/dev/null 2>&1; then
    CAP=10G dev/capped.sh cargo nextest run --workspace --release
    python3 dev/test-times.py
elif [ -n "${CI:-}" ]; then
    echo "cargo-nextest is not installed on this runner" >&2
    exit 1
else
    echo "cargo-nextest is not installed: cargo test, and no test times" >&2
    CAP=10G dev/capped.sh cargo test --workspace --release
fi
cargo fmt --check -p numa $(ls crates | sed 's/^/-p /')
(cd fuzz && cargo fmt --check)
python3 dev/shape.py
CAP=10G dev/capped.sh cargo clippy --workspace --all-targets --release -- -D warnings
python3 dev/style.py
if grep -rn 'StatusPage::new\|StatusPage::builder' src --include=*.rs | grep -v '^src/ui/window/kit\.rs:'; then
    echo "A status page made by hand: use kit::empty_page with a numa_io::pages::Page" >&2
    exit 1
fi
python3 dev/style_web.py
python3 dev/parity.py
python3 dev/tokens.py --check
python3 dev/smoke-readme.py
if command -v cargo-deny >/dev/null; then
    cargo deny check licenses advisories bans sources
elif [ -n "${CI:-}" ]; then
    echo "cargo-deny is not installed on this runner" >&2
    exit 1
else
    echo "cargo-deny is not installed: skipping the licence check" >&2
fi
if [ -x dev/feature-ids.sh ]; then dev/feature-ids.sh; fi
if ! diff <(sed -n 's/^Build-Depends: //p' packaging/obs/numa.dsc) <(sed -n 's/^Build-Depends: //p' packaging/obs/debian.control); then
    echo "packaging/obs/numa.dsc and debian.control name other Build-Depends" >&2
    exit 1
fi

for pair in numa:THIRD_PARTY_LICENSES numa-server:THIRD_PARTY_LICENSES-server; do
    crate=${pair%%:*} file=data/${pair#*:}.txt
    if ! python3 dev/third-party-licences.py --target x86_64-unknown-linux-gnu -p "$crate" | cmp -s - "$file"; then
        echo "$file is out of date: dev/third-party-licences.py --target x86_64-unknown-linux-gnu -p $crate > $file" >&2
        exit 1
    fi
done

(cd data/map && sha256sum --quiet --strict -c SHA256SUMS) || { echo "data/map changed: update its NOTICE.txt and SHA256SUMS" >&2; exit 1; }
if [ "$(find data/map -type f ! -name NOTICE.txt ! -name SHA256SUMS | wc -l)" != "$(wc -l < data/map/SHA256SUMS)" ]; then
    echo "data/map has a file SHA256SUMS does not list" >&2
    exit 1
fi
(cd data/fonts && sha256sum --quiet --strict -c SHA256SUMS) || { echo "data/fonts changed: update its NOTICE.txt and SHA256SUMS" >&2; exit 1; }
[ "$(find data/fonts -type f ! -name NOTICE.txt ! -name SHA256SUMS | wc -l)" = "$(wc -l < data/fonts/SHA256SUMS)" ] || { echo "data/fonts has a file SHA256SUMS does not list" >&2; exit 1; }
maplibre=$(grep -o 'maplibre-gl-js/blob/v[0-9.]*/' data/map/maplibre-gl.mjs | head -1 | grep -o '[0-9][0-9.]*[0-9]')
grep -qF "MapLibre GL JS $maplibre " data/map/NOTICE.txt && grep -qF "/map/$maplibre/" crates/numa-server/src/pages.rs && grep -qF "/map/$maplibre/" crates/numa-server/src/web/mapstyle.js \
    || { echo "MapLibre GL JS $maplibre: data/map/NOTICE.txt, pages.rs and mapstyle.js must each name it" >&2; exit 1; }
