#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwrled_gpio.md, freestar commit 460123a.
"""On the scope, as root, with the imager stopped (imager.sh stop): conformance
test of the loaded pwrled_gpio module against docs/specs/drivers/pwrled_gpio.md.

    pwrled_conf.py --which stock|ours [--case NAME] [--ko PATH] [--stock-ref VALUE]

Needs conf.py in the same directory. The LED changes colour while it runs.
At exit (also after a failure, Ctrl-C, SIGTERM or SIGHUP) it writes back the style the imager
had set, read first as led_style.py does. Exit status: the number of failed
cases; 64 if a precondition is not met.
"""
import argparse
import ctypes
import errno
import os
import subprocess
import sys
import time

sys.dont_write_bytecode = True  # leave no root-owned __pycache__ on the scope
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from conf import CASES, Skip, case, check, dmesg_mark, dmesg_since, exit_on_signals, ignore_signals, kernel_problems, process_running, read_gpio_levels, run, stock_ref  # noqa: E402

NODE = "/dev/pwrled-misc"
MODULE = "pwrled_gpio"
LINES = (85, 86, 87)  # groups A, B, C; raw high = on
STEADY = {"0": (), "1": (85,), "2": (86,), "3": (85, 86), "10": (87,)}
ARGS = None  # set by main()


def write(payload):
    """Write PAYLOAD (bytes, no newline added); returns the byte count or raises OSError."""
    fd = os.open(NODE, os.O_WRONLY)
    try:
        return os.write(fd, payload)
    finally:
        os.close(fd)


def write_errno(payload):
    """The errno of writing PAYLOAD, or None if it succeeded."""
    try:
        write(payload)
    except OSError as e:
        return e.errno
    return None


def read_cmd():
    """(return value of read(), buffer text). Stock fills the buffer but returns
    0, so os.read would see nothing; call libc read directly."""
    libc = ctypes.CDLL(None, use_errno=True)
    buf = ctypes.create_string_buffer(21)
    fd = os.open(NODE, os.O_RDONLY)
    try:
        n = libc.read(fd, buf, 20)
    finally:
        os.close(fd)
    if n < 0:
        raise OSError(ctypes.get_errno(), "read %s" % NODE)
    return n, buf.value.decode()


def fresh():
    """Start each case from "0" (off, no timer), so the order of cases does not matter."""
    write(b"0")
    time.sleep(0.05)


def levels_str(lv):
    return " ".join("%d=%s" % (n, lv[n]) for n in LINES)


def dmesg_lines():
    out = subprocess.run(["dmesg"], stdout=subprocess.PIPE, universal_newlines=True, check=True).stdout
    return out.splitlines()


def module_loaded():
    with open("/proc/modules") as f:
        return any(line.split(" ", 1)[0] == MODULE for line in f)


def wait_node(secs=2.0):
    t0 = time.time()
    while time.time() - t0 < secs:
        if os.path.exists(NODE):
            return True
        time.sleep(0.1)
    return os.path.exists(NODE)


@case("write_valid_returns_len")
def write_valid_returns_len():
    fresh()
    n = write(b"7")
    check(n == 1, "write '7' returned %r, want 1" % n)


@case("write_newline_efault")
def write_newline_efault():
    fresh()
    e = write_errno(b"1\n")
    check(e == errno.EFAULT, "write '1\\n' gave errno %r, want EFAULT" % e)


@case("write_13_efault")
def write_13_efault():
    fresh()
    e = write_errno(b"13")
    check(e == errno.EFAULT, "write '13' gave errno %r, want EFAULT" % e)


@case("write_21_bytes_efault")
def write_21_bytes_efault():
    fresh()
    e = write_errno(b"1" * 21)
    check(e == errno.EFAULT, "write of 21 bytes gave errno %r, want EFAULT" % e)


@case("read_reports_last_cmd")
def read_reports_last_cmd():
    fresh()
    write(b"5")
    n, text = read_cmd()
    check(text == "5", "buffer after '5' holds %r, want '5'" % text)
    # The spec: stock returns 0; an open driver should return the text length.
    want = 0 if ARGS.which == "stock" else len(text)
    check(n == want, "read() returned %d, want %d for %s" % (n, want, ARGS.which))


@case("steady_levels")
def steady_levels():
    fresh()
    bad = []
    for cmd, on in sorted(STEADY.items(), key=lambda kv: int(kv[0])):
        write(cmd.encode())
        time.sleep(0.1)
        lv = read_gpio_levels(LINES)
        want = {n: ("hi" if n in on else "lo") for n in LINES}
        if lv != want:
            bad.append("cmd %s: %s, want %s" % (cmd, levels_str(lv), levels_str(want)))
    check(not bad, "; ".join(bad))


