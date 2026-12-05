#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwm_gpio.md, freestar commit 169f579.
"""On the scope, as root, with the imager stopped (imager.sh stop): conformance
test of the loaded pwm_gpio module against docs/specs/drivers/pwm_gpio.md.

    pwm_gpio_conf.py --which stock|ours [--case NAME] [--ko PATH]
                     [--holders-stopped] [--stock-ref VALUE]

Needs conf.py in the same directory. CHANNEL 5 (the dew heater, GPIO 82) ONLY:
every ioctl passes through one guard that refuses any channel index other
than 5, except index 14 for errno_index_14 (out of range). Channels 1-4 (the
user's power ports) are never addressed. THE HEATER PULSES: 2 s at 10 % in
heater_10pct_duty, 1000 short START/STOP cycles in start_stop_storm, and
well under 0.5 s as a static high output in set_mode_same_mode.
At start it saves channel 5's mode, PWM settings and (in mode 1) level; at
exit, also after a failure, Ctrl-C, SIGTERM or SIGHUP, it STOPs channel 5, restores them
(a channel that was running is left stopped; the imager re-applies its heater
setting when it restarts) and prints the end state.

rmmod_during_pwm and rmmod_during_pwm_running (ours only) also need
--holders-stopped: nothing else may hold /dev/pwm-gpio-misc. Exit status: the number of failed cases; 64 if a
precondition is not met.
"""
import argparse
import errno
import fcntl
import os
import random
import re
import struct
import subprocess
import sys
import time

sys.dont_write_bytecode = True  # leave no root-owned __pycache__ on the scope
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from conf import CASES, Fail, Skip, case, check, gpio_states, dmesg_mark, dmesg_since, exit_on_signals, ignore_signals, kernel_problems, process_running, run, stock_ref  # noqa: E402

# pwm_restore.py: next to this script on the scope (already on sys.path), one
# directory up in the repo. The parent goes at the END of sys.path, after the
# stdlib, and only when this directory lacks pwm_restore.py.
_HERE = os.path.dirname(os.path.abspath(__file__))
if not os.path.exists(os.path.join(_HERE, "pwm_restore.py")):
    sys.path.append(os.path.dirname(_HERE))
try:
    import pwm_restore as PR  # noqa: E402
except ImportError:  # the rmmod cases then print no line diff
    PR = None
SNAP = "/tmp/pwm_gpio_lines.json"  # the file swap.sh's restore also uses
SNAP_WRITTEN = False               # save_lines wrote SNAP in this run
SNAP_LINES = None                  # the lines before this run's first reload

NODE = "/dev/pwm-gpio-misc"
MODULE = "pwm_gpio"
NCHAN = 14                      # S50 DT: channels 0-13
HEATER = 5                      # the only channel this test drives
HEATER_GPIO = 82                # GPIO2_C2 (observations-2026-12.md)
POWER_CHANNELS = (1, 2, 3, 4)   # the user's power ports: never addressed
BAD_INDEX = 14                  # out of range: rejected before any channel is touched
PERIOD = 100000                 # 10 kHz, as the imager's heater
DUTY_10 = 10000                 # 10 %
HEATER_SECONDS = 2.0            # heater_10pct_duty run time
MIN_SAMPLES = 100               # heater_10pct_duty needs at least this many reads
MAX_HEATER_ON = 0.5             # set_mode_same_mode: longest the heater may be on (s)

# --- pure helpers (unit-tested in tools/tests/test_pwm_gpio_conf.py) ---------

IOC_WRITE, IOC_READ = 1, 2


def ioc(direction, magic, nr, size):
    """Linux _IOC(): dir in bits 30-31, size 16-29, type 8-15, number 0-7."""
    return (direction << 30) | (size << 16) | (ord(magic) << 8) | nr


def ior(magic, nr, size):
    return ioc(IOC_READ, magic, nr, size)


def iow(magic, nr, size):
    return ioc(IOC_WRITE, magic, nr, size)


