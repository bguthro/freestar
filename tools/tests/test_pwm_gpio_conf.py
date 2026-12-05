# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwm_gpio.md, freestar commit 169f579.
"""Pure helpers and the channel guard of pwm_gpio_conf.py, and its cases run
against a fake driver that follows docs/specs/drivers/pwm_gpio.md (factory
build, commands 1-8), on the host."""
import argparse
import errno
import struct
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device" / "conformance"))
import conf  # noqa: E402
import pwm_gpio_conf as pc  # noqa: E402

# The spec's ioctls table, verbatim.
SPEC_HEX = {"GET_MODE": 0x80084301, "SET_MODE": 0x40084302, "GET_PWM": 0x800C4303, "SET_PWM": 0x400C4304,
            "START": 0x40044305, "STOP": 0x40044306, "GET_LEVEL": 0x40084307, "SET_LEVEL": 0x40084308}


def test_ioctl_numbers_match_spec_table():
    assert pc.IOCTLS == SPEC_HEX
    assert pc.NUMBER_9 == 0x40084309  # the package build's GLOBAL_SET


def test_struct_packing_sizes_and_order():
    assert pc.pack_index(5) == bytearray(b"\x05\0\0\0")
    assert len(pc.pack_work_mode(5)) == 8 and len(pc.pack_gpio_level(5)) == 8 and len(pc.pack_pwm(5)) == 12
    assert pc.unpack_work_mode(struct.pack("<2I", 5, 2)) == (5, 2)
    assert pc.unpack_pwm(pc.pack_pwm(5, 100000, 10000)) == (5, 100000, 10000)
    assert pc.unpack_gpio_level(pc.pack_gpio_level(5, 1)) == (5, 1)


# --- the channel guard ---------------------------------------------------------

PER_CHANNEL = [pc.GET_MODE, pc.SET_MODE, pc.GET_PWM, pc.SET_PWM, pc.START, pc.STOP, pc.GET_LEVEL, pc.SET_LEVEL]


def buf_for(req, index):
    size = (req >> 16) & 0x3FFF
    b = bytearray(size)
    struct.pack_into("<I", b, 0, index)
    return b


@pytest.mark.parametrize("req", PER_CHANNEL)
def test_guard_allows_channel_5(req):
    pc.guard(req, buf_for(req, 5))


@pytest.mark.parametrize("req", PER_CHANNEL)
@pytest.mark.parametrize("index", [1, 2, 3, 4])
@pytest.mark.parametrize("probe", [None, "index", "cmd"])
def test_guard_refuses_power_channels_always(req, index, probe):
    with pytest.raises(pc.ChannelGuard, match="power channel"):
        pc.guard(req, buf_for(req, index), probe)


@pytest.mark.parametrize("index", [0, 6, 7, 10, 13, 14, 15])
def test_guard_refuses_other_channels_without_probe(index):
    with pytest.raises(pc.ChannelGuard):
        pc.guard(pc.START, buf_for(pc.START, index))


def test_guard_index_probe_allows_only_14():
    pc.guard(pc.GET_MODE, pc.pack_work_mode(14), probe="index")
    for index in (0, 6, 13, 15):
        with pytest.raises(pc.ChannelGuard):
            pc.guard(pc.GET_MODE, pc.pack_work_mode(index), probe="index")


def test_guard_command_probes_need_probe_and_zero_payload():
    for req in (pc.BAD_MAGIC, pc.NUMBER_0, pc.NUMBER_9):
        pc.guard(req, pc.zero_payload(), probe="cmd")
        with pytest.raises(pc.ChannelGuard):
            pc.guard(req, pc.zero_payload())          # not marked as a probe
        with pytest.raises(pc.ChannelGuard):
            pc.guard(req, pc.pack_work_mode(5, 0), probe="cmd")  # non-zero payload
    # Number 9 with (5, 0) would be GLOBAL_SET period 5, duty 0 on a package build.
    with pytest.raises(pc.ChannelGuard):
        pc.guard(pc.NUMBER_9, bytearray(struct.pack("<2I", 5, 0)), probe="cmd")


