#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/eaf.md, freestar commit c6a2e77.
"""On the scope, as root, with the imager stopped (imager.sh stop): conformance
test of the loaded eaf module against docs/specs/drivers/eaf.md.

    eaf_conf.py --which stock|ours [--case NAME] [--ko PATH]
                [--gating confirmed|unconfirmed] [--gating-wait SECONDS]
                [--first-dir 0|1]

Needs conf.py in the same directory. THE FOCUSER MOVES: channel 3 is STEP,
6 is DIR (0 = towards higher positions), 10 is ENABLE (active-low). Every
train sent with ENABLE low is paired with an equal train in the other
direction (net zero); --first-dir picks the direction of the first leg. A
ledger of the steps believed emitted is kept, and a non-zero balance is
driven back at exit (unless a train timed out). At start it saves the level
of every static output (mode 1) and writes them back at exit, ENABLE always
high (the imager's idle state); channel 3 is left stopped (STOP).

With --gating confirmed (the default) some cases send trains with ENABLE
high (blocked: no motion) on STEP only. enable_gating_check runs only when
named with --case; it pulses STEP with
ENABLE high while the owner watches the focuser. Exit status: the number of
failed cases; 64 if a precondition is not met.
"""
import argparse
import ctypes
import errno
import fcntl
import os
import random
import struct
import subprocess
import sys
import time

sys.dont_write_bytecode = True  # leave no root-owned __pycache__ on the scope
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from conf import CASES, Fail, Skip, case, check, gpio_states, dmesg_mark, dmesg_since, exit_on_signals, ignore_signals, kernel_problems, process_running, run  # noqa: E402

NODE = "/dev/eaf-misc"
MODULE = "eaf"
NCHAN = 13                      # S50 DT: channels 0-12
STEP, DIR, ENABLE = 3, 6, 10    # ENABLE is active-low
# Linux GPIO numbers of channels 0-12: GPIO3 (base 96) A4 A5 A6 A7 B0 B1 B2
# B3 B4 C0 C1 C2 C3 (spec channel table; 103/106/113 as in eaf_sample.py).
CHAN_GPIO = (100, 101, 102, 103, 104, 105, 106, 107, 108, 112, 113, 114, 115)
P1500US = 1500000
DUTY = 50
EXPLICIT_ONLY = ("enable_gating_check",)
MAX_COMPENSATE = 500            # larger balances are reported, not driven
UNLIMITED = 0xFFFFFFFF          # SET_PWM count 0 is stored as this

# --- pure helpers (unit-tested in tools/tests/test_eaf_conf.py) --------------

IOC_WRITE, IOC_READ = 1, 2


def ioc(direction, magic, nr, size):
    """Linux _IOC(): dir in bits 30-31, size 16-29, type 8-15, number 0-7."""
    return (direction << 30) | (size << 16) | (ord(magic) << 8) | nr


def ior(magic, nr, size):
    return ioc(IOC_READ, magic, nr, size)


def iow(magic, nr, size):
    return ioc(IOC_WRITE, magic, nr, size)


# Spec "ioctls" table (eaf.md); tools/tests checks these against its hex values.
GET_MODE = ior("E", 1, 12)
SET_MODE = iow("E", 2, 12)
GET_PWM = ior("E", 3, 20)
SET_PWM = iow("E", 4, 20)
START = iow("E", 5, 4)
STOP = iow("E", 6, 4)
GET_LEVEL = iow("E", 7, 8)
SET_LEVEL = iow("E", 8, 8)
IOCTLS = {"GET_MODE": GET_MODE, "SET_MODE": SET_MODE, "GET_PWM": GET_PWM, "SET_PWM": SET_PWM,
          "START": START, "STOP": STOP, "GET_LEVEL": GET_LEVEL, "SET_LEVEL": SET_LEVEL}


def pack_index(index):
    return bytearray(struct.pack("<I", index))


def pack_work_mode(index, mode=0, cntr=0):
    return bytearray(struct.pack("<3I", index, mode, cntr))


