#!/usr/bin/env python3
"""On the scope, as root: sample the eaf focuser state for DURATION seconds.

Prints one JSON line per change of: the STEP/DIR/ENABLE line states (from
/sys/kernel/debug/gpio) and the read-only GET_MODE / GET_PWM ioctls for
channels 3 (STEP), 6 (DIR) and 10 (ENABLE). Opening /dev/eaf-misc and these
ioctls do not change driver state (docs/specs/drivers/eaf.md).

    eaf_sample.py DURATION
"""
import fcntl, json, re, struct, sys, time

LINES = {103: "step", 106: "dir", 113: "en"}  # Linux GPIO numbers of channels 3, 6, 10
GET_MODE, GET_PWM = 0x800C4501, 0x80144503


def ioctl(fd, req, fmt, ch):
    buf = bytearray(struct.pack(fmt, ch, *([0] * (struct.calcsize(fmt) // 4 - 1))))
    fcntl.ioctl(fd, req, buf)
    return struct.unpack(fmt, buf)[1:]


def lines():
    text = open("/sys/kernel/debug/gpio").read()
    out = {}
    for n, name in LINES.items():
        m = re.search(r"gpio-%d\s+\([^)]*\)\s+(in|out)\s+(hi|lo)" % n, text)
        out[name] = f"{m.group(1)}/{m.group(2)}" if m else "?"
    return out


def main():
    duration = float(sys.argv[1])
    fd = open("/dev/eaf-misc", "rb", buffering=0)
    t0, last = time.time(), None
    while time.time() - t0 < duration:
        mode3, rem3 = ioctl(fd, GET_MODE, "<3I", 3)
        period, duty, count, backlash = ioctl(fd, GET_PWM, "<5I", 3)
        st = {**lines(), "mode3": mode3, "remaining3": rem3, "period_ns": period, "duty": duty,
              "count": count, "backlash": backlash,
              "mode6": ioctl(fd, GET_MODE, "<3I", 6)[0], "mode10": ioctl(fd, GET_MODE, "<3I", 10)[0]}
        if st != last:
            print(json.dumps({"t": round(time.time() - t0, 3), **st}), flush=True)
            last = st
        time.sleep(0.005)


if __name__ == "__main__":
    main()