def test_guard_runs_before_the_driver():
    calls = []

    class Spy(pc.PwmGpio):
        def _sys_ioctl(self, req, buf):
            calls.append(req)
            return 0

    s = Spy()
    with pytest.raises(pc.ChannelGuard):
        s.ioctl(pc.START, pc.pack_index(3))
    assert calls == []
    s.ioctl(pc.START, pc.pack_index(5))
    assert calls == [pc.START]


# --- pure helpers ----------------------------------------------------------------

GPIO_TEXT = "\n".join([
    "gpiochip2: GPIOs 64-95, parent: platform/ff630000.gpio, gpio2:",
    " gpio-82  (                    |pwm-gpio            ) out hi ACTIVE LOW",
    " gpio-85  (                    |pwrkeyled           ) out lo    ",
])


def test_line_state():
    assert pc.line_state(GPIO_TEXT) == ("out", "hi")
    assert pc.line_state(GPIO_TEXT, 83) is None


def test_high_fraction():
    assert pc.high_fraction(["hi", "lo", "lo", "lo"]) == 0.25
    assert pc.high_fraction([]) is None


def test_pwm_valid():
    assert pc.pwm_valid(100000, 10000) and pc.pwm_valid(100000, 100000) and pc.pwm_valid(1, 0)
    assert not pc.pwm_valid(0, 0) and not pc.pwm_valid(100000, 100001)


def test_restore_plan_static_output():
    assert pc.restore_plan({"mode": 1, "pwm": (100000, 90000), "level": 0}) == [
        ("STOP",), ("SET_PWM", 100000, 90000), ("SET_MODE", 1), ("SET_LEVEL", 0)]


def test_restore_plan_running_is_left_stopped():
    plan = pc.restore_plan({"mode": 2, "pwm": (100000, 90000), "level": None})
    assert plan == [("STOP",), ("SET_PWM", 100000, 90000)]
    assert not any(op[0] in ("START", "SET_MODE") for op in plan)


def test_restore_plan_input_with_unset_pwm():
    assert pc.restore_plan({"mode": 0, "pwm": (0, 0), "level": None}) == [("STOP",)]


def test_kernel_problems_and_not_pwm_logs():
    lines = ["[1] pwm_gpio: ok", "[2] Oops: 17", "[3] WARNING: CPU: 0", "[4] BUG: x",
             "[4.5] hrtimer: interrupt took 81250 ns",
             "[5] NOT in PWM mode, stop timer now.", "[6] GPIO 5 is not in PWM mode, stop timer",
             "[7] DEBUG: pwm_gpio"]
    assert pc.kernel_problems(lines) == lines[1:5]
    assert pc.not_pwm_logs(lines) == lines[5:7]


# --- fake driver -----------------------------------------------------------------

