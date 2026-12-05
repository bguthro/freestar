#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwrled_gpio.md, freestar commit 460123a.
"""Tiny runner for the on-scope driver conformance tests (Python 3.7, stdlib).

A *_conf.py script registers cases with @case(name) and calls run(CASES, only).
Each case passes by returning, fails with Fail (or any other exception) and is
skipped with Skip. A case may return a string, printed after its PASS (e.g.
measured values). run() prints one line per case

    PASS name | PASS name: detail | FAIL name: why | SKIP name: why

and exits with the number of failures. Copy this file next to the *_conf.py
scripts on the scope.
"""
import os
import re
import signal
import sys

CASES = []


class Fail(Exception):
    pass


class Skip(Exception):
    pass


def case(name):
    """Register the decorated function as conformance case NAME (in order)."""
    def deco(fn):
        CASES.append((name, fn))
        return fn
    return deco


def _exit_on_signal(signum, frame):
    """Ignore further SIGTERM/SIGHUP (so they cannot cut the teardown short),
    then leave through SystemExit: every try/finally runs, as on Ctrl-C."""
    for s in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, signal.SIG_IGN)
    if signum == signal.SIGHUP:
        # The ssh session is gone: a print to its tty would raise EIO and
        # could cut the teardown short.
        sys.stdout = open(os.devnull, "w")
        sys.stderr = open(os.devnull, "w")
    raise SystemExit(128 + signum)


class _SafeStream:
    """A stdout/stderr whose writes never raise (an ssh drop leaves a dead
    tty, and a print would then raise EIO in the middle of a teardown)."""

    def __init__(self, stream):
        self._stream = stream

    def write(self, text):
        try:
            return self._stream.write(text)
        except Exception:
            return len(text)

    def flush(self):
        try:
            self._stream.flush()
        except Exception:
            pass

    def __getattr__(self, name):
        return getattr(self._stream, name)


def ignore_signals():
    """Call first in every teardown: SIGTERM and SIGHUP are ignored from now
    on, so a late timeout or an ssh drop cannot cut the teardown short, and
    stdout/stderr can no longer raise. The teardown then runs to the end,
    once."""
    for s in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, signal.SIG_IGN)
    if not isinstance(sys.stdout, _SafeStream):
        sys.stdout = _SafeStream(sys.stdout)
    if not isinstance(sys.stderr, _SafeStream):
        sys.stderr = _SafeStream(sys.stderr)


def exit_on_signals():
    """SIGTERM (kill, timeout) and SIGHUP (the ssh session dropped) raise
    SystemExit(128 + signal), so a *_conf.py script's finally teardown runs
    for them too. Call at the start of main()."""
    for s in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, _exit_on_signal)


def check(cond, why):
    if not cond:
        raise Fail(why)


def run(cases, only=None):
    """Run CASES (a list of (name, fn)), or only the one named ONLY; exit with the failure count."""
    names = [n for n, _ in cases]
    if only is not None and only not in names:
        print("FAIL %s: no such case (have: %s)" % (only, ", ".join(names)), flush=True)
        sys.exit(1)
    failures = 0
    for name, fn in cases:
        if only is not None and name != only:
            continue
        try:
            detail = fn()
        except Skip as e:
            print("SKIP %s: %s" % (name, e), flush=True)
        except Fail as e:
            failures += 1
            print("FAIL %s: %s" % (name, e), flush=True)
        except Exception as e:  # any other error is a failure of that case
            failures += 1
            print("FAIL %s: %r" % (name, e), flush=True)
        else:
            if detail is None:
                print("PASS %s" % name, flush=True)
            else:
                print("PASS %s: %s" % (name, detail), flush=True)
    sys.exit(failures)


