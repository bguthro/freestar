"""Set the dew heater to several levels and measure the GPIO 82 duty; turn it off.

    heater_duty.py --yes [--levels 10 20 30 80]

Physical: the heater warms. Stock reference (OBSERVED 2026-12-02): 10/20/30/80 %
gave about 10.0/21.1/31.0/79.5 % of samples high, and off leaves the line
driven low. docs/specs/drivers/pwm_gpio.md
"""
import argparse
import re
import sys
import time

from common import Scope, cleanup, push, require_yes, ssh

R = "/tmp/seestar-validation"


def duty():
    out = ssh(f"sudo -n sh {R}/gpio_duty.sh 82 4").stdout
    hits = [int(n) for n in re.findall(r"hi=(\d+)/100", out)]
    return sum(hits) / len(hits) if hits else float("nan"), out.strip().splitlines()[-1]


def main():
    require_yes(sys.argv, "turns on the dew heater")
    ap = argparse.ArgumentParser()
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--levels", type=int, nargs="*", default=[10, 20, 30, 80])
    a = ap.parse_args()
    push("gpio_duty.sh")
    s = Scope()
    try:
        for v in a.levels:
            s.dev.action_set_dew_heater({"heater": v}); time.sleep(2)
            d, _ = duty()
            print(f"heater {v:3d}%: line high in {d:.1f}% of samples")
            s.dev.action_set_dew_heater({"heater": 0}); time.sleep(2)
    finally:
        s.dev.action_set_dew_heater({"heater": 0}); time.sleep(2)
        d, last = duty()
        print(f"off: high in {d:.1f}% of samples; final line: {last.strip()}")
        s.close()
        cleanup()


if __name__ == "__main__":
    main()