class FakePwm(pc.PwmGpio):
    """The factory build's ioctl semantics on 14 channels (pwm_gpio.md, ioctls).
    Only _sys_ioctl is replaced, so the guard stays in the path. Records every
    channel index that reaches the driver. In mode 2 the line reads high on
    every 10th debugfs read (10 % duty)."""

    def __init__(self, n=14):
        super().__init__()
        self.mode = [0] * n
        self.level = [0] * n
        self.out = [False] * n
        self.pwm = [[0, 0] for _ in range(n)]
        self.indices = []
        self.reads = 0

    def open(self):
        pass

    def close(self):
        pass

    def _sys_ioctl(self, req, buf):
        if (req >> 8) & 0xFF != ord("C") or not 1 <= req & 0xFF <= 8:
            raise OSError(errno.EINVAL, "magic/number failed")
        nr = req & 0xFF
        ch = struct.unpack_from("<I", buf)[0]
        self.indices.append(ch)
        if ch >= len(self.mode):
            raise OSError(errno.EINVAL, "index")
        if nr == 1:
            struct.pack_into("<2I", buf, 0, ch, self.mode[ch])
        elif nr == 2:
            mode = struct.unpack_from("<2I", buf)[1]
            if mode in (0, 1) and mode != self.mode[ch]:
                self.mode[ch] = mode
                self.out[ch] = mode == 1
                self.level[ch] = 0
        elif nr == 3:
            struct.pack_into("<3I", buf, 0, ch, *self.pwm[ch])
        elif nr == 4:
            _, period, duty = struct.unpack_from("<3I", buf)
            if self.mode[ch] == 2:
                self.mode[ch] = 0
            self.out[ch] = False
            if period == 0 or duty > period:
                raise OSError(errno.EINVAL, "period/duty")
            self.pwm[ch] = [period, duty]
        elif nr == 5:
            period, duty = self.pwm[ch]
            if self.mode[ch] == 2 or period == 0 or duty > period:
                raise OSError(errno.EINVAL, "start")
            self.mode[ch], self.out[ch] = 2, True
        elif nr == 6:
            self.mode[ch], self.out[ch] = 0, False
        elif nr == 7:
            if self.mode[ch] == 2:
                raise OSError(errno.EINVAL, "pwm mode")
            struct.pack_into("<I", buf, 4, self.level[ch])
        elif nr == 8:
            if self.mode[ch] != 1:
                raise OSError(errno.EINVAL, "not output")
            self.level[ch] = 1 if struct.unpack_from("<2I", buf)[1] else 0
        return 0

    def gpio_text(self):
        ch = pc.HEATER
        if self.mode[ch] == 2:
            self.reads += 1
            lvl = "hi" if self.reads % 10 == 0 else "lo"
        else:
            lvl = "hi" if self.out[ch] and self.level[ch] else "lo"
        d = "out" if self.out[ch] else "in"
        return " gpio-82  (                    |pwm-gpio            ) %s %s ACTIVE LOW\n" % (d, lvl)


@pytest.fixture
def fake(monkeypatch, tmp_path):
    f = FakePwm()
    # The idle state seen after the app's heater "off": a low output.
    f.mode[5], f.out[5], f.pwm[5] = 1, True, [100000, 90000]
    monkeypatch.setattr(pc, "P", f)
    monkeypatch.setattr(pc, "read_gpio_text", f.gpio_text)
    monkeypatch.setattr(pc, "dmesg_lines", lambda: [])
    monkeypatch.setattr(pc, "HEATER_SECONDS", 0.05)
    monkeypatch.setattr(pc, "SNAP", str(tmp_path / "pwm_gpio_lines.json"))
    monkeypatch.setattr(pc, "SNAP_LINES", None, raising=False)  # one snapshot per run
    monkeypatch.setattr(pc.time, "sleep", lambda s: None)
    return f


def own_cases():
    """conf.CASES is shared by every *_conf.py imported in this session (eaf_conf
    has cases with the same names): keep pwm_gpio_conf's only."""
    return [c for c in conf.CASES if c[1].__module__ == pc.__name__]


def run_cases(monkeypatch, capsys, names=None, **args):
    a = dict(which="stock", only=None, ko="/nonexistent", holders_stopped=False, stock_ref=None)
    a.update(args)
    monkeypatch.setattr(pc, "ARGS", argparse.Namespace(**a))
    pc.SAVED = pc.save_state()
    cases = [c for c in own_cases() if names is None or c[0] in names]
    with pytest.raises(SystemExit) as e:
        conf.run(cases)
    pc.teardown()
    return e.value.code, capsys.readouterr().out


PWM_CASES = ["errno_bad_magic", "errno_number_0", "errno_number_9", "errno_index_14",
             "errno_set_pwm_duty_gt_period", "set_mode_2_is_noop", "set_level_needs_mode_1",
             "heater_10pct_duty", "start_stop_storm", "set_mode_same_mode",
             "rmmod_during_pwm", "rmmod_during_pwm_running"]


def test_cases_registered_in_order():
    assert [n for n, _ in own_cases()] == PWM_CASES


def test_all_cases_pass_on_spec_fake_and_touch_only_channel_5(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, PWM_CASES)
    assert code == 0, out
    assert "PASS heater_10pct_duty: high in 10.0 % of" in out
    assert "PASS start_stop_storm: 1000 cycles" in out
    assert "SKIP rmmod_during_pwm: ours only" in out
    assert "SKIP rmmod_during_pwm_running: ours only" in out
    assert not set(fake.indices) & set(pc.POWER_CHANNELS)
    assert set(fake.indices) == {5, 14}
    assert fake.indices.count(14) == 1
    # end state: restored to a low static output with its PWM settings; not running
    assert (fake.mode[5], fake.out[5], fake.level[5], fake.pwm[5]) == (1, True, 0, [100000, 90000])
    assert "# end: channel 5 mode 1" in out


