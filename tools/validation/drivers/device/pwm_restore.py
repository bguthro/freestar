#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwm_gpio.md and observations-2026-12.md,
# freestar commit 169f579.
"""On the scope, as root: put back the pwm_gpio static outputs that a module
reload cleared and the imager does not re-drive.

    pwm_restore.py snapshot FILE
    pwm_restore.py restore FILE [--wait SECONDS]

Any pwm_gpio reload (stock or ours) probes all 14 seestar-gpios lines as
inputs. The imager re-drives channels 1-4 when it restarts, but not channel
7 ('esp', GPIO 84, out hi at boot) (ledger Ruling 12, OBSERVED 2026-12-02).

snapshot: save the 14 lines' direction and level from /sys/kernel/debug/gpio.
restore:  compare with FILE about every 2 s for up to SECONDS (default 30,
          for the imager to re-drive 1-4), stopping early once nothing
          differs. Only then (at the deadline, or at once with --wait 0),
          channels 6-13 that were outputs and still differ are restored
          through /dev/pwm-gpio-misc with SET_MODE 1, then SET_LEVEL (the
          saved level). Channels 1-4 (the user's power ports) are NEVER
          driven: a difference gives a WARNING. Channel 5 (the heater) belongs
          to the imager, and channel 0 and former inputs are reported only.
          Exit 1, with a WARNING line, if a difference remains on 1-4 or on
          a restorable channel (also when the node cannot be opened).

The snapshot records the boot it was taken in (/proc/sys/kernel/random/
boot_id, and /proc/stat btime). A snapshot from an earlier boot, or in the
old format without a boot id, is REFUSED: a stale file left by an earlier
session must not be used if a later snapshot write failed. Then only
channel 7 is restored (to out hi) and the exit status is 1.

Channel 7 ('esp') is the mount controller enable (OBSERVED 2026-12-03,
pwm_gpio.md): its expected state is out hi whatever the snapshot says. A
snapshot that shows it as an input (an earlier failed restore) gives a loud
WARNING and is treated as out hi.
"""
import argparse
import fcntl
import json
import os
import re
import struct
import sys
import time

sys.dont_write_bytecode = True  # leave no root-owned __pycache__ on the scope

NODE = "/dev/pwm-gpio-misc"
# S50 seestar-gpios, DT index (= channel) order -> Linux GPIO
# (docs/specs/drivers/observations-2026-12.md, "seestar-gpios").
CHAN_GPIO = (109, 110, 111, 116, 117, 82, 83, 84, 72, 73, 96, 78, 74, 88)
POWER_CHANNELS = (1, 2, 3, 4)   # never driven
HEATER = 5                      # the imager owns it
RESTORABLE = tuple(range(6, 14))
ESP = 7                         # mount controller enable: always out hi
ESP_STATE = ("out", "hi")
BOOT_ID = "/proc/sys/kernel/random/boot_id"

# pwm_gpio.md "ioctls": _IOW('C', 2, 8) SET_MODE, _IOW('C', 8, 8) SET_LEVEL.
SET_MODE = 0x40084302
SET_LEVEL = 0x40084308
POLL_S = 2.0                    # restore: re-check interval while waiting

_GPIO_LINE = re.compile(r"^\s*gpio-(\d+)\s+\([^)]*\)\s+(in|out)\s+(hi|lo)\b", re.M)

# --- pure helpers (unit-tested in tools/tests/test_pwm_restore.py) -----------


def parse_lines(text):
    """{channel: (direction, level)} of the seestar-gpios lines listed in
    /sys/kernel/debug/gpio TEXT; a line that is not listed is absent."""
    by_gpio = {int(n): (d, l) for n, d, l in _GPIO_LINE.findall(text)}
    return {ch: by_gpio[g] for ch, g in enumerate(CHAN_GPIO) if g in by_gpio}


def diff(before, after):
    """[(channel, before, after)] for each channel whose state differs; a
    missing state is None."""
    return [(ch, before.get(ch), after.get(ch)) for ch in range(len(CHAN_GPIO))
            if before.get(ch) != after.get(ch)]