def unpack_work_mode(buf):
    """(index, mode, cntr) of a 12-byte work_mode."""
    return struct.unpack("<3I", bytes(buf))


def pack_gpio_level(index, level=0):
    return bytearray(struct.pack("<2I", index, level))


def unpack_gpio_level(buf):
    return struct.unpack("<2I", bytes(buf))


def pack_pwm(index, period_ns=0, duty=0, cntr=0, backlash=0):
    return bytearray(struct.pack("<5I", index, period_ns, duty, cntr, backlash))


def unpack_pwm(buf):
    """(index, period_ns, duty, cntr, backlash) of a 20-byte pwm_param."""
    return struct.unpack("<5I", bytes(buf))


def train_duration(trace, count):
    """Seconds from the first sample with remaining < COUNT to the first later
    (or same) sample with remaining == 0. TRACE is [(monotonic_t, remaining)]
    in time order. None if the train never started or never finished."""
    t0 = None
    for t, rem in trace:
        if t0 is None and rem < count:
            t0 = t
        if t0 is not None and rem == 0:
            return t - t0
    return None


def stopped_emitted(count, completed):
    """Rising edges emitted by a backlash-free train of COUNT stopped after
    COMPLETED counted pulses. The line rises at START and each count happens at
    the end of a low phase (spec, Pulse train 1 and 4), so unless all COUNT
    completed, a partial pulse has already risen."""
    completed = max(0, min(completed, count))
    return completed if completed >= count else completed + 1


# --- device access ----------------------------------------------------------

class Eaf:
    """/dev/eaf-misc with the spec's ioctls. fcntl.ioctl with a bytearray
    passes a pointer, copies the result back into it and returns the ioctl's
    return value (STOP's completed count). Errors raise OSError."""

    def __init__(self):
        self.fd = None

    def open(self):
        if self.fd is None:
            self.fd = os.open(NODE, os.O_RDWR)

    def close(self):
        if self.fd is not None:
            os.close(self.fd)
            self.fd = None

    def ioctl(self, req, buf):
        self.open()
        return fcntl.ioctl(self.fd, req, buf)

    def errno_of(self, req, buf):
        try:
            self.ioctl(req, buf)
        except OSError as e:
            return e.errno
        return None

    def errno_at(self, req, addr):
        """The errno of ioctl REQ with the raw address ADDR as its argument
        (None if it succeeded). For a bad user pointer: fcntl.ioctl only passes
        buffers, so this calls libc directly. The request does not fit a C int
        (0x800C4501), hence the unsigned long."""
        self.open()
        libc = ctypes.CDLL(None, use_errno=True)
        fn = libc.ioctl
        fn.argtypes = [ctypes.c_int, ctypes.c_ulong, ctypes.c_void_p]
        fn.restype = ctypes.c_int
        return ctypes.get_errno() if fn(self.fd, req, addr) < 0 else None

    def get_mode(self, ch):
        b = pack_work_mode(ch)
        self.ioctl(GET_MODE, b)
        return unpack_work_mode(b)[1:]          # (mode, remaining)

    def set_mode(self, ch, mode):
        self.ioctl(SET_MODE, pack_work_mode(ch, mode))

    def get_pwm(self, ch):
        b = pack_pwm(ch)
        self.ioctl(GET_PWM, b)
        return unpack_pwm(b)[1:]                # (period_ns, duty, cntr, backlash)

    def set_pwm(self, ch, period_ns, duty, cntr, backlash=0):
        self.ioctl(SET_PWM, pack_pwm(ch, period_ns, duty, cntr, backlash))

    def start(self, ch):
        return self.ioctl(START, pack_index(ch))

    def stop(self, ch):
        return self.ioctl(STOP, pack_index(ch))

    def get_level(self, ch):
        b = pack_gpio_level(ch)
        self.ioctl(GET_LEVEL, b)
        return unpack_gpio_level(b)[1]

    def set_level(self, ch, level):
        self.ioctl(SET_LEVEL, pack_gpio_level(ch, level))