def test_rmmod_skips_without_holders_stopped(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["rmmod_during_pwm", "rmmod_during_pwm_running"], which="ours")
    assert code == 0
    assert "SKIP rmmod_during_pwm: needs --holders-stopped" in out
    assert "SKIP rmmod_during_pwm_running: needs --holders-stopped" in out


def test_after_rmmod_problem():
    assert pc.after_rmmod_problem(None) is None
    assert pc.after_rmmod_problem(("in", "hi")) is None
    assert pc.after_rmmod_problem(("out", "lo")) is None
    assert "driven" in pc.after_rmmod_problem(("out", "hi"))


class Proc:
    def __init__(self, rc=0, out=""):
        self.returncode, self.stdout = rc, out


@pytest.fixture
def loadable(fake, monkeypatch):
    """rmmod/insmod against the fake. REMOVE_STOPS: whether the fake's remove
    stops a running channel (ours must). After rmmod, line 82 is unlisted if
    released, or still listed as driven when remove left it running."""
    state = {"loaded": True, "remove_stops": True, "cmds": []}
    real_text = fake.gpio_text

    def text():
        if state["loaded"]:
            return real_text()
        if fake.mode[5] == 2:  # left running across rmmod: still driven
            return " gpio-82  ( |pwm-gpio ) out hi\n"
        return "gpiochip2: GPIOs 64-95\n"

    def run(cmd, **kw):
        state["cmds"].append(cmd[0])
        if cmd[0] == "rmmod":
            if state["remove_stops"] and fake.mode[5] == 2:
                fake.mode[5], fake.out[5] = 0, False
            state["loaded"] = False
        elif cmd[0] == "insmod":
            fake.mode[5], fake.out[5], fake.pwm[5] = 0, False, [1000000000, 0]
            state["loaded"] = True
        return Proc()

    monkeypatch.setattr(pc, "read_gpio_text", text)
    monkeypatch.setattr(pc.subprocess, "run", run)
    monkeypatch.setattr(pc, "module_loaded", lambda: state["loaded"])
    monkeypatch.setattr(pc, "wait_node", lambda secs=2.0: state["loaded"])
    monkeypatch.setattr(pc, "other_holders", lambda: [])
    monkeypatch.setattr(pc.os.path, "isfile", lambda path: True)
    return state


@pytest.mark.parametrize("name", ["rmmod_during_pwm", "rmmod_during_pwm_running"])
def test_rmmod_cases_pass_when_remove_stops(fake, loadable, monkeypatch, capsys, name):
    code, out = run_cases(monkeypatch, capsys, [name], which="ours", holders_stopped=True)
    assert code == 0, out
    assert "gpio 82 after rmmod: released (not listed)" in out
    assert pc.PR is not None and Path(pc.SNAP).exists()
    assert loadable["cmds"] == ["rmmod", "insmod"]
    assert not set(fake.indices) & set(pc.POWER_CHANNELS)


def test_rmmod_running_fails_when_remove_leaves_it_driven(fake, loadable, monkeypatch, capsys):
    loadable["remove_stops"] = False
    code, out = run_cases(monkeypatch, capsys, ["rmmod_during_pwm_running"], which="ours", holders_stopped=True)
    assert code == 1 and "after rmmod, gpio 82 is out hi (driven)" in out


def test_rmmod_running_closes_fd_while_running(fake, loadable, monkeypatch, capsys):
    seen = []
    real = pc.subprocess.run

    def spy(cmd, **kw):
        if cmd[0] == "rmmod":
            seen.append(fake.mode[5])
        return real(cmd, **kw)

    monkeypatch.setattr(pc.subprocess, "run", spy)
    run_cases(monkeypatch, capsys, ["rmmod_during_pwm_running"], which="ours", holders_stopped=True)
    assert seen == [2]


