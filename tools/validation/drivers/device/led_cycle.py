#!/usr/bin/env python3
"""On the scope, as root: show power-LED commands and sample the LED lines.

    led_cycle.py LEAD_SECONDS CMD:SECONDS [CMD:SECONDS ...]

Waits LEAD_SECONDS (time for a person to look at the LED), then writes each
command to /dev/pwrled-misc (no newline) for its duration while sampling
GPIO 85/86/87 every 50 ms, then writes 0 and pauses 2 s. Prints one line per
command: "steady" if one line state was seen, "toggling" if two or more.
Afterwards the caller restores the imager's style (read it first with
led_style.py). docs/specs/drivers/pwrled_gpio.md
"""
import os, re, sys, time

LINES = (85, 86, 87)


def write(cmd):
    fd = os.open("/dev/pwrled-misc", os.O_WRONLY)
    try:
        os.write(fd, str(cmd).encode())
    finally:
        os.close(fd)


def levels():
    text = open("/sys/kernel/debug/gpio").read()
    return " ".join("%d=%s" % (n, re.search(r"gpio-%d\s+\([^)]*\)\s+\w+\s+(hi|lo)" % n, text).group(1))
                    for n in LINES)


def main():
    time.sleep(float(sys.argv[1]))
    for spec in sys.argv[2:]:
        cmd, secs = spec.split(":")
        write(cmd)
        seen, t0 = {}, time.time()
        while time.time() - t0 < float(secs):
            s = levels()
            seen[s] = seen.get(s, 0) + 1
            time.sleep(0.05)
        kind = "steady" if len(seen) == 1 else "toggling"
        print(f"cmd {cmd:>2}: {kind:8} " + " | ".join(sorted(seen)), flush=True)
        write(0)
        time.sleep(2)


if __name__ == "__main__":
    main()