E = Eaf()
ARGS = None        # set by main()
ENABLED = False    # True while ENABLE (ch 10) is driven low by us
CUR_DIR = 0
NET = 0            # steps sent with ENABLE low: + towards higher (DIR 0), - lower
NET_GATED = 0      # steps sent with ENABLE high under --gating unconfirmed (reported only)
SUSPECT = False    # a train timed out: the ledger is not trusted


def gated():
    return ARGS.gating == "confirmed"


def enable(on):
    global ENABLED
    E.set_level(ENABLE, 0 if on else 1)
    ENABLED = on


def set_dir(d):
    global CUR_DIR
    E.set_level(DIR, d)
    CUR_DIR = d


def account(direction, pulses):
    """Record PULSES steps in DIRECTION if they can have moved the motor.
    ENABLE low: in NET, which teardown drives back (with ENABLE low).
    ENABLE high: blocked when gating is confirmed (OBSERVED 2026-12-03), so
    not booked; under --gating unconfirmed they go to NET_GATED, which is
    only reported, never driven back: driving them back with ENABLE low
    would move the motor if gating in fact works."""
    global NET, NET_GATED
    steps = pulses if direction == 0 else -pulses
    if ENABLED:
        NET += steps
    elif not gated():
        NET_GATED += steps


def legs():
    """The two directions of a net-zero pair, --first-dir first."""
    return (ARGS.first_dir, 1 - ARGS.first_dir)


def wait_done(direction, count, backlash=0, timeout=2.0, trace=None):
    """Poll GET_MODE on STEP about every 1 ms until mode 2 with remaining 0;
    then account COUNT + BACKLASH pulses. On timeout or a mode change: STOP,
    account the estimate, mark the ledger suspect and fail."""
    global SUSPECT
    booked = False
    try:  # first: a signal from here on still books the train below
        t_end = time.monotonic() + timeout
        while True:
            mode, rem = E.get_mode(STEP)
            if trace is not None:
                trace.append((time.monotonic(), rem))
            if mode == 2 and rem == 0:
                booked = True  # before account(): an exception now must not book it again
                account(direction, count + backlash)
                return
            if mode != 2 or time.monotonic() > t_end:
                done = E.stop(STEP)
                booked = True
                account(direction, stopped_emitted(count, done) + backlash)
                SUSPECT = True
                raise Fail("train of %d (dir %d) did not end: mode %d remaining %d after %.1f s; STOP returned %d"
                           % (count, direction, mode, rem, timeout, done))
            time.sleep(0.001)
    except Fail:
        raise
    except BaseException:
        if booked:
            raise
        # SIGTERM/SIGHUP (SystemExit) or Ctrl-C mid-train: STOP and book what
        # it emitted now, while ENABLE is as it was, then let teardown drive
        # it back. Backlash pulses come first and are not counted, so with
        # backlash the estimate is not exact: the ledger is then suspect.
        done = E.stop(STEP)
        account(direction, stopped_emitted(count, done) + backlash)
        if backlash:
            SUSPECT = True
        raise


def train(direction, count, period=P1500US, backlash=0, timeout=2.0, trace=None, after_start=None):
    """SET_PWM + START on STEP in DIRECTION, then wait until it ends. The
    count is never 0 (unlimited). AFTER_START() runs right after START."""
    assert count > 0
    set_dir(direction)
    E.set_pwm(STEP, period, DUTY, count, backlash)
    E.start(STEP)
    try:
        if after_start is not None:
            after_start()
    finally:
        wait_done(direction, count, backlash, timeout, trace)


def pair(count, period=P1500US, backlash=0, timeout=2.0, traces=None):
    """Net-zero pair: ENABLE low, COUNT pulses one way, COUNT back, ENABLE high."""
    enable(True)
    try:
        for i, d in enumerate(legs()):
            train(d, count, period, backlash, timeout, None if traces is None else traces[i])
    finally:
        enable(False)


def fresh():
    """Each case starts with STEP stopped (input, mode 0) and ENABLE high."""
    E.stop(STEP)
    enable(False)


def read_gpio_text():
    with open("/sys/kernel/debug/gpio") as f:
        return f.read()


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