def test_rmmod_fails_without_ko(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["rmmod_during_pwm"], which="ours", holders_stopped=True)
    assert code == 1 and "FAIL rmmod_during_pwm: missing /nonexistent" in out


def test_running_channel_is_left_stopped(fake, monkeypatch, capsys):
    fake.mode[5], fake.out[5] = 2, True
    code, out = run_cases(monkeypatch, capsys, ["errno_index_14"])
    assert code == 0, out
    assert fake.mode[5] == 0 and not fake.out[5] and fake.pwm[5] == [100000, 90000]
    assert "left STOPPED" in out


def test_teardown_stops_after_a_failing_case(fake, monkeypatch, capsys):
    monkeypatch.setattr(pc, "line_state", lambda text, gpio=82: (_ for _ in ()).throw(RuntimeError("x")))
    code, out = run_cases(monkeypatch, capsys, ["heater_10pct_duty"])
    assert code == 1 and "FAIL heater_10pct_duty" in out
    assert fake.mode[5] == 1 and fake.level[5] == 0  # stopped, then restored to the low output


def test_heater_duty_out_of_range_fails(fake, monkeypatch, capsys):
    monkeypatch.setattr(fake, "gpio_text", lambda: " gpio-82  ( |pwm-gpio ) out hi\n")
    monkeypatch.setattr(pc, "read_gpio_text", fake.gpio_text)
    code, out = run_cases(monkeypatch, capsys, ["heater_10pct_duty"])
    assert code == 1 and "want 5-15 %" in out
    assert fake.mode[5] != 2


def test_rmmod_reports_changed_lines(fake, loadable, monkeypatch, capsys):
    # Channel 7 ('esp', gpio 84) is out hi until the reprobe makes it an input.
    base = pc.read_gpio_text

    def text():
        ch7 = "in lo" if "insmod" in loadable["cmds"] else "out hi"
        return base() + " gpio-84  ( |pwm-gpio ) %s\n" % ch7

    monkeypatch.setattr(pc, "read_gpio_text", text)
    code, out = run_cases(monkeypatch, capsys, ["rmmod_during_pwm"], which="ours", holders_stopped=True)
    assert code == 0, out
    assert "# WARNING: the reload changed 1 seestar-gpios lines: ch7 gpio-84: out hi -> in lo" in out
    assert "pwm_restore.py restore" in out


def test_storm_sees_an_oops_after_the_ring_buffer_wrapped(fake, monkeypatch, capsys):
    # Before: three lines. After: the buffer wrapped, fewer lines, one an Oops.
    reads = iter([["[1.0] a", "[2.0] b", "[3.0] c"], ["[3.0] c", "[9.0] Internal error: Oops: 17"]])
    monkeypatch.setattr(pc, "dmesg_lines", lambda: next(reads))
    code, out = run_cases(monkeypatch, capsys, ["start_stop_storm"])
    assert code == 1 and "FAIL start_stop_storm: dmesg: [9.0] Internal error: Oops: 17" in out


def test_save_lines_writes_a_boot_stamped_snapshot(fake, monkeypatch):
    monkeypatch.setattr(pc.PR, "boot_id", lambda: "boot-A")
    monkeypatch.setattr(pc.PR, "boot_time", lambda: 1000)
    pc.save_lines()
    assert pc.PR.load(pc.SNAP)[1] is None and 5 in pc.PR.load(pc.SNAP)[0]


def test_failed_snapshot_write_removes_the_stale_file(fake, monkeypatch, capsys):
    Path(pc.SNAP).write_text('{"7": ["out", "hi"]}')  # from an earlier session

    def fail(path, lines):
        raise OSError(28, "No space left on device")

    monkeypatch.setattr(pc.PR, "write_snapshot", fail)
    pc.save_lines()
    assert not Path(pc.SNAP).exists()
    pc.report_lines({7: ("out", "hi")})  # a diff, but no hint pointing at a missing file
    out = capsys.readouterr().out
    assert "could not write" in out and "pwm_restore.py restore" not in out



# --- set_mode_same_mode (item 19) -------------------------------------------------

