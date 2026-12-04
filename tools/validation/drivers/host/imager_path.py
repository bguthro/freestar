"""Drive the imager's own capture path through seestar_alp (not the app, which
can upgrade the firmware) and record what it asks of the camera drivers.

    imager_path.py --yes [--open-arm] [--stack-seconds 60]

Physical: --open-arm moves the arm to the horizon first (indoors or at night
only: never where it can see the Sun). Then a star-mode view at 1000 ms and
5000 ms, a gain sweep (0, 240, then back), and a stack. The arm is left where
it is; park it afterwards (it needs the owner's confirmation). With the
video_rkcif debug parameter at 1, S_SELECTION calls appear in dmesg.
Restores exp_ms and gain.
"""
import argparse
import shlex
import sys
import time

from common import Scope, require_yes, ssh

PROBE = ("echo master=$(grep -E 'gpio-79 ' /sys/kernel/debug/gpio | awk '{print $NF}') "
         "timer=$(grep -c imx462_hrtimer /proc/timer_list) "
         "pwm=$(grep -A3 ff440010 /sys/kernel/debug/pwm | grep -o -E 'enabled|disabled' | head -1)")


def probe():
    return ssh("sudo -n sh -c " + shlex.quote(PROBE)).stdout.strip()


def view_summary(vs):
    v = (vs or {}).get("View", {})
    st = v.get("Stack", {}) or {}
    return "view=%s stage=%s mode=%s stack=%s stacked=%s dropped=%s" % (
        v.get("state"), v.get("stage"), v.get("mode"), st.get("state"),
        st.get("stacked_frame"), st.get("dropped_frame"))


def main():
    require_yes(sys.argv, "starts a star-mode view and a stack (with --open-arm, moves the arm)")
    ap = argparse.ArgumentParser()
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--open-arm", action="store_true")
    ap.add_argument("--stack-seconds", type=int, default=60)
    a = ap.parse_args()
    s = Scope()
    mount = lambda: s.result("get_device_state")["mount"]
    exp0 = s.result("get_setting")["exp_ms"]
    gain0 = (s.result("get_control_value", ["gain"]) or {}).get("value")
    print("start: mount", mount(), "exp_ms", exp0, "gain", gain0)
    if a.open_arm and mount().get("close"):
        print("move to horizon:", s.rpc("scope_move_to_horizon").get("code"))
        for _ in range(40):
            time.sleep(3)
            m = mount()
            if not m.get("close") and m.get("move_type") == "none":
                break
        print("mount:", mount())
    try:
        for exp_ms, secs in ((1000, 20), (5000, 30)):
            s.rpc("set_setting", {"exp_ms": {"continuous": exp_ms}})
            s.rpc("iscope_start_view", {"mode": "star"})
            for t in range(0, secs, 5):
                time.sleep(5)
                print(f"view {exp_ms} ms t+{t + 5}: {probe()} {view_summary(s.result('get_view_state'))}")
            if exp_ms == 1000:
                for g in (0, 240, 80):
                    r = s.rpc("set_control_value", ["gain", g])
                    time.sleep(3)
                    print(f"gain {g}: code={r.get('code')} read={s.result('get_control_value', ['gain'])}")
            s.rpc("iscope_stop_view"); time.sleep(4)
            print(f"after view {exp_ms}: {probe()}")
        s.rpc("set_setting", {"exp_ms": {"continuous": 1000, "stack_l": 10000}})
        s.rpc("iscope_start_view", {"mode": "star"}); time.sleep(5)
        print("start stack:", s.rpc("iscope_start_stack", {"restart": True}).get("code"))
        for t in range(0, a.stack_seconds, 10):
            time.sleep(10)
            print(f"stack t+{t + 10}: {probe()} {view_summary(s.result('get_view_state'))}")
    finally:
        s.rpc("iscope_stop_view", {"stage": "Stack"}); time.sleep(2)
        s.rpc("iscope_stop_view"); time.sleep(4)
        s.rpc("set_setting", {"exp_ms": exp0})
        if gain0 is not None:
            s.rpc("set_control_value", ["gain", gain0])
        print("end:", probe(), "exp_ms", s.result("get_setting")["exp_ms"],
              "gain", s.result("get_control_value", ["gain"]), "mount", mount())
        s.close()


if __name__ == "__main__":
    main()