@case("open_ioctl_numbers")
def open_ioctl_numbers():
    fresh()
    for ch in range(NCHAN):
        E.get_mode(ch)
        E.get_pwm(ch)
    bad = []
    for name, buf in (("GET_MODE", pack_work_mode(NCHAN)), ("GET_PWM", pack_pwm(NCHAN))):
        e = E.errno_of(IOCTLS[name], buf)
        if e != errno.EINVAL:
            bad.append("%s on channel %d gave errno %r, want EINVAL" % (name, NCHAN, e))
    check(not bad, "; ".join(bad))


@case("errno_bad_magic")
def errno_bad_magic():
    fresh()
    e = E.errno_of(ior("Z", 1, 12), pack_work_mode(STEP))
    check(e == errno.EINVAL, "magic 'Z' gave errno %r, want EINVAL" % e)


@case("errno_number_0")
def errno_number_0():
    fresh()
    e = E.errno_of(ior("E", 0, 12), pack_work_mode(STEP))
    check(e == errno.EINVAL, "number 0 gave errno %r, want EINVAL" % e)


@case("errno_number_9")
def errno_number_9():
    fresh()
    e = E.errno_of(ior("E", 9, 12), pack_work_mode(STEP))
    check(e == errno.EINVAL, "number 9 gave errno %r, want EINVAL" % e)


@case("errno_duty_101")
def errno_duty_101():
    fresh()
    before = E.get_pwm(STEP)
    e = E.errno_of(SET_PWM, pack_pwm(STEP, P1500US, 101, 7, 0))
    after = E.get_pwm(STEP)
    check(e == errno.EINVAL, "SET_PWM duty 101 gave errno %r, want EINVAL" % e)
    check(after == before, "GET_PWM changed: %r -> %r" % (before, after))


@case("errno_start_period_0")
def errno_start_period_0():
    fresh()  # ENABLE high
    set_dir(ARGS.first_dir)
    E.set_pwm(STEP, 0, DUTY, 1)
    e = E.errno_of(START, pack_index(STEP))
    if e is None:  # it started: stop it and book the pulse it may have made
        account(CUR_DIR, stopped_emitted(1, E.stop(STEP)))
    check(e == errno.EINVAL, "START with period 0 gave errno %r, want EINVAL" % e)


@case("errno_start_twice")
def errno_start_twice():
    fresh()
    got = []
    enable(True)
    try:
        d0, d1 = legs()
        train(d0, 20, after_start=lambda: got.append(E.errno_of(START, pack_index(STEP))))
        train(d1, 20)
    finally:
        enable(False)
    check(got == [errno.EINVAL], "second START gave errno %r, want EINVAL" % got)


@case("set_pwm_returns_to_input")
def set_pwm_returns_to_input():
    fresh()  # ENABLE high; STEP as an output low is its idle level after a train
    E.set_mode(STEP, 1)
    m1 = E.get_mode(STEP)[0]
    E.set_pwm(STEP, P1500US, DUTY, 1)
    m2 = E.get_mode(STEP)[0]
    check(m1 == 1, "after SET_MODE 1, mode %d" % m1)
    check(m2 == 0, "after SET_PWM, mode %d, want 0" % m2)


@case("count_and_remaining")
def count_and_remaining():
    fresh()
    got = []
    enable(True)
    try:
        for d in legs():
            train(d, 20)
            mode, rem = E.get_mode(STEP)
            got.append((d, mode, rem, E.stop(STEP)))
    finally:
        enable(False)
    # STOP returns configured - remaining also after a train ended by itself
    # (OBSERVED stock 2026-12-02: 20; Ruling 9).
    bad = ["dir %d: mode %d remaining %d, STOP returned %d" % g for g in got if g[1:] != (2, 0, 20)]
    check(not bad, "want mode 2, remaining 0, STOP 20: " + "; ".join(bad))


