#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
seconds=${1:-300}
shift || true
targets=("$@")
[ ${#targets[@]} -gt 0 ] || targets=(rawler metadata sidecar lightroom document preset)

home=$(realpath -m "${NUMA_FUZZ_HOME:-fuzz}")
seeds=$home/seeds
mkdir -p "$seeds" "$home/files" "$home/xdg"
export NUMA_FUZZ_DIR=$home/files XDG_DATA_HOME=$home/xdg XDG_CONFIG_HOME=$home/xdg XDG_CACHE_HOME=$home/xdg
export CARGO_TARGET_DIR=$home/target

cut_heads() {
    local into=$1 bytes=$2
    shift 2
    mkdir -p "$into"
    for file in "$@"; do
        [ -f "$file" ] && head -c "$bytes" "$file" > "$into/$(basename "$file")"
    done
    return 0
}

raws=(tests/corpus/*/* "${NUMA_CC0_RAWS:-../raws-cc0}"/*/*)
cut_heads "$seeds/rawler" 262144 "${raws[@]}"
cut_heads "$seeds/metadata" 65536 "${raws[@]}" crates/numa-io/tests/data/two-colours.heic data/wizard-loops/animals.mp4 data/wizard-loops/animals.jpg
cut_heads "$seeds/sidecar" 65536 crates/numa-io/tests/sidecars/*.xmp
mkdir -p "$seeds/lightroom" "$seeds/document" "$seeds/preset"
for file in crates/numa-io/tests/sidecars/*.xmp; do
    { printf '\0'; cat "$file"; } > "$seeds/lightroom/$(basename "$file")"
done
cp crates/numa-io/looks/*.json "$seeds/preset/"
for file in crates/numa-io/looks/*.json; do
    python3 -c 'import json,sys; print(json.dumps(json.load(open(sys.argv[1]))["document"]))' "$file" > "$seeds/document/$(basename "$file")"
done

run() {
    if [ -n "${NUMA_LOCK:-}" ]; then
        flock "$NUMA_LOCK" dev/capped.sh "$@"
    else
        dev/capped.sh "$@"
    fi
}

for target in "${targets[@]}"; do
    mkdir -p "$home/corpus/$target" "$home/artifacts/$target"
    max_len=65536
    case $target in rawler) max_len=262144 ;; esac
    echo "== $target, ${seconds} s"
    run cargo +nightly fuzz run --fuzz-dir fuzz "$target" "$home/corpus/$target" "$seeds/$target" -- \
        -max_total_time="$seconds" -rss_limit_mb=2048 -timeout=10 -max_len="$max_len" \
        -artifact_prefix="$home/artifacts/$target/" || echo "$target found a crash: $home/artifacts/$target/"
done