# Spec "ioctls" table (pwm_gpio.md); tools/tests checks these against its hex values.
GET_MODE = ior("C", 1, 8)
SET_MODE = iow("C", 2, 8)
GET_PWM = ior("C", 3, 12)
SET_PWM = iow("C", 4, 12)
START = iow("C", 5, 4)
STOP = iow("C", 6, 4)
GET_LEVEL = iow("C", 7, 8)
SET_LEVEL = iow("C", 8, 8)
IOCTLS = {"GET_MODE": GET_MODE, "SET_MODE": SET_MODE, "GET_PWM": GET_PWM, "SET_PWM": SET_PWM,
          "START": START, "STOP": STOP, "GET_LEVEL": GET_LEVEL, "SET_LEVEL": SET_LEVEL}
# Probes that the driver must reject. Number 9 is GLOBAL_SET (period_ns,
# duty_ns) in the package build: its payload must stay all zeros, so that a
# package-build unit rejects it too (period 0 gives EINVAL) instead of gating
# channels 1-4 off.
BAD_MAGIC = ior("Z", 1, 8)
NUMBER_0 = ior("C", 0, 8)
NUMBER_9 = iow("C", 9, 8)


def pack_index(index):
    return bytearray(struct.pack("<I", index))


def pack_work_mode(index, mode=0):
    return bytearray(struct.pack("<2I", index, mode))


def unpack_work_mode(buf):
    """(index, mode) of an 8-byte work_mode."""
    return struct.unpack("<2I", bytes(buf))


def pack_gpio_level(index, level=0):
    return bytearray(struct.pack("<2I", index, level))


def unpack_gpio_level(buf):
    return struct.unpack("<2I", bytes(buf))


def pack_pwm(index, period_ns=0, duty_ns=0):
    return bytearray(struct.pack("<3I", index, period_ns, duty_ns))


def unpack_pwm(buf):
    """(index, period_ns, duty_ns) of a 12-byte pwm_param."""
    return struct.unpack("<3I", bytes(buf))


def zero_payload(size=8):
    return bytearray(size)


class ChannelGuard(Exception):
    """An ioctl would have addressed a channel this test must not touch."""


def guard(req, buf, probe=None):
    """Refuse every ioctl that is not on channel 5, before it reaches the driver.

    A per-channel command (magic 'C', numbers 1-8) must carry index 5; index
    14 is allowed only with probe="index". Any other request (bad magic,
    number 0 or >= 9) must be a probe (probe="cmd") with an all-zero payload.
    An index in 1-4 is refused in every case."""
    first = struct.unpack_from("<I", bytes(buf))[0] if len(buf) >= 4 else None
    if first in POWER_CHANNELS:
        raise ChannelGuard("refusing ioctl 0x%08X on power channel %d" % (req, first))
    magic, nr = (req >> 8) & 0xFF, req & 0xFF
    if magic == ord("C") and 1 <= nr <= 8:
        if first == HEATER:
            return
        if probe == "index" and first == BAD_INDEX:
            return
        raise ChannelGuard("refusing ioctl 0x%08X on channel %r (only %d)" % (req, first, HEATER))
    if probe == "cmd" and not any(buf):
        return
    raise ChannelGuard("refusing ioctl 0x%08X (not a channel-%d command, or a non-zero probe payload)"
                       % (req, HEATER))


def line_state(text, gpio=HEATER_GPIO):
    """(direction, level) of GPIO in /sys/kernel/debug/gpio TEXT, or None if it
    is not listed (not requested)."""
    return gpio_states(text).get(gpio)


def high_fraction(levels):
    """Fraction of "hi" in LEVELS (a list of "hi"/"lo"); None if empty."""
    return sum(1 for l in levels if l == "hi") / len(levels) if levels else None


def pwm_valid(period_ns, duty_ns):
    """The spec's SET_PWM check: period != 0 and duty <= period."""
    return period_ns != 0 and duty_ns <= period_ns


def restore_plan(saved):
    """The ioctls that put channel 5 back to SAVED = {"mode", "pwm": (period,
    duty), "level"}: always STOP first; SET_PWM with the saved settings if
    SET_PWM accepts them (it returns the line to input); then mode 1 and its
    level if it was a static output. A channel that was running (mode 2) is
    left stopped: the test never leaves the heater running."""
    plan = [("STOP",)]
    period, duty = saved["pwm"]
    if pwm_valid(period, duty):
        plan.append(("SET_PWM", period, duty))
    if saved["mode"] == 1:
        plan.append(("SET_MODE", 1))
        plan.append(("SET_LEVEL", saved["level"]))
    return plan