@case("stop_returns_completed")
def stop_returns_completed():
    fresh()
    d0, d1 = legs()
    enable(True)
    try:
        set_dir(d0)
        E.set_pwm(STEP, P1500US, DUTY, 400)
        E.start(STEP)
        try:
            time.sleep(0.1)
            pre_rem = E.get_mode(STEP)[1]
        finally:
            ret = E.stop(STEP)
            account(d0, stopped_emitted(400, ret))
        post = E.get_mode(STEP)
        back = stopped_emitted(400, ret)
        train(d1, back)  # the rising edges the stopped leg made
    finally:
        enable(False)
    pre_done = 400 - pre_rem
    check(ret > 0, "STOP returned %d, want > 0" % ret)
    check(pre_done <= ret <= 400, "STOP returned %d, want %d..400 (completed before STOP)" % (ret, pre_done))
    return ("STOP returned %d; completed before STOP %d; after STOP mode %d remaining %d (400-remaining=%d); "
            "reverse leg %d" % (ret, pre_done, post[0], post[1], 400 - post[1], back))


@case("backlash_excluded")
def backlash_excluded():
    fresh()
    traces = ([], [])
    pair(10, backlash=5, traces=traces)
    worst = max(rem for tr in traces for _, rem in tr)
    check(worst <= 10, "remaining reached %d with count 10, backlash 5" % worst)


@case("ramp_500us_duration")
def ramp_500us_duration():
    fresh()
    traces = ([], [])
    pair(400, period=500000, timeout=3.0, traces=traces)
    durs = [train_duration(tr, 400) for tr in traces]
    check(None not in durs, "could not measure a train: %r" % durs)
    check(all(d < 2.0 for d in durs), "a train took over 2 s: %r" % durs)
    return "%.1f ms / %.1f ms" % (durs[0] * 1000, durs[1] * 1000)


@case("start_stop_storm")
def start_stop_storm():
    fresh()
    before = dmesg_mark(dmesg_lines())
    if gated():
        # ENABLE high blocks steps: STOP after a random 0-2 ms, so some STOPs
        # land near the timer's expiries (0.75 ms edge, 1.5 ms end of train).
        set_dir(ARGS.first_dir)
        for _ in range(1000):
            E.set_pwm(STEP, P1500US, DUTY, 1)
            E.start(STEP)
            time.sleep(random.uniform(0, 0.002))
            account(CUR_DIR, stopped_emitted(1, E.stop(STEP)))  # books nothing while gated
        detail = "ENABLE high, STOP 0-2 ms after START"
    else:
        # One real pulse per cycle, DIR flipped each cycle: net zero over 1000.
        enable(True)
        try:
            for i in range(1000):
                d = (ARGS.first_dir + i) % 2
                train(d, 1, timeout=0.5)
                E.stop(STEP)
        finally:
            enable(False)
        detail = "ENABLE low, one pulse per cycle, DIR flipped; STOP-versus-expiry race not covered"
    mode = E.get_mode(STEP)[0]
    bad = kernel_problems(dmesg_since(dmesg_lines(), before))
    check(mode == 0, "mode %d after the storm, want 0" % mode)
    check(not bad, "dmesg: %s" % " | ".join(bad[:5]))
    return detail


def needs_gating():
    if not gated():
        raise Skip("needs --gating confirmed (ENABLE high must block steps)")


@case("get_level_mode2_einval")
def get_level_mode2_einval():
    """ENABLE high, a net-zero pair of 2-pulse trains: each ends by itself in
    mode 2 (spec Pulse train 5), where GET_LEVEL gives EINVAL (spec ioctl 7)."""
    fresh()  # ENABLE high
    got = []
    for d in legs():
        train(d, 2)
        got.append((E.get_mode(STEP)[0], E.errno_of(GET_LEVEL, pack_gpio_level(STEP))))
        E.stop(STEP)
    check(all(m == 2 for m, _ in got), "mode after the trains %r, want 2" % [m for m, _ in got])
    check(all(e == errno.EINVAL for _, e in got), "GET_LEVEL in mode 2 gave errno %r, want EINVAL"
          % [e for _, e in got])