def test_set_mode_same_mode_stock_prints_the_reference(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["set_mode_same_mode"])
    assert code == 0, out
    # The spec fake treats SET_MODE to the current mode as a no-op: still high.
    assert "PASS set_mode_same_mode: ref=get_level=1,gpio82=out-hi; heater on " in out
    assert set(fake.indices) == {5}


def test_set_mode_same_mode_ours_compares_with_stock_ref(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["set_mode_same_mode"], which="ours",
                          stock_ref="get_level=0,gpio82=out-lo")
    assert code == 1 and "FAIL set_mode_same_mode: ours get_level=1,gpio82=out-hi, stock get_level=0" in out
    code, out = run_cases(monkeypatch, capsys, ["set_mode_same_mode"], which="ours")
    assert code == 0 and "SKIP set_mode_same_mode: needs --stock-ref" in out


def test_set_mode_same_mode_heater_off_after_and_bounded(fake, monkeypatch, capsys):
    ticks = iter([0.0, 0.7])  # the heater was on for 0.7 s
    monkeypatch.setattr(pc.time, "monotonic", lambda: next(ticks))
    code, out = run_cases(monkeypatch, capsys, ["set_mode_same_mode"])
    assert code == 1 and "heater on for 700 ms" in out
    assert fake.mode[5] != 2


def test_set_mode_same_mode_turns_the_heater_off_on_error(fake, monkeypatch, capsys):
    states = []

    def boom():
        states.append((fake.mode[5], fake.out[5], fake.level[5]))
        raise RuntimeError("debugfs")

    monkeypatch.setattr(pc, "heater_line", boom)
    pc.SAVED = None
    monkeypatch.setattr(pc, "ARGS", argparse.Namespace(which="stock", stock_ref=None))
    with pytest.raises(RuntimeError):
        pc.set_mode_same_mode()
    assert states and states[0][2] == 1          # it was on at the error
    assert (fake.mode[5], fake.out[5]) == (0, False)  # STOPped: input, off


def test_sigterm_during_teardown_lets_it_finish(fake, monkeypatch, capsys):
    import os
    import signal
    saved = {s: signal.getsignal(s) for s in (signal.SIGTERM, signal.SIGHUP)}
    conf.exit_on_signals()
    try:
        monkeypatch.setattr(pc, "ARGS", argparse.Namespace(which="stock", stock_ref=None))
        pc.SAVED = pc.save_state()                    # mode 1, low, PWM 100000/90000
        fake.mode[5], fake.out[5] = 2, True           # left running by a failing case
        real_stop = fake._sys_ioctl
        sent = []

        def ioctl(req, buf):
            if req == pc.STOP and not sent:
                sent.append(1)
                os.kill(os.getpid(), signal.SIGTERM)  # an ssh drop / timeout mid-teardown
                for _ in range(1000):
                    pass
            return real_stop(req, buf)

        monkeypatch.setattr(fake, "_sys_ioctl", ioctl)
        pc.teardown()
    finally:
        for s, h in saved.items():
            signal.signal(s, h)
    assert sent
    assert (fake.mode[5], fake.out[5], fake.level[5], fake.pwm[5]) == (1, True, 0, [100000, 90000])
    assert "# end: channel 5 mode 1" in capsys.readouterr().out


def test_second_reload_keeps_the_first_snapshot(fake, monkeypatch):
    # OBSERVED 2026-12-03: rmmod_during_pwm_running saved a new snapshot after
    # rmmod_during_pwm's reload had left channels 7-13 inputs, so the restore
    # file no longer held the good state (channel 11 stayed an input). The
    # snapshot is taken once per run, before the first reload.
    line = " gpio-84  (                    |seestar-gpios       ) %s\n"
    texts = iter([line % "out hi", line % "in lo"])
    monkeypatch.setattr(pc, "read_gpio_text", lambda: next(texts))
    monkeypatch.setattr(pc.PR, "boot_id", lambda: "boot-A")
    monkeypatch.setattr(pc.PR, "boot_time", lambda: 1000)
    first = pc.save_lines()
    second = pc.save_lines()
    assert first[7] == ("out", "hi") and second == first
    assert pc.PR.load(pc.SNAP)[0][7] == ("out", "hi")
