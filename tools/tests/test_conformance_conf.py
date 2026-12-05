# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwrled_gpio.md, freestar commit 460123a.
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


# --- dmesg by kernel timestamp -------------------------------------------------

OLD = ["[    1.000000] boot", "[    2.500000] eaf: 13 channels", "[    2.500000] second at the same stamp"]


def test_dmesg_since_takes_lines_after_the_mark():
    mark = conf.dmesg_mark(OLD)
    new = ["[    3.000000] Oops: 17 [#1]", "[    3.100000] x"]
    assert conf.dmesg_since(OLD + new, mark) == new
    assert conf.dmesg_since(OLD, mark) == []


def test_dmesg_since_survives_a_wrapped_buffer():
    # The ring buffer dropped the oldest lines: the new text is SHORTER than
    # before, so slicing by the saved line count would hide the Oops.
    mark = conf.dmesg_mark(OLD)
    wrapped = ["[    2.500000] second at the same stamp", "[    4.000000] Internal error: Oops: 5"]
    assert len(wrapped) <= len(OLD)
    assert conf.dmesg_since(wrapped, mark) == ["[    4.000000] Internal error: Oops: 5"]
    gone = ["[    5.000000] BUG: scheduling while atomic"]  # every old line dropped
    assert conf.dmesg_since(gone, mark) == gone


def test_dmesg_since_same_stamp_tie_and_continuation_lines():
    mark = conf.dmesg_mark(OLD)
    new = ["[    2.500000] third at the same stamp", "[    6.000000] WARNING: CPU: 0", "  continuation of it"]
    assert conf.dmesg_since(OLD + new, mark) == new
    # A continuation line inherits the stamp before it: one present at the
    # mark is old, one added later is new.
    with_cont = OLD + ["  continuation"]
    assert conf.dmesg_since(with_cont, conf.dmesg_mark(with_cont)) == []
    assert conf.dmesg_since(with_cont, conf.dmesg_mark(OLD)) == ["  continuation"]


def test_dmesg_since_empty_or_unstamped_buffer():
    assert conf.dmesg_since(["[ 1.0] a"], conf.dmesg_mark([])) == ["[ 1.0] a"]
    plain = ["no stamps", "at all"]  # printk time off: fall back to the count
    assert conf.dmesg_since(plain + ["new"], conf.dmesg_mark(plain)) == ["new"]


# --- SIGTERM / SIGHUP run the same teardown as finally ------------------------

import os  # noqa: E402
import signal  # noqa: E402


@pytest.fixture
def restore_signals():
    saved = {s: signal.getsignal(s) for s in (signal.SIGTERM, signal.SIGHUP)}
    yield
    for s, h in saved.items():
        signal.signal(s, h)


@pytest.mark.parametrize("sig", [signal.SIGTERM, signal.SIGHUP])
def test_exit_on_signals_runs_finally_and_ignores_a_second_signal(restore_signals, sig):
    conf.exit_on_signals()
    ran = []
    with pytest.raises(SystemExit) as e:
        try:
            os.kill(os.getpid(), sig)
            for _ in range(1000):  # the handler runs between bytecodes
                pass
        finally:
            os.kill(os.getpid(), signal.SIGTERM)  # a second signal during teardown
            ran.append("teardown")
    assert ran == ["teardown"] and e.value.code == 128 + sig
    assert signal.getsignal(signal.SIGTERM) == signal.SIG_IGN


# --- --stock-ref: stock is the reference, ours is compared with it -----------------

def test_stock_ref_stock_always_passes_and_prints_the_value():
    assert conf.stock_ref("stock", None, "85=hi,86=hi,87=lo") == "ref=85=hi,86=hi,87=lo"
    assert conf.stock_ref("stock", "85=lo,86=lo,87=lo", "85=hi,86=hi,87=lo") == "ref=85=hi,86=hi,87=lo"


def test_stock_ref_ours_compares_or_skips():
    assert conf.stock_ref("ours", "a=1", "a=1") == "ref=a=1 (matches --stock-ref)"
    with pytest.raises(conf.Fail, match="ours a=0, stock a=1"):
        conf.stock_ref("ours", "a=1", "a=0")
    with pytest.raises(conf.Skip, match="needs --stock-ref"):
        conf.stock_ref("ours", None, "a=0")


def test_sighup_points_stdout_at_devnull(restore_signals, monkeypatch):
    monkeypatch.setattr(sys, "stdout", sys.stdout)
    monkeypatch.setattr(sys, "stderr", sys.stderr)
    with pytest.raises(SystemExit):
        conf._exit_on_signal(signal.SIGHUP, None)
    assert sys.stdout.name == os.devnull and sys.stderr.name == os.devnull
    print("not an error")  # a dropped ssh tty would raise EIO here


def test_ignore_signals_disarms_and_makes_prints_safe(restore_signals, monkeypatch):
    class Dead:
        def write(self, s):
            raise OSError(5, "EIO")

        def flush(self):
            raise OSError(5, "EIO")

    monkeypatch.setattr(sys, "stdout", Dead())
    monkeypatch.setattr(sys, "stderr", Dead())
    conf.exit_on_signals()
    conf.ignore_signals()
    os.kill(os.getpid(), signal.SIGTERM)  # ignored: no SystemExit
    print("after an ssh drop", flush=True)  # no EIO
    assert signal.getsignal(signal.SIGTERM) == signal.SIG_IGN
    assert signal.getsignal(signal.SIGHUP) == signal.SIG_IGN