def plan(diffs):
    """Split DIFFS into {"restore": [(channel, level)], "warn": [channel],
    "note": [channel]}. Restore only channels 6-13 that were outputs; warn
    about 1-4; note channel 0, 5 and former inputs."""
    out = {"restore": [], "warn": [], "note": []}
    for ch, b, a in diffs:
        if ch in POWER_CHANNELS:
            # A port may run PWM (is_pwm; port 1 was high in 201 of 400
            # samples, OBSERVED 2026-12-03), so its level is not comparable.
            # Only a change of direction (a port left as an input) is a problem.
            if b is None or a is None or b[0] != a[0]:
                out["warn"].append(ch)
            else:
                out["note"].append(ch)
        elif ch in RESTORABLE and b is not None and b[0] == "out":
            out["restore"].append((ch, 1 if b[1] == "hi" else 0))
        else:
            out["note"].append(ch)
    return out


def expected_esp(before):
    """(BEFORE with channel 7 as out hi, True if the snapshot had it
    otherwise). Channel 7's expected state does not depend on the snapshot."""
    if before.get(ESP) == ESP_STATE:
        return before, False
    fixed = dict(before)
    fixed[ESP] = ESP_STATE
    return fixed, True


def stale_reason(snap, boot, btime):
    """Why the snapshot dict SNAP cannot be used in the boot with id BOOT and
    boot time BTIME (either may be None if unreadable), or None if it can.
    The boot id decides; without it, btime: a snapshot taken before the
    current boot is stale. (btime moves if the clock is set after boot, on a
    unit without an RTC, so it is only the fallback.)"""
    if not isinstance(snap, dict) or "lines" not in snap or "boot_id" not in snap:
        return "old-format snapshot (no boot id); take a new one"
    if boot is not None and snap["boot_id"] is not None:
        if snap["boot_id"] != boot:
            return "snapshot from an earlier boot (boot id %s, now %s)" % (snap["boot_id"], boot)
        return None
    if btime is None or snap.get("taken") is None:
        return "cannot tell which boot the snapshot is from"
    if snap["taken"] < btime:
        return "snapshot taken at %d, older than the current boot (btime %d)" % (snap["taken"], btime)
    return None


def describe(d):
    ch, b, a = d
    fmt = lambda s: "not listed" if s is None else "%s %s" % tuple(s)  # noqa: E731
    return "ch%d gpio-%d: %s -> %s" % (ch, CHAN_GPIO[ch], fmt(b), fmt(a))


# --- device access ----------------------------------------------------------


def read_text():
    with open("/sys/kernel/debug/gpio") as f:
        return f.read()


def boot_id():
    """This boot's random id, or None if unreadable."""
    try:
        with open(BOOT_ID) as f:
            return f.read().strip() or None
    except OSError:
        return None


def boot_time():
    """The boot time (seconds since the epoch) from /proc/stat, or None."""
    try:
        with open("/proc/stat") as f:
            for line in f:
                if line.startswith("btime "):
                    return int(line.split()[1])
    except (OSError, ValueError):
        pass
    return None


def drive(fd, ch, level):
    """SET_MODE 1 (output, driven low), then SET_LEVEL LEVEL on channel CH."""
    if ch not in RESTORABLE:  # the guard: never 0-5
        raise ValueError("refusing to drive channel %d" % ch)
    fcntl.ioctl(fd, SET_MODE, bytearray(struct.pack("<2I", ch, 1)))
    fcntl.ioctl(fd, SET_LEVEL, bytearray(struct.pack("<2I", ch, level)))


def write_snapshot(path, lines):
    """Write LINES ({channel: (direction, level)}) to PATH with this boot's id,
    boot time and the time taken. Raises OSError."""
    with open(path, "w") as f:
        json.dump({"boot_id": boot_id(), "btime": boot_time(), "taken": time.time(),
                   "lines": {str(ch): list(st) for ch, st in lines.items()}}, f)


def snapshot(path):
    lines = parse_lines(read_text())
    write_snapshot(path, lines)
    print("pwm_restore: saved %d seestar-gpios lines to %s" % (len(lines), path))
    return 0


def load(path):
    """(lines, None), or (None, why) if the snapshot at PATH is stale or
    unreadable (see stale_reason)."""
    try:
        with open(path) as f:
            snap = json.load(f)
    except (OSError, ValueError) as e:
        return None, "cannot read %s: %s" % (path, e)
    why = stale_reason(snap, boot_id(), boot_time())
    if why:
        return None, why
    return {int(ch): tuple(st) for ch, st in snap["lines"].items()}, None