def not_pwm_logs(lines):
    """The dmesg LINES of a timer firing outside mode 2 (both builds' wording)."""
    return [l for l in lines if re.search(r"NOT in PWM mode|not in PWM mode", l)]


# --- device access ----------------------------------------------------------

class PwmGpio:
    """/dev/pwm-gpio-misc with the spec's ioctls. Every request goes through
    ioctl(), which applies guard() before _sys_ioctl() reaches the driver.
    fcntl.ioctl with a bytearray passes a pointer, copies the result back into
    it and returns the ioctl's return value. Errors raise OSError."""

    def __init__(self):
        self.fd = None

    def open(self):
        if self.fd is None:
            self.fd = os.open(NODE, os.O_RDWR)

    def close(self):
        if self.fd is not None:
            os.close(self.fd)
            self.fd = None

    def _sys_ioctl(self, req, buf):
        self.open()
        return fcntl.ioctl(self.fd, req, buf)

    def ioctl(self, req, buf, probe=None):
        guard(req, buf, probe)
        return self._sys_ioctl(req, buf)

    def errno_of(self, req, buf, probe=None):
        try:
            self.ioctl(req, buf, probe)
        except OSError as e:
            return e.errno
        return None

    def get_mode(self):
        b = pack_work_mode(HEATER)
        self.ioctl(GET_MODE, b)
        return unpack_work_mode(b)[1]

    def set_mode(self, mode):
        return self.ioctl(SET_MODE, pack_work_mode(HEATER, mode))

    def get_pwm(self):
        b = pack_pwm(HEATER)
        self.ioctl(GET_PWM, b)
        return unpack_pwm(b)[1:]                # (period_ns, duty_ns)

    def set_pwm(self, period_ns, duty_ns):
        return self.ioctl(SET_PWM, pack_pwm(HEATER, period_ns, duty_ns))

    def start(self):
        return self.ioctl(START, pack_index(HEATER))

    def stop(self):
        return self.ioctl(STOP, pack_index(HEATER))

    def get_level(self):
        b = pack_gpio_level(HEATER)
        self.ioctl(GET_LEVEL, b)
        return unpack_gpio_level(b)[1]

    def set_level(self, level):
        return self.ioctl(SET_LEVEL, pack_gpio_level(HEATER, level))


P = PwmGpio()
ARGS = None        # set by main()
SAVED = None       # channel 5 at start: {"mode", "pwm", "level"}


def read_gpio_text():
    with open("/sys/kernel/debug/gpio") as f:
        return f.read()


def heater_line():
    """(direction, level) of GPIO 82; Fail if it is not listed."""
    st = line_state(read_gpio_text())
    if st is None:
        raise Fail("gpio %d not in /sys/kernel/debug/gpio" % HEATER_GPIO)
    return st


def fresh():
    """Each case starts with channel 5 stopped: input, mode 0."""
    P.stop()


def dmesg_lines():
    out = subprocess.run(["dmesg"], stdout=subprocess.PIPE, universal_newlines=True, check=True).stdout
    return out.splitlines()


def module_loaded():
    with open("/proc/modules") as f:
        return any(line.split(" ", 1)[0] == MODULE for line in f)


def wait_node(secs=2.0):
    t0 = time.monotonic()
    while time.monotonic() - t0 < secs:
        if os.path.exists(NODE):
            return True
        time.sleep(0.1)
    return os.path.exists(NODE)


def other_holders():
    """["PID COMM", ...] of other processes holding NODE open (they pin the module)."""
    me, out = str(os.getpid()), []
    for pid in os.listdir("/proc"):
        if not pid.isdigit() or pid == me:
            continue
        try:
            fds = os.listdir("/proc/%s/fd" % pid)
        except OSError:
            continue
        for fd in fds:
            try:
                if os.readlink("/proc/%s/fd/%s" % (pid, fd)) == NODE:
                    with open("/proc/%s/comm" % pid) as f:
                        out.append("%s %s" % (pid, f.read().strip()))
                    break
            except OSError:
                pass
    return out


