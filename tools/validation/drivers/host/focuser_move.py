"""Move the focuser +N steps and back while sampling the eaf driver; print a summary.

    focuser_move.py --yes [--steps 100]

Physical: the focuser moves (net zero). Run once with the stock eaf and once
with ours (device/swap.sh) and diff the summaries. docs/specs/drivers/eaf.md
"""
import argparse
import json
import sys
import time

from common import Sampler, Scope, cleanup, push, require_yes


def trains(records):
    """Split sampler records into pulse trains (remaining count > 0 until it reaches 0)."""
    out, cur = [], None
    for r in records:
        if cur is None and r["mode3"] == 2 and r["remaining3"] > 0:
            cur = {"start": r["t"], "cfg": (r["period_ns"], r["duty"], r["count"], r["backlash"]),
                   "dir": {r["dir"]}, "en": {r["en"]}}
        elif cur is not None and "end" not in cur:
            cur["dir"].add(r["dir"]); cur["en"].add(r["en"])
            if r["remaining3"] == 0:
                cur.update(end=r["t"], end_state=(r["mode3"], r["remaining3"], r["step"]))
        elif cur is not None and r["en"] == "out/hi":
            cur["en_release_s"] = round(r["t"] - cur["end"], 2)
            out.append(cur); cur = None
    if cur is not None:
        out.append(cur)
    return out


def main():
    require_yes(sys.argv, "moves the focuser")
    ap = argparse.ArgumentParser()
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--steps", type=int, default=100)
    a = ap.parse_args()
    push("eaf_sample.py")
    s = Scope()
    pos = lambda: s.result("get_focuser_position")
    p0 = pos()
    smp = Sampler(f"eaf_sample.py {14 + a.steps * 0.004:.0f}")
    try:
        s.result("move_focuser", {"step": p0 + a.steps, "ret_step": True}); time.sleep(5)
        p1 = pos()
        s.result("move_focuser", {"step": p0, "ret_step": True}); time.sleep(5)
    finally:
        p2 = pos()
        s.close()
    recs = [json.loads(l) for l in smp.stop() if l.startswith("{")]
    cleanup()
    print(f"position {p0} -> {p1} -> {p2} {'(restored)' if p2 == p0 else '(NOT RESTORED)'}")
    for i, t in enumerate(trains(recs)):
        period, duty, count, backlash = t["cfg"]
        print(f"train {i}: period_ns={period} duty={duty} count={count} backlash={backlash} "
              f"dir={sorted(t['dir'] - {'?'})} en_during={sorted(t['en'])} "
              f"end(mode,remaining,step)={t.get('end_state')}")
        if "end" in t:
            print(f"  timing: duration~{t['end'] - t['start']:.2f}s en_release~{t.get('en_release_s')}s")


if __name__ == "__main__":
    main()