@case("set_level_outside_mode1_einval")
def set_level_outside_mode1_einval():
    """SET_LEVEL in mode 0 gives EINVAL (spec ioctl 8). Level 0: nothing
    would go high if it were accepted."""
    fresh()  # STEP mode 0
    mode = E.get_mode(STEP)[0]
    e = E.errno_of(SET_LEVEL, pack_gpio_level(STEP, 0))
    after = E.get_mode(STEP)[0]
    check(mode == 0, "mode %d after STOP, want 0" % mode)
    check(e == errno.EINVAL, "SET_LEVEL in mode 0 gave errno %r, want EINVAL" % e)
    check(after == 0, "mode %d after the refused SET_LEVEL, want 0" % after)


@case("set_mode_leaving_2_halts")
def set_mode_leaving_2_halts():
    """ENABLE high: START 400 at 1.5 ms, SET_MODE 0 after 50 ms. Leaving mode
    2 stops the train first and mode 0 makes the line an input (spec ioctl
    2). The remaining count kept afterwards is not specified: printed."""
    needs_gating()
    fresh()
    set_dir(ARGS.first_dir)
    E.set_pwm(STEP, P1500US, DUTY, 400)
    E.start(STEP)
    try:
        time.sleep(0.05)
        pre = E.get_mode(STEP)
    finally:
        E.set_mode(STEP, 0)
    post = E.get_mode(STEP)
    time.sleep(0.05)
    later = E.get_mode(STEP)
    line = gpio_states(read_gpio_text()).get(CHAN_GPIO[STEP])
    stop_ret = E.stop(STEP)
    account(CUR_DIR, stopped_emitted(400, 400 - post[1]))  # ENABLE high: books nothing when gated
    check(pre[0] == 2, "mode %d while running, want 2" % pre[0])
    check(post[0] == 0, "mode %d after SET_MODE 0, want 0" % post[0])
    check(later == post, "still counting after SET_MODE 0: %r then %r" % (post, later))
    check(line is not None and line[0] == "in", "gpio %d %r after SET_MODE 0, want in" % (CHAN_GPIO[STEP], line))
    return ("remaining before %d, after SET_MODE 0 %d (400-remaining=%d), 50 ms later %d; line %s; "
            "STOP after returned %d" % (pre[1], post[1], 400 - post[1], later[1], " ".join(line), stop_ret))


@case("efault_bad_pointer")
def efault_bad_pointer():
    """GET_MODE with the user pointer 1: the index copy faults, EFAULT (spec
    "ioctls": a failed user copy gives -EFAULT). Read-only, nothing moves."""
    fresh()
    e = E.errno_at(GET_MODE, 1)
    check(e == errno.EFAULT, "GET_MODE with pointer 1 gave errno %r, want EFAULT" % e)


@case("unlimited_train_counts_down")
def unlimited_train_counts_down():
    """ENABLE high, count 0 (unlimited, stored 0xFFFFFFFF): remaining starts
    at 0xFFFFFFFF and falls; STOP after about 50 ms returns the completed
    count, 0xFFFFFFFF - remaining (spec SET_PWM, GET_MODE and STOP)."""
    needs_gating()
    fresh()
    check(E.get_level(ENABLE) == 1, "ENABLE is not high; refusing an unlimited train")
    set_dir(ARGS.first_dir)
    E.set_pwm(STEP, P1500US, DUTY, 0)
    stored = E.get_pwm(STEP)[2]
    trace, ret = [], None
    E.start(STEP)
    try:
        t_end = time.monotonic() + 0.05
        while time.monotonic() < t_end:
            trace.append(E.get_mode(STEP)[1])
            time.sleep(0.001)
    finally:
        ret = E.stop(STEP)
    post = E.get_mode(STEP)
    account(CUR_DIR, stopped_emitted(UNLIMITED, ret))  # ENABLE high: books nothing (gated)
    check(trace, "no GET_MODE sample in the 50 ms window; STOP returned %d" % ret)
    first, last = trace[0], trace[-1]
    check(stored == UNLIMITED, "GET_PWM count %d after SET_PWM count 0, want %d" % (stored, UNLIMITED))
    check(UNLIMITED - first <= 10, "first remaining %d, want about %d" % (first, UNLIMITED))
    check(all(a >= b for a, b in zip(trace, trace[1:])), "remaining went up: %r" % trace[:10])
    check(last < first, "remaining did not fall in 50 ms (%d)" % first)
    check(ret == UNLIMITED - post[1], "STOP returned %d, want %d - remaining %d = %d"
          % (ret, UNLIMITED, post[1], UNLIMITED - post[1]))
    check(UNLIMITED - last <= ret, "STOP returned %d, fewer than the %d counted before it" % (ret, UNLIMITED - last))
    return ("GET_PWM count %d; remaining first %d, last %d (%d samples); STOP returned %d; after STOP mode %d "
            "remaining %d" % (stored, first, last, len(trace), ret, post[0], post[1]))


