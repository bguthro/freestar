"""Run a long star-mode preview and record the imx462 slave-mode sync state.

    long_exposure.py --yes [--exp-ms 5000] [--seconds 30]

Physical: starts a star-mode view with no target (on the stock unit the arm
stayed closed, OBSERVED 2026-12-02). If the arm opens anyway it is parked at
the end. The scope must not be able to see the Sun. Restores exp_ms.
Stock reference: master 0 -> 1, XHS PWM on, imx462_hrtimer period exactly
4.833000 s for 5000 ms; on stop PWM off and timer gone.
docs/specs/drivers/imx462-zwo-delta.md
"""
import argparse
import sys
import time

from common import Sampler, Scope, cleanup, push, require_yes


def summarise(lines):
    states, expiries = [], []
    for l in lines:
        parts = dict(p.split("=", 1) for p in l.split()[1:])
        st = (parts["master"], parts["pwm"], "timer" if parts["timer"] != "none" else "no-timer")
        if not states or states[-1] != st:
            states.append(st)
        if parts["timer"] != "none" and (not expiries or expiries[-1] != int(parts["timer"])):
            expiries.append(int(parts["timer"]))
    periods = sorted({round((b - a) / 1e9, 6) for a, b in zip(expiries, expiries[1:])})
    return states, periods


def main():
    require_yes(sys.argv, "starts a star-mode view (the arm may open)")
    ap = argparse.ArgumentParser()
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--exp-ms", type=int, default=5000)
    ap.add_argument("--seconds", type=int, default=30)
    a = ap.parse_args()
    push("cam_sync_sample.sh")
    s = Scope()
    mount = lambda: s.result("get_device_state")["mount"]
    exp0 = s.result("get_setting")["exp_ms"]
    vs = s.result("get_view_state") or {}
    if vs.get("View", {}).get("state") == "working":
        s.close(); sys.exit("a view is already running; stop it first")
    smp = Sampler(f"sh /tmp/seestar-validation/cam_sync_sample.sh {a.seconds + 12}")
    opened = False
    try:
        s.rpc("set_setting", {"exp_ms": {"continuous": a.exp_ms}})
        s.rpc("iscope_start_view", {"mode": "star"})
        for _ in range(a.seconds // 5):
            time.sleep(5)
            opened |= mount().get("close") is False
    finally:
        s.rpc("iscope_stop_view"); time.sleep(3)
        s.rpc("set_setting", {"exp_ms": exp0})
        opened |= mount().get("close") is False
        if opened:
            s.rpc("scope_park")
            for _ in range(30):
                time.sleep(3)
                if mount().get("close"):
                    break
        print(f"exp_ms restored: {s.result('get_setting')['exp_ms']}; mount: {mount()}")
        s.close()
    states, periods = summarise(smp.stop())
    cleanup()
    print("states (master, xhs-pwm, hrtimer):", " -> ".join(",".join(x) for x in states))
    print("hrtimer periods (s):", periods)


if __name__ == "__main__":
    main()