@case("invalid_keeps_lines")
def invalid_keeps_lines():
    fresh()
    write(b"2")
    time.sleep(0.1)
    e = write_errno(b"x")
    check(e == errno.EFAULT, "write 'x' gave errno %r, want EFAULT" % e)
    time.sleep(0.1)
    lv = read_gpio_levels(LINES)
    check(lv[86] == "hi", "after '2' then 'x': %s, want 86=hi" % levels_str(lv))


@case("previous_group_off")
def previous_group_off():
    """Write 2, an invalid command, then 1, and record which lines are high.
    The spec: a valid write switches "the previous group's lines" off, and an
    invalid one leaves the lines as they were but makes read report 0. Does
    "previous" mean only the last group (86 stays high) or every line (ours)?
    Stock settles it: PASS prints the states; ours is compared with
    --stock-ref."""
    fresh()
    write(b"2")
    time.sleep(0.1)
    e = write_errno(b"x")
    time.sleep(0.1)
    write(b"1")
    time.sleep(0.1)
    lv = read_gpio_levels(LINES)
    check(e == errno.EFAULT, "write 'x' gave errno %r, want EFAULT" % e)
    return stock_ref(ARGS.which, ARGS.stock_ref, ",".join("%d=%s" % (n, lv[n]) for n in LINES))


@case("rmmod_during_breathe")
def rmmod_during_breathe():
    if ARGS.which != "ours":
        raise Skip("ours only (stock removal with a running timer is unresolved)")
    check(os.path.isfile(ARGS.ko), "missing %s; refusing to rmmod without a module to reload" % ARGS.ko)
    fresh()
    before = dmesg_mark(dmesg_lines())
    write(b"9")
    time.sleep(0.5)  # let the breathe timer run
    problems = []
    try:
        r = subprocess.run(["rmmod", MODULE], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           universal_newlines=True)
        if r.returncode:
            problems.append("rmmod failed: %s" % r.stdout.strip())
        else:
            time.sleep(0.5)  # a late timer callback would fire by now
            new = dmesg_since(dmesg_lines(), before)
            bad = kernel_problems(new)
            if bad:
                problems.append("dmesg after rmmod: %s" % " | ".join(bad[:5]))
    finally:
        if not module_loaded():
            r = subprocess.run(["insmod", ARGS.ko], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               universal_newlines=True)
            if r.returncode:
                problems.append("insmod %s failed: %s" % (ARGS.ko, r.stdout.strip()))
    if not wait_node():
        problems.append("%s missing after insmod" % NODE)
    check(not problems, "; ".join(problems))


def preconditions():
    if os.geteuid() != 0:
        return "run as root (debugfs, rmmod)"
    if not os.path.exists(NODE):
        return "%s missing; is %s loaded?" % (NODE, MODULE)
    if process_running("zwoair_imager"):
        return "zwoair_imager is running; run imager.sh stop first"
    return None


def restore(style):
    ignore_signals()  # the teardown: a signal now must not cut it short
    if not style:
        print("# no saved style; not restoring", flush=True)
        return
    try:
        write(style.encode())
        print("# restored style %r" % read_cmd()[1], flush=True)
    except OSError as e:
        print("# could not restore style %r: %s" % (style, e), flush=True)


def parse_args(argv=None):
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--which", choices=("stock", "ours"), required=True)
    p.add_argument("--case", dest="only", metavar="NAME")
    p.add_argument("--ko", default="/tmp/ours/pwrled_gpio.ko",
                   help="our module, re-inserted by rmmod_during_breathe")
    p.add_argument("--stock-ref", metavar="VALUE",
                   help="ours: the ref= value previous_group_off printed on stock (it SKIPs without it)")
    return p.parse_args(argv)


def main():
    global ARGS
    ARGS = parse_args()
    exit_on_signals()  # SIGTERM/SIGHUP: the same teardown as finally
    why = preconditions()
    if why:
        print("ABORT: " + why, flush=True)
        sys.exit(64)
    style = read_cmd()[1]
    print("# pwrled_gpio conformance, which=%s, imager style before: %r" % (ARGS.which, style), flush=True)
    try:
        run(CASES, ARGS.only)
    finally:
        restore(style)


if __name__ == "__main__":
    main()
