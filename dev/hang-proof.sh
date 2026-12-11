#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
numa=$(realpath "${NUMA:-$here/target/release/numa}")
work=$(mktemp -d "${TMPDIR:-/tmp}/numa-hang-proof-$$-XXXX")
n=90
while [ -e "/tmp/.X11-unix/X$n" ]; do n=$((n + 1)); done
Xvfb ":$n" -nolisten tcp -screen 0 1280x800x24 >/dev/null 2>&1 &
xvfb=$!
session=
pid=
cleanup() {
    [ -n "$pid" ] && kill -KILL "$pid" 2>/dev/null
    [ -n "$session" ] && kill "$session" 2>/dev/null
    kill "$xvfb" 2>/dev/null
    rm -rf "$work"
}
trap cleanup EXIT
sleep 1
kill -0 "$xvfb"
cat >"$work/bus.conf" <<'CONF'
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
CONF

start() {
    local home=$work/$1 run=$work/run-$1
    mkdir -p "$home" "$run"
    chmod 700 "$run"
    report=$home/.local/share/numa/hang.txt
    local stall=${2:-}
    shift $(($# > 2 ? 2 : $#))
    env -u XDG_DATA_HOME -u XDG_CACHE_HOME -u XDG_CONFIG_HOME -u WAYLAND_DISPLAY \
        HOME="$home" XDG_RUNTIME_DIR="$run" DISPLAY=":$n" GDK_BACKEND=x11 \
        GSK_RENDERER=cairo GDK_DEBUG=no-portals NUMA_TEST_STALL="$stall" \
        dbus-run-session --config-file="$work/bus.conf" -- "$here/dev/capped.sh" "$@" "$numa" >"$home.log" 2>&1 &
    session=$!
    pid=
    for _ in $(seq 100); do
        for child in $(pgrep -P "$session" || true); do
            for one in "$child" $(pgrep -P "$child" || true); do
                [ "$(readlink "/proc/$one/exe" 2>/dev/null)" = "$numa" ] && pid=$one
            done
        done
        [ -n "$pid" ] && return
        sleep 0.1
    done
    echo "FAIL: Numa did not start"; cat "$home.log"; exit 1
}
whole() {
    for _ in $(seq 300); do
        [ -f "$report" ] && [ "$(grep -c '^Thread\|^[0-9]* threads' "$report")" -gt 1 ] && [ ! -e "${report%.txt}.new" ] && return
        sleep 0.1
    done
    echo "FAIL: no report within 30 s"; cat "$work"/*.log; exit 1
}
force_quit() {
    kill -KILL "$pid"
    wait "$session" 2>/dev/null || true
    pid=
    session=
}
thread() {
    awk -v name="'$1'" '/^(Thread|[0-9]+ threads)/ { on = index($0, name) > 0 } on' "$report"
}
must() {
    grep -q "$2" <<<"$1" || { echo "FAIL: $3"; cat "$report"; exit 1; }
}

start sleep sleep
whole
before=$(stat -c %Y.%s "$report")
must "$(thread main)" 'stalled_on_purpose' "the main thread's stack does not show the stall"
sleep 9
[ "$before" = "$(stat -c %Y.%s "$report")" ] || { echo "FAIL: a second report for one stall"; exit 1; }
force_quit
[ -s "$report" ] || { echo "FAIL: the report did not outlive the force-quit"; exit 1; }
echo "ok: a stall on the main thread, written before the force-quit, once"
sed -n '1,/^$/p' "$report"
thread main | head -14

start lock lock
whole
must "$(thread main)" 'waits_for_the_lock' "the main thread is not shown waiting for the lock"
must "$(thread lock-holder)" 'holds_the_lock' "the thread that holds the lock is not shown"
grep -c '^Thread\|^[0-9]* threads' "$report" | sed 's/^/ok: a deadlock, main and the holder both shown; entries in the report: /'
thread lock-holder | head -8
force_quit

start stopped
sleep 6
kill -STOP "$pid"
sleep 14
kill -CONT "$pid"
sleep 7
[ ! -e "$report" ] || { echo "FAIL: a report after SIGSTOP"; cat "$report"; exit 1; }
echo "ok: no report after 14 s stopped"
kill -TERM "$pid"
wait "$session" 2>/dev/null || true
pid=
session=

if command -v gdb >/dev/null; then
    start traced sleep gdb -q -batch -ex run --args
    sleep 16
    [ ! -e "$report" ] || { echo "FAIL: a report under a debugger"; cat "$report"; exit 1; }
    echo "ok: no report for a stall under gdb"
    force_quit
fi
echo "PASS"
