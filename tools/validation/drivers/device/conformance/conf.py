#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0
# Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 460123a.
"""Tiny runner for the on-scope driver conformance tests (Python 3.7, stdlib).

A *_conf.py script registers cases with @case(name) and calls run(CASES, only).
Each case passes by returning, fails with Fail (or any other exception) and is
skipped with Skip. run() prints one line per case

    PASS name | FAIL name: why | SKIP name: why

and exits with the number of failures. Copy this file next to the *_conf.py
scripts on the scope.
"""
import re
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
            fn()
        except Skip as e:
            print("SKIP %s: %s" % (name, e), flush=True)
        except Fail as e:
            failures += 1
            print("FAIL %s: %s" % (name, e), flush=True)
        except Exception as e:  # any other error is a failure of that case
            failures += 1
            print("FAIL %s: %r" % (name, e), flush=True)
        else:
            print("PASS %s" % name, flush=True)
    sys.exit(failures)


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