def stock_ref(which, ref, got):
    """A case whose expected value the stock module settles. On stock it
    always passes and returns "ref=GOT", to be passed to the ours run as
    --stock-ref GOT (keep GOT free of spaces). On ours it compares GOT with
    REF: Fail if they differ, Skip if no --stock-ref was given."""
    if which == "stock":
        return "ref=%s" % got
    if ref is None:
        raise Skip("needs --stock-ref (the ref= value printed by the stock run)")
    check(got == ref, "ours %s, stock %s" % (got, ref))
    return "ref=%s (matches --stock-ref)" % got


# dmesg lines that report a kernel problem: an Oops, BUG:/WARNING: splats and
# hrtimer overruns. \b keeps "DEBUG:" from matching "BUG:".
KERNEL_PROBLEM = re.compile(r"Oops|\bBUG:|\bWARNING:|hrtimer: interrupt took")


def kernel_problems(lines):
    """The dmesg LINES that report a kernel problem (KERNEL_PROBLEM)."""
    return [l for l in lines if KERNEL_PROBLEM.search(l)]


_STAMP = re.compile(r"^\[\s*(\d+\.\d+)\]")


def _stamps(lines):
    """Each line's kernel timestamp (seconds); a line without one (a
    continuation) inherits the stamp before it, None before the first."""
    out, cur = [], None
    for l in lines:
        m = _STAMP.match(l)
        if m:
            cur = float(m.group(1))
        out.append(cur)
    return out


def dmesg_mark(lines):
    """A mark for dmesg_since(): (last stamp, lines at that stamp, line
    count) of the dmesg LINES read now."""
    st = _stamps(lines)
    last = st[-1] if st else None
    return (last, sum(1 for s in st if s == last) if last is not None else 0, len(lines))


def dmesg_since(lines, mark):
    """The dmesg LINES logged after MARK (from dmesg_mark). Compared by kernel
    timestamp, not by line count: when the ring buffer wraps, the oldest lines
    drop out and a count would skip new ones (an Oops could hide). Lines at
    the mark's own stamp count as new beyond the number seen then. Without
    any stamp at the mark (printk time off, or an empty buffer then), it falls
    back to the line count."""
    last, at_last, count = mark
    if last is None:
        return list(lines[count:])
    out, seen = [], 0
    for l, s in zip(lines, _stamps(lines)):
        if s is None:
            continue
        if s == last:
            seen += 1
            if seen <= at_last:
                continue
        elif s < last:
            continue
        out.append(l)
    return out


_GPIO_LINE = re.compile(r"^\s*gpio-(\d+)\s+\([^)]*\)\s+(in|out)\s+(hi|lo)\b", re.M)


def gpio_states(text):
    """Parse /sys/kernel/debug/gpio text into {linux_gpio: (direction, level)},
    e.g. {85: ("out", "lo")}. Only requested lines appear in that file."""
    return {int(n): (d, lvl) for n, d, lvl in _GPIO_LINE.findall(text)}


def gpio_levels(text, lines):
    """{line: "hi"|"lo"} for each of LINES; raises Fail if one is not listed."""
    states = gpio_states(text)
    missing = [n for n in lines if n not in states]
    if missing:
        raise Fail("gpio %s not in /sys/kernel/debug/gpio" % ",".join(map(str, missing)))
    return {n: states[n][1] for n in lines}


def read_gpio_levels(lines):
    with open("/sys/kernel/debug/gpio") as f:
        return gpio_levels(f.read(), lines)


def proc_state(stat_text):
    """The state letter of a /proc/PID/stat text (the field after the last ')',
    so a comm with spaces or parens is safe), e.g. "Z" for a zombie."""
    return stat_text.rsplit(")", 1)[1].split()[0]


def process_running(comm):
    """True if a live (non-zombie) process named COMM exists. OBSERVED 2026-12-02:
    with zwoair_daemon.sh SIGSTOPped, the stopped imager stays a zombie."""
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open("/proc/%s/stat" % pid) as f:
                stat = f.read()
        except OSError:
            continue
        name = stat[stat.find("(") + 1:stat.rfind(")")]
        if name == comm and proc_state(stat) != "Z":
            return True
    return False