# --- cases ------------------------------------------------------------------

@case("errno_bad_magic")
def errno_bad_magic():
    fresh()
    e = P.errno_of(BAD_MAGIC, zero_payload(), probe="cmd")
    check(e == errno.EINVAL, "magic 'Z' gave errno %r, want EINVAL" % e)


@case("errno_number_0")
def errno_number_0():
    fresh()
    e = P.errno_of(NUMBER_0, zero_payload(), probe="cmd")
    check(e == errno.EINVAL, "number 0 gave errno %r, want EINVAL" % e)


@case("errno_number_9")
def errno_number_9():
    fresh()
    e = P.errno_of(NUMBER_9, zero_payload(), probe="cmd")  # all zeros: see NUMBER_9
    check(e == errno.EINVAL, "number 9 gave errno %r, want EINVAL (factory build)" % e)


@case("errno_index_14")
def errno_index_14():
    fresh()
    e = P.errno_of(GET_MODE, pack_work_mode(BAD_INDEX), probe="index")  # a read
    check(e == errno.EINVAL, "GET_MODE on index %d gave errno %r, want EINVAL" % (BAD_INDEX, e))


@case("errno_set_pwm_duty_gt_period")
def errno_set_pwm_duty_gt_period():
    fresh()
    P.set_pwm(PERIOD, DUTY_10)  # a known valid setting (not started)
    before = P.get_pwm()
    e = P.errno_of(SET_PWM, pack_pwm(HEATER, PERIOD, PERIOD + 1))
    after = P.get_pwm()
    check(e == errno.EINVAL, "SET_PWM duty %d > period %d gave errno %r, want EINVAL" % (PERIOD + 1, PERIOD, e))
    check(after == before, "GET_PWM changed: %r -> %r" % (before, after))


@case("set_mode_2_is_noop")
def set_mode_2_is_noop():
    fresh()
    P.set_pwm(PERIOD, DUTY_10)  # so a PWM, if one wrongly started, is a short 10 %
    try:
        ret = P.set_mode(2)
        mode = P.get_mode()
        line = heater_line()
    finally:
        P.stop()
    check(ret == 0, "SET_MODE 2 returned %r, want 0" % ret)
    check(mode == 0, "mode %d after SET_MODE 2 from 0, want 0" % mode)
    check(line[0] == "in", "gpio %d is %s %s after SET_MODE 2, want in" % ((HEATER_GPIO,) + line))


@case("set_level_needs_mode_1")
def set_level_needs_mode_1():
    fresh()
    mode = P.get_mode()
    e = P.errno_of(SET_LEVEL, pack_gpio_level(HEATER, 0))  # level 0: heater off if accepted
    check(mode == 0, "mode %d after STOP, want 0" % mode)
    check(e == errno.EINVAL, "SET_LEVEL in mode 0 gave errno %r, want EINVAL" % e)


@case("heater_10pct_duty")
def heater_10pct_duty():
    fresh()
    P.set_pwm(PERIOD, DUTY_10)
    levels, dirs, mode, stop_ret = [], set(), None, None
    P.start()
    try:
        mode = P.get_mode()
        t_end = time.monotonic() + HEATER_SECONDS
        while time.monotonic() < t_end:
            st = line_state(read_gpio_text())
            if st is not None:
                dirs.add(st[0])
                levels.append(st[1])
    finally:
        stop_ret = P.stop()
    end = heater_line()
    frac = high_fraction(levels)
    check(mode == 2, "mode %r while running, want 2" % mode)
    check(len(levels) >= MIN_SAMPLES, "only %d samples of gpio %d in %g s" % (len(levels), HEATER_GPIO, HEATER_SECONDS))
    check(dirs == {"out"}, "gpio %d direction while running: %s, want out" % (HEATER_GPIO, sorted(dirs)))
    check(0.05 <= frac <= 0.15, "gpio %d high in %.1f %% of %d samples, want 5-15 %%"
          % (HEATER_GPIO, 100 * frac, len(levels)))
    check(stop_ret == 0, "STOP returned %r, want 0" % stop_ret)
    check(end[0] == "in", "gpio %d is %s %s after STOP, want in" % ((HEATER_GPIO,) + end))
    return "high in %.1f %% of %d samples; end %s %s" % (100 * frac, len(levels), end[0], end[1])


