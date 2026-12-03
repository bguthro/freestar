"""Show every power-LED command while a person watches; print line states; restore.

    led_cycle.py --yes [--lead 15] [--groups 1,4,7 2,5,8 3,6,9 10,11,12]

Physical: the power LED changes colour and pattern; someone must watch it and
note the colour per group (A red, B green, A+B yellow/orange, C blue on stock,
OBSERVED 2026-12-02). docs/specs/drivers/pwrled_gpio.md
"""
import argparse
import sys

from common import cleanup, push, require_yes, ssh

R = "/tmp/seestar-validation"


def main():
    require_yes(sys.argv, "changes the power LED")
    ap = argparse.ArgumentParser()
    ap.add_argument("--yes", action="store_true")
    ap.add_argument("--lead", type=int, default=15)
    ap.add_argument("--groups", nargs="*", default=["1,4,7", "2,5,8", "3,6,9", "10,11,12"])
    a = ap.parse_args()
    push("led_cycle.py", "led_style.py")
    style = ssh(f"python3 {R}/led_style.py").stdout.strip()
    print(f"imager style before: {style!r}")
    try:
        for g in a.groups:
            cmds = g.split(",")
            specs = " ".join(f"{c}:{12 if i == 2 else 10}" for i, c in enumerate(cmds))
            input(f"group {g}: watch the LED, press Enter (starts after {a.lead} s) ")
            print(ssh(f"sudo -n python3 {R}/led_cycle.py {a.lead} {specs}").stdout, end="")
    finally:
        if style:
            ssh(f"printf %s {style} > /dev/pwrled-misc")
        print(f"restored style: {ssh(f'python3 {R}/led_style.py').stdout.strip()!r}")
        cleanup()


if __name__ == "__main__":
    main()