@case("rmmod_during_train")
def rmmod_during_train():
    if ARGS.which != "ours":
        raise Skip("ours only")
    if not gated():
        raise Skip("needs --gating confirmed (ENABLE high must block steps)")
    check(os.path.isfile(ARGS.ko), "missing %s; refusing to rmmod without a module to reload" % ARGS.ko)
    held = other_holders()
    check(not held, "%s held by %s; rmmod would fail (stop the holders first)" % (NODE, ", ".join(held)))
    fresh()
    before = dmesg_mark(dmesg_lines())
    set_dir(ARGS.first_dir)
    E.set_pwm(STEP, P1500US, DUTY, 200)
    E.start(STEP)
    E.close()  # release does not stop the train; an open fd would pin the module
    problems = []
    try:
        time.sleep(0.1)
        r = subprocess.run(["rmmod", MODULE], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           universal_newlines=True)
        if r.returncode:
            problems.append("rmmod failed: %s" % r.stdout.strip())
        else:
            time.sleep(0.5)  # a late timer callback would fire by now
            st = gpio_states(read_gpio_text())
            outs = [n for n in CHAN_GPIO if n in st and st[n][0] == "out"]
            if outs:
                problems.append("after rmmod, gpio %s still outputs" % ",".join(map(str, outs)))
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
            st = gpio_states(read_gpio_text())
            notin = [n for n in CHAN_GPIO if st.get(n, ("?",))[0] != "in"]
            if notin:
                problems.append("after insmod, gpio %s not inputs" % ",".join(map(str, notin)))
            restore_outputs(SAVED)
        else:
            problems.append("%s missing after insmod" % NODE)
    check(not problems, "; ".join(problems))


@case("enable_gating_check")
def enable_gating_check():
    fresh()  # ENABLE high
    print("# ENABLE GATING CHECK: in %d s, 20 pulses at 1.5 ms on STEP with ENABLE HIGH (dir %d),"
          " then 20 with DIR flipped. Watch and listen at the focuser." % (ARGS.gating_wait, ARGS.first_dir),
          flush=True)
    time.sleep(ARGS.gating_wait)
    d0, d1 = legs()
    print("# sending now", flush=True)
    train(d0, 20)
    train(d1, 20)
    print("# done; did the focuser move or make a sound?", flush=True)
    return "sent 20 + 20 pulses with ENABLE high; ask the owner what they saw"


# --- setup and teardown -----------------------------------------------------

SAVED = {}


def save_outputs():
    """{channel: level} for every channel in mode 1 except STEP. GET_LEVEL only
    in mode 1 (in mode 0 it logs a line)."""
    saved = {}
    for ch in range(NCHAN):
        if ch != STEP and E.get_mode(ch)[0] == 1:
            saved[ch] = E.get_level(ch)
    return saved


def restore_outputs(saved):
    """ENABLE high first, then every other saved output to its level; DIR is
    an output even if it was not saved."""
    global ENABLED
    E.set_mode(ENABLE, 1)
    E.set_level(ENABLE, 1)
    ENABLED = False
    for ch in sorted(saved):
        if ch != ENABLE:
            E.set_mode(ch, 1)
            E.set_level(ch, saved[ch])
    E.set_mode(DIR, 1)


def say(msg):
    """print, but never raise: after an ssh drop stdout may be a dead tty,
    and the teardown must still finish."""
    try:
        print(msg, flush=True)
    except Exception:
        pass