@case("start_stop_storm")
def start_stop_storm():
    fresh()
    before = dmesg_mark(dmesg_lines())
    P.set_pwm(PERIOD, DUTY_10)
    bad_ret = []
    for i in range(1000):
        try:
            P.start()
            time.sleep(random.uniform(0, 0.0003))  # 0-3 periods: STOPs land near edges
        finally:
            r = P.stop()
        if r != 0:
            bad_ret.append((i, r))
    mode = P.get_mode()
    line = heater_line()
    new = dmesg_since(dmesg_lines(), before)
    bad = kernel_problems(new)
    check(not bad_ret, "STOP returned non-zero: %r" % bad_ret[:5])
    check(mode == 0, "mode %d after the storm, want 0" % mode)
    check(line[0] == "in", "gpio %d is %s %s after the storm, want in" % ((HEATER_GPIO,) + line))
    check(not bad, "dmesg: %s" % " | ".join(bad[:5]))
    return "1000 cycles, STOP 0-0.3 ms after START; %d new dmesg lines, %d 'not in PWM mode'" % (
        len(new), len(not_pwm_logs(new)))


@case("set_mode_same_mode")
def set_mode_same_mode():
    """SET_MODE 1 (output, low), SET_LEVEL 1 (heater on), SET_MODE 1 again,
    then GET_LEVEL and GPIO 82's debugfs state: does SET_MODE to the current
    mode do nothing (still high) or drive the line low again? The spec leaves
    it open (INFERRED from eaf). Stock is the reference: PASS prints it;
    ours is compared with --stock-ref. The heater is on for well under
    MAX_HEATER_ON s, and STOP (input, off) runs in finally."""
    fresh()
    t0 = None
    try:
        P.set_mode(1)
        t0 = time.monotonic()
        P.set_level(1)                  # heater on
        ret = P.set_mode(1)
        level = P.get_level()
        line = heater_line()
    finally:
        P.stop()                        # input: heater off
        on = time.monotonic() - t0 if t0 is not None else 0.0
    check(on < MAX_HEATER_ON, "heater on for %.0f ms, want < %.0f ms" % (on * 1000, MAX_HEATER_ON * 1000))
    got = "get_level=%d,gpio%d=%s-%s" % (level, HEATER_GPIO, line[0], line[1])
    return "%s; heater on %.0f ms; second SET_MODE 1 returned %r" % (
        stock_ref(ARGS.which, ARGS.stock_ref, got), on * 1000, ret)


def rmmod_preconditions():
    """SKIP or FAIL unless an rmmod case may run: ours, --holders-stopped, the
    --ko file present and no other holder of NODE."""
    if ARGS.which != "ours":
        raise Skip("ours only (stock removal with a running timer is unresolved)")
    if not ARGS.holders_stopped:
        raise Skip("needs --holders-stopped (no other holder of %s)" % NODE)
    check(os.path.isfile(ARGS.ko), "missing %s; refusing to rmmod without a module to reload" % ARGS.ko)
    held = other_holders()
    check(not held, "%s held by %s; rmmod would fail (stop the holders first)" % (NODE, ", ".join(held)))


def after_rmmod_problem(st):
    """Why GPIO 82's debugfs state ST right after rmmod is wrong, or None. Not
    listed (released) is fine; if listed it must not be driven: "in", or
    "out lo"."""
    if st is None or st[0] == "in" or st == ("out", "lo"):
        return None
    return "after rmmod, gpio %d is %s %s (driven)" % ((HEATER_GPIO,) + st)


