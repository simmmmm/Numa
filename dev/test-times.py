#!/usr/bin/env python3
"""Every test's time against its baseline: a tripwire beside the speed gate.

    dev/test-times.py            # after `cargo nextest run`: warn, never fail
    dev/test-times.py --update   # write this run's times as the baseline

Reads nextest's JUnit report and dev/test-times-baseline.tsv. Lists each test
that took over three times its baseline and over 200 ms, slowest first. A
test with no baseline gets this run's time. The baseline is one machine's:
on another it says so and compares nothing. After a deliberate change (a
test that does more), run with --update on an idle machine and commit.
"""
import os, platform, subprocess, sys
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "dev", "test-times-baseline.tsv")
TIMES, FLOOR = 3.0, 0.2

def machine():
    name = ""
    try:
        with open("/proc/cpuinfo") as info:
            name = next((line.split(":", 1)[1].strip() for line in info if line.startswith("model name")), "")
    except OSError:
        try:
            name = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True).stdout.strip()
        except OSError:
            pass
    return f"{platform.machine()} {name}".strip()

def measured(report):
    times = {}
    for case in ET.parse(report).getroot().iter("testcase"):
        if case.find("skipped") is None:
            times[f"{case.get('classname')}::{case.get('name')}"] = float(case.get("time") or 0)
    return times

def read():
    of, times = None, {}
    if os.path.exists(BASELINE):
        with open(BASELINE) as lines:
            for line in lines:
                if line.startswith("# machine: "):
                    of = line[len("# machine: "):].strip()
                elif line.strip() and not line.startswith("#"):
                    name, seconds = line.rstrip("\n").split("\t")
                    times[name] = float(seconds)
    return of, times

def write(times):
    with open(BASELINE, "w") as out:
        out.write("# Each test's seconds, from cargo-nextest (dev/test-times.py --update, on an idle machine).\n")
        out.write(f"# machine: {machine()}\n")
        for name in sorted(times):
            out.write(f"{name}\t{times[name]:.3f}\n")

def main():
    args = [arg for arg in sys.argv[1:] if arg != "--update"]
    target = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
    report = args[0] if args else os.path.join(target, "nextest", "default", "junit.xml")
    if not os.path.exists(report):
        print(f"test times: no report at {report}")
        return
    now = measured(report)
    slowest = sorted(now.items(), key=lambda item: -item[1])
    if "--update" in sys.argv:
        write(now)
        print(f"test times: {len(now)} tests written to dev/test-times-baseline.tsv ({sum(now.values()):.0f} s of tests)")
        for name, seconds in slowest[:10]:
            print(f"  {seconds:7.2f} s  {name}")
        return
    of, base = read()
    if of != machine():
        print(f"test times: the baseline is from another machine ({of}); nothing compared")
        return
    new = {name: seconds for name, seconds in now.items() if name not in base}
    if new:
        write({**base, **new})
        print(f"test times: {len(new)} new tests given a baseline in dev/test-times-baseline.tsv")
    slow = [(seconds, base[name], name) for name, seconds in now.items() if name in base and seconds > FLOOR and seconds > TIMES * base[name]]
    if not slow:
        print(f"test times: {len(now)} tests, none over {TIMES:g} times its baseline")
        return
    print(f"test times: {len(slow)} of {len(now)} tests took over {TIMES:g} times their baseline. A warning, not a failure:")
    print("this machine may have been busy. One that shows again on an idle run is real.")
    for seconds, was, name in sorted(slow, reverse=True):
        print(f"  {seconds:7.2f} s, was {was:.2f}  {name}")
    print("Meant? dev/test-times.py --update on an idle machine, and commit the baseline.")

if __name__ == "__main__":
    main()