def load_expected(path):
    """The snapshot's lines with channel 7 as out hi (loud WARNING if it was
    not), or None if the snapshot is refused (printed)."""
    before, why = load(path)
    if before is None:
        print("pwm_restore: REFUSING %s: %s" % (path, why), flush=True)
        return None
    before, changed = expected_esp(before)
    if changed:
        print("WARNING: the snapshot shows channel 7 (esp, gpio-%d, the mount controller enable) as not out hi; "
              "an earlier restore may have failed. Restoring it to out hi anyway (its expected state)."
              % CHAN_GPIO[ESP], flush=True)
    return before


def restore_esp_only():
    """A refused snapshot: put only channel 7 back to out hi (if it is not)."""
    if parse_lines(read_text()).get(ESP) != ESP_STATE:
        drive_all([(ESP, 1)])
    return 1


def current_diff(before):
    return diff(before, parse_lines(read_text()))


def actionable(d):
    """True if diff D still has a power port to warn about or a line to restore."""
    p = plan(d)
    return bool(p["warn"] or p["restore"])


def wait_for_match(before, wait, interval=POLL_S, clock=time.monotonic, sleep=time.sleep):
    """Re-check the diff about every INTERVAL s until nothing actionable differs or WAIT
    s have passed; return the last diff. One check when WAIT <= 0."""
    deadline = clock() + wait
    d = current_diff(before)
    while actionable(d):
        left = deadline - clock()
        if left <= 0:
            break
        sleep(min(interval, left))
        d = current_diff(before)
    return d


def drive_all(restores):
    """Drive each (channel, level) in RESTORES (channels 6-13 only, via
    drive()); return True if every one succeeded."""
    if not restores:
        return True
    try:
        fd = os.open(NODE, os.O_RDWR)
    except OSError as e:
        print("pwm_restore: cannot open %s: %s" % (NODE, e))
        return False
    ok = True
    try:
        for ch, level in restores:
            try:
                drive(fd, ch, level)
                print("pwm_restore: restored ch%d gpio-%d to out %s" % (ch, CHAN_GPIO[ch], "hi" if level else "lo"),
                      flush=True)
            except OSError as e:
                print("pwm_restore: restoring ch%d failed: %s" % (ch, e))
                ok = False
    finally:
        os.close(fd)
    return ok


def restore_early(path):
    """Right after insmod, before the imager is back: restore channels 6-13
    at once (the imager never re-drives them; channel 7 enables the mount
    controller, so it should be off as briefly as possible). Channels 1-5
    are expected to differ at this point and are not reported."""
    before = load_expected(path)
    if before is None:
        return restore_esp_only()
    return 0 if drive_all(plan(current_diff(before))["restore"]) else 1


def restore(path, wait, interval=POLL_S, clock=time.monotonic, sleep=time.sleep):
    before = load_expected(path)
    if before is None:
        return restore_esp_only()
    if wait > 0:
        print("pwm_restore: re-checking every %g s for up to %g s while the imager re-drives its lines"
              % (interval, wait), flush=True)
    p = plan(wait_for_match(before, wait, interval, clock, sleep))
    drive_all(p["restore"])
    final = current_diff(before)
    fp = plan(final)
    for d in final:
        print("pwm_restore: diff %s" % describe(d))
    if not final:
        print("pwm_restore: all 14 lines as before")
    for d in final:
        if d[0] in fp["warn"]:
            print("WARNING: power port %s (not driven by this tool)" % describe(d))
    left = [ch for ch, _ in fp["restore"]]
    if left:
        print("WARNING: channels %s still differ after the restore" % left)
    return 1 if (fp["warn"] or left) else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd")
    s = sub.add_parser("snapshot")
    s.add_argument("file")
    r = sub.add_parser("restore")
    r.add_argument("file")
    r.add_argument("--wait", type=float, default=30.0, metavar="SECONDS")
    r.add_argument("--early", action="store_true",
                   help="restore channels 6-13 now, without waiting or reporting 1-5 (run right after insmod)")
    a = ap.parse_args(argv)
    if a.cmd == "snapshot":
        return snapshot(a.file)
    if a.cmd == "restore":
        return restore_early(a.file) if a.early else restore(a.file, a.wait)
    ap.print_usage()
    return 2


if __name__ == "__main__":
    sys.exit(main())
