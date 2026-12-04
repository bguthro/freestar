# SPDX-License-Identifier: GPL-2.0
# Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 460123a.
"""Pure helpers of the on-scope conformance runner (tools/validation/drivers/device/conformance)."""
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device" / "conformance"))
import conf  # noqa: E402

SAMPLE = "\n".join([
    "gpiochip2: GPIOs 64-95, parent: platform/ff630000.gpio, gpio2:",
    " gpio-82  (                    |pwm-gpio            ) in  lo    ",
    " gpio-85  (                    |pwrkeyled           ) out lo    ",
    " gpio-86  (                    |pwrkeyled           ) out hi    ",
    " gpio-87  (                    |pwrkeyled           ) out lo ACTIVE LOW",
])


def test_gpio_states_parses_direction_and_level():
    s = conf.gpio_states(SAMPLE)
    assert s == {82: ("in", "lo"), 85: ("out", "lo"), 86: ("out", "hi"), 87: ("out", "lo")}


def test_gpio_levels_selects_lines():
    assert conf.gpio_levels(SAMPLE, (85, 86, 87)) == {85: "lo", 86: "hi", 87: "lo"}


def test_gpio_levels_missing_line_is_a_failure():
    with pytest.raises(conf.Fail, match="88"):
        conf.gpio_levels(SAMPLE, (85, 88))


def test_run_prints_results_and_exits_with_failure_count(capsys):
    def ok():
        pass

    def bad():
        conf.check(False, "nope")

    def skipped():
        raise conf.Skip("ours only")

    def boom():
        raise ValueError("x")

    cases = [("ok", ok), ("bad", bad), ("skipped", skipped), ("boom", boom)]
    with pytest.raises(SystemExit) as e:
        conf.run(cases)
    assert e.value.code == 2
    assert capsys.readouterr().out.splitlines() == [
        "PASS ok", "FAIL bad: nope", "SKIP skipped: ours only", "FAIL boom: ValueError('x')"]


def test_run_only_one_case_and_unknown_case(capsys):
    with pytest.raises(SystemExit) as e:
        conf.run([("a", lambda: None), ("b", lambda: conf.check(False, "no"))], only="a")
    assert e.value.code == 0 and capsys.readouterr().out == "PASS a\n"
    with pytest.raises(SystemExit) as e:
        conf.run([("a", lambda: None)], only="typo")
    assert e.value.code == 1 and capsys.readouterr().out.startswith("FAIL typo: no such case")


def test_case_decorator_registers_in_order():
    before = len(conf.CASES)

    @conf.case("first")
    def f1():
        pass

    @conf.case("second")
    def f2():
        pass

    assert [n for n, _ in conf.CASES[before:]] == ["first", "second"]
    del conf.CASES[before:]


def test_proc_state_zombie_and_live():
    assert conf.proc_state("2866 (zwoair_imager) Z 962 2866 962 0 -1 4227084 0 0") == "Z"
    assert conf.proc_state("1234 (zwoair_imager) S 962 1234 962 0 -1") == "S"


def test_proc_state_comm_with_parens_and_spaces():
    assert conf.proc_state("77 (odd) name)) R 1 77 77") == "R"


def test_run_prints_returned_detail_after_pass(capsys):
    with pytest.raises(SystemExit) as e:
        conf.run([("plain", lambda: None), ("measured", lambda: "241.3 ms / 240.9 ms")])
    assert e.value.code == 0
    assert capsys.readouterr().out.splitlines() == [
        "PASS plain", "PASS measured: 241.3 ms / 240.9 ms"]


def test_kernel_problem_pattern():
    hits = ["[1] Unable to handle kernel NULL pointer ... Internal error: Oops: 17 [#1]",
            "[2] BUG: scheduling while atomic", "[3] WARNING: CPU: 0 PID: 1 at kernel/x.c:1",
            "[4] hrtimer: interrupt took 123456 ns"]
    misses = ["[5] DEBUG: pwm_gpio ready", "[6] usb 1-1: DEBUG: x", "[7] pwm_gpio: ok",
              "[8] BUGFIX applied", "[9] a WARNINGS list"]
    assert conf.kernel_problems(hits + misses) == hits
    assert all(conf.KERNEL_PROBLEM.search(l) for l in hits)
    assert not any(conf.KERNEL_PROBLEM.search(l) for l in misses)