def rmmod_and_reinsert(before):
    """rmmod MODULE (the fd is closed), check GPIO 82 is not left driven and
    dmesg since the mark BEFORE has no kernel problem (conf.KERNEL_PROBLEM),
    then insmod --ko and check the
    node is back and GPIO 82 is an input. Returns (problems, gpio 82 after rmmod)."""
    problems, st = [], None
    lines_before = save_lines()
    try:
        r = subprocess.run(["rmmod", MODULE], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           universal_newlines=True)
        if r.returncode:
            problems.append("rmmod failed: %s" % r.stdout.strip())
        else:
            time.sleep(0.5)  # a late timer callback would fire by now
            st = line_state(read_gpio_text())
            why = after_rmmod_problem(st)
            if why:
                problems.append(why)
            bad = kernel_problems(dmesg_since(dmesg_lines(), before))
            if bad:
                problems.append("dmesg after rmmod: %s" % " | ".join(bad[:5]))
    finally:
        if not module_loaded():
            r = subprocess.run(["insmod", ARGS.ko], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               universal_newlines=True)
            if r.returncode:
                problems.append("insmod %s failed: %s" % (ARGS.ko, r.stdout.strip()))
        if wait_node():
            after = line_state(read_gpio_text())
            if after is None or after[0] != "in":
                problems.append("after insmod, gpio %d is %r, want in" % (HEATER_GPIO, after))
        else:
            problems.append("%s missing after insmod" % NODE)
        report_lines(lines_before)
    return problems, st


def save_lines():
    """The seestar-gpios lines before this run's first rmmod, also written to
    SNAP for pwm_restore.py restore. Saved once: nothing restores the lines
    between the rmmod cases, so a later save would record the earlier
    reload's inputs over the good state (OBSERVED 2026-12-03: channel 11 was
    left an input). None without pwm_restore.py."""
    if PR is None:
        print("# pwm_restore.py missing: no seestar-gpios line diff", flush=True)
        return None
    global SNAP_WRITTEN, SNAP_LINES
    if SNAP_LINES is not None:
        return SNAP_LINES
    lines = SNAP_LINES = PR.parse_lines(read_gpio_text())
    try:
        PR.write_snapshot(SNAP, lines)  # stamped with this boot's id
        SNAP_WRITTEN = True
    except OSError as e:
        SNAP_WRITTEN = False
        print("# could not write %s: %r" % (SNAP, e), flush=True)
        try:  # a file from an earlier session must not be restored from
            os.remove(SNAP)
        except OSError:
            pass
    return lines


def report_lines(before):
    """Print how the reload changed the seestar-gpios lines (the reprobe makes
    all 14 inputs). This script drives channel 5 only: the others are put
    back by the imager (1-4) and pwm_restore.py (6-13) after imager.sh start."""
    if PR is None or before is None:
        return
    d = PR.diff(before, PR.parse_lines(read_gpio_text()))
    if not d:
        return
    print("# WARNING: the reload changed %d seestar-gpios lines: %s" % (len(d), "; ".join(map(PR.describe, d))),
          flush=True)
    if SNAP_WRITTEN:
        print("# after imager.sh start: python3 %s restore %s --wait 30" % (os.path.abspath(PR.__file__), SNAP),
              flush=True)
    else:
        print("# no snapshot was saved: restore channel 7 (esp) to out hi by hand, or reboot", flush=True)


def rmmod_detail(st):
    seen = "released (not listed)" if st is None else "%s %s" % st
    return "gpio %d after rmmod: %s; insmod %s; channels 1-4 restart as inputs until the imager restarts" % (
        HEATER_GPIO, seen, ARGS.ko)


@case("rmmod_during_pwm")
def rmmod_during_pwm():
    rmmod_preconditions()
    fresh()
    before = dmesg_mark(dmesg_lines())
    # 0.1 s at 10 %, then STOP (the timer was just cancelled), close, rmmod.
    P.set_pwm(PERIOD, DUTY_10)
    P.start()
    try:
        time.sleep(0.1)
    finally:
        P.stop()
    P.close()  # an open fd would pin the module
    problems, st = rmmod_and_reinsert(before)
    check(not problems, "; ".join(problems))
    return rmmod_detail(st)


