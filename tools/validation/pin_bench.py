#!/usr/bin/env python3
"""Does pinning the solver to one core change its time? Copy to the unit and run there (standard library only).

  pin_bench.py HINT_RA,HINT_DEG FRAME... [--rounds N] [--core C]

Runs `freestar-solve --hint HINT FRAME...` N times (default 20) in four conditions and prints one JSON line each:
unpinned and pinned to core C (default 0), each with the unit idle and with one memory-copying load per other core.
Times are extract plus solve per solved frame, from the solver's own `t_extract_ms` and `t_solve_ms` (tile loading is left out).
Needs `taskset`. Use frames of a known pointing (public sky coordinates only); the frames stay on the unit.
"""
import json
import math
import os
import statistics
import subprocess
import sys

SOLVE = "/usr/lib/freestar/freestar-solve"
LOAD = "b=bytearray(32<<20)\nwhile True:\n    b[:16<<20]=b[16<<20:]\n"


def times(text):
    """Extract plus solve milliseconds of each solved frame in freestar-solve's output, and how many lines were JSON."""
    out, lines = [], 0
    for line in text.splitlines():
        try:
            r = json.loads(line)
        except ValueError:
            continue
        lines += 1
        if r.get("ok"):
            out.append(r["t_extract_ms"] + r["t_solve_ms"])
    return out, lines


def summarize(samples):
    if not samples:
        return {"n": 0}
    s = sorted(samples)
    return {"n": len(s), "median_ms": statistics.median(s), "p95_ms": s[math.ceil(0.95 * len(s)) - 1], "max_ms": s[-1]}


def run(hint, frames, rounds, pin):
    got = []
    for _ in range(rounds):
        cmd = ([] if pin is None else ["taskset", "-c", str(pin)]) + [SOLVE, "--hint", hint] + frames
        got += times(subprocess.run(cmd, capture_output=True, text=True, check=True).stdout)[0]
    return got


def main(argv):
    rounds, core, rest = 20, 0, []
    it = iter(argv)
    for a in it:
        if a == "--rounds":
            rounds = int(next(it))
        elif a == "--core":
            core = int(next(it))
        else:
            rest.append(a)
    if len(rest) < 2:
        sys.exit(__doc__)
    hint, frames = rest[0], rest[1:]
    others = [c for c in range(os.cpu_count()) if c != core]
    for loaded in (False, True):
        procs = [subprocess.Popen(["taskset", "-c", str(c), sys.executable, "-c", LOAD]) for c in others] if loaded else []
        try:
            for pin in (None, core):
                print(json.dumps({"load": loaded, "pinned": pin, **summarize(run(hint, frames, rounds, pin))}))
        finally:
            for p in procs:
                p.kill()
                p.wait()


if __name__ == "__main__":
    main(sys.argv[1:])