def compensate():
    """Drive the ENABLE-low ledger's balance back to zero (bounded, never after
    a timeout). The ENABLE-high balance (NET_GATED) is only reported."""
    if NET_GATED:
        say("# %+d steps sent with ENABLE high under --gating unconfirmed: NOT driven back "
            "(if ENABLE high does not block steps, the focuser is off by that much)" % NET_GATED)
    if NET == 0:
        return
    if SUSPECT or abs(NET) > MAX_COMPENSATE:
        say("# NOT compensating a balance of %+d steps (%s); the focuser position may be off"
            % (NET, "a train timed out" if SUSPECT else "too large"))
        return
    n, d = abs(NET), (1 if NET > 0 else 0)
    say("# compensating %+d steps (%d pulses, dir %d)" % (NET, n, d))
    enable(True)
    try:
        train(d, n)
    finally:
        enable(False)


def teardown():
    ignore_signals()  # a signal now must not cut the compensation short
    for what, fn in (("stop STEP", lambda: E.stop(STEP)),
                     ("restore outputs", lambda: restore_outputs(SAVED)),  # DIR/ENABLE usable
                     ("compensate", compensate),
                     ("restore outputs", lambda: restore_outputs(SAVED)),
                     ("stop STEP", lambda: E.stop(STEP))):
        try:
            fn()
        except Exception as e:  # keep going: the remaining steps matter more
            say("# teardown %s failed: %r" % (what, e))
    try:
        say("# end: outputs %s, STEP mode/remaining %r, step ledger %+d%s"
            % (sorted((ch, E.get_level(ch)) for ch in range(NCHAN) if ch != STEP and E.get_mode(ch)[0] == 1),
               E.get_mode(STEP), NET,
               "" if gated() else " (ENABLE high, not driven back: %+d)" % NET_GATED))
    except Exception as e:
        say("# end state unreadable: %r" % e)
    E.close()


def preconditions():
    if os.geteuid() != 0:
        return "run as root (debugfs, rmmod)"
    if not os.path.exists(NODE):
        return "%s missing; is %s loaded?" % (NODE, MODULE)
    if process_running("zwoair_imager"):
        return "zwoair_imager is running; run imager.sh stop first"
    return None


def parse_args(argv=None):
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--which", choices=("stock", "ours"), required=True)
    p.add_argument("--case", dest="only", metavar="NAME")
    p.add_argument("--ko", default="/tmp/ours/eaf.ko", help="our module, re-inserted by rmmod_during_train")
    p.add_argument("--gating", choices=("confirmed", "unconfirmed"), default="confirmed",
                   help="whether ENABLE high blocks steps (default confirmed: OBSERVED 2026-12-03 with "
                        "enable_gating_check, eaf.md channel table)")
    p.add_argument("--gating-wait", type=float, default=10.0, metavar="SECONDS",
                   help="lead-in before enable_gating_check pulses")
    p.add_argument("--first-dir", type=int, choices=(0, 1), default=0,
                   help="direction of each pair's first leg (0 = towards higher positions)")
    return p.parse_args(argv)


def main():
    global ARGS, SAVED
    ARGS = parse_args()
    exit_on_signals()  # SIGTERM/SIGHUP: the same teardown as finally
    why = preconditions()
    if why:
        print("ABORT: " + why, flush=True)
        sys.exit(64)
    SAVED = save_outputs()
    print("# eaf conformance, which=%s gating=%s first_dir=%d; saved outputs %s"
          % (ARGS.which, ARGS.gating, ARGS.first_dir, sorted(SAVED.items())), flush=True)
    if SAVED.get(ENABLE, 1) != 1:
        print("# ENABLE was low at start; it will be restored HIGH", flush=True)
    cases = CASES if ARGS.only else [c for c in CASES if c[0] not in EXPLICIT_ONLY]
    try:
        restore_outputs(SAVED)  # ENABLE high, DIR an output
        run(cases, ARGS.only)
    finally:
        teardown()


if __name__ == "__main__":
    main()