@case("rmmod_during_pwm_running")
def rmmod_during_pwm_running():
    rmmod_preconditions()
    fresh()
    before = dmesg_mark(dmesg_lines())
    # START at 10 % and close the fd with the PWM running (release changes no
    # channel); rmmod after 0.1 s: remove must stop the timer.
    P.set_pwm(PERIOD, DUTY_10)
    P.start()
    P.close()
    time.sleep(0.1)
    problems, st = rmmod_and_reinsert(before)
    check(not problems, "; ".join(problems))
    return rmmod_detail(st)


# --- setup and teardown -----------------------------------------------------

def save_state():
    """Channel 5's mode, PWM settings and, in mode 1 only, level (GET_LEVEL
    gives EINVAL in mode 2). Mode 2 means running: only START enters it."""
    mode = P.get_mode()
    return {"mode": mode, "pwm": P.get_pwm(), "level": P.get_level() if mode == 1 else None}


def apply_plan(plan):
    ignore_signals()  # teardown only: it must run to the end
    for op in plan:
        try:
            if op[0] == "STOP":
                P.stop()
            elif op[0] == "SET_PWM":
                P.set_pwm(op[1], op[2])
            elif op[0] == "SET_MODE":
                P.set_mode(op[1])
            elif op[0] == "SET_LEVEL":
                P.set_level(op[1])
        except Exception as e:  # keep going: the remaining steps matter more
            print("# teardown %r failed: %r" % (op, e), flush=True)


def teardown():
    ignore_signals()  # a signal now must not cut the restore short
    if SAVED is None:  # nothing saved: just stop
        apply_plan([("STOP",)])
    else:
        apply_plan(restore_plan(SAVED))
        if SAVED["mode"] == 2:
            print("# channel 5 was running at start (PWM %r); left STOPPED, settings restored. "
                  "The imager re-applies its heater setting when it restarts." % (SAVED["pwm"],), flush=True)
        if SAVED["mode"] == 1 and SAVED["level"]:
            print("# channel 5 restored as a static HIGH output (as found): the heater is on", flush=True)
    try:
        mode = P.get_mode()
        print("# end: channel 5 mode %d, PWM %r, level %s; gpio %d %s"
              % (mode, P.get_pwm(), P.get_level() if mode == 1 else "-", HEATER_GPIO,
                 " ".join(line_state(read_gpio_text()) or ("not listed",))), flush=True)
    except Exception as e:
        print("# end state unreadable: %r" % e, flush=True)
    P.close()


def preconditions():
    if os.geteuid() != 0:
        return "run as root (debugfs, rmmod)"
    if not os.path.exists(NODE):
        return "%s missing; is %s loaded?" % (NODE, MODULE)
    if process_running("zwoair_imager"):
        return "zwoair_imager is running; run imager.sh stop first"
    return None


def main():
    global ARGS, SAVED
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--which", choices=("stock", "ours"), required=True)
    p.add_argument("--case", dest="only", metavar="NAME")
    p.add_argument("--ko", default="/tmp/ours/pwm_gpio.ko", help="our module, re-inserted by the rmmod_* cases")
    p.add_argument("--holders-stopped", action="store_true",
                   help="nothing else holds %s (the rmmod_* cases SKIP without it)" % NODE)
    p.add_argument("--stock-ref", metavar="VALUE",
                   help="ours: the ref= value set_mode_same_mode printed on stock (it SKIPs without it)")
    ARGS = p.parse_args()
    exit_on_signals()  # SIGTERM/SIGHUP: the same teardown as finally
    why = preconditions()
    if why:
        print("ABORT: " + why, flush=True)
        sys.exit(64)
    try:
        SAVED = save_state()
        print("# pwm_gpio conformance, which=%s, channel %d only; saved mode %d, PWM %r, level %s; gpio %d %s"
              % (ARGS.which, HEATER, SAVED["mode"], SAVED["pwm"],
                 "-" if SAVED["level"] is None else SAVED["level"], HEATER_GPIO,
                 " ".join(line_state(read_gpio_text()) or ("not listed",))), flush=True)
        run(CASES, ARGS.only)
    finally:
        teardown()


if __name__ == "__main__":
    main()
