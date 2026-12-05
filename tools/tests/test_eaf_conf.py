# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/eaf.md, freestar commit c6a2e77.
"""Pure helpers of eaf_conf.py, and its cases run against a fake driver that
follows docs/specs/drivers/eaf.md (ioctls, Pulse train), on the host."""
import argparse
import errno
import struct
import sys
import time
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device" / "conformance"))
import conf  # noqa: E402
import eaf_conf as ec  # noqa: E402

# The spec's ioctls table, verbatim.
SPEC_HEX = {"GET_MODE": 0x800C4501, "SET_MODE": 0x400C4502, "GET_PWM": 0x80144503, "SET_PWM": 0x40144504,
            "START": 0x40044505, "STOP": 0x40044506, "GET_LEVEL": 0x40084507, "SET_LEVEL": 0x40084508}


def test_ioctl_numbers_match_spec_table():
    assert ec.IOCTLS == SPEC_HEX


def test_bad_numbers_keep_magic_and_size():
    assert ec.ior("E", 0, 12) == 0x800C4500
    assert ec.ior("E", 9, 12) == 0x800C4509
    assert ec.ior("Z", 1, 12) == 0x800C5A01


def test_struct_packing_sizes_and_order():
    assert ec.pack_index(3) == bytearray(b"\x03\0\0\0")
    assert len(ec.pack_work_mode(3)) == 12 and len(ec.pack_gpio_level(3)) == 8 and len(ec.pack_pwm(3)) == 20
    assert ec.unpack_work_mode(struct.pack("<3I", 3, 2, 17)) == (3, 2, 17)
    assert ec.unpack_pwm(ec.pack_pwm(3, 1500000, 50, 100, 5)) == (3, 1500000, 50, 100, 5)
    assert ec.unpack_gpio_level(ec.pack_gpio_level(10, 1)) == (10, 1)


def test_train_duration_from_first_decrement_to_zero():
    trace = [(0.000, 400), (0.001, 400), (0.002, 399), (0.150, 10), (0.243, 0), (0.244, 0)]
    assert ec.train_duration(trace, 400) == pytest.approx(0.241)


def test_train_duration_unfinished_or_unstarted():
    assert ec.train_duration([(0.0, 400), (0.1, 5)], 400) is None
    assert ec.train_duration([(0.0, 400), (0.1, 400)], 400) is None
    assert ec.train_duration([], 400) is None


def test_stopped_emitted_counts_the_partial_pulse():
    assert ec.stopped_emitted(400, 66) == 67
    assert ec.stopped_emitted(400, 0) == 1
    assert ec.stopped_emitted(400, 400) == 400
    assert ec.stopped_emitted(400, 999) == 400


def test_kernel_problems():
    lines = ["[1.0] eaf: exit.", "[1.5] DEBUG: eaf", "[2.0] Unable to handle ... Oops: 17", "[3.0] WARNING: CPU: 0",
             "[4] BUG: x", "[5] hrtimer: interrupt took 81250 ns"]
    assert ec.kernel_problems(lines) == lines[2:]


# --- fake driver -------------------------------------------------------------

SPEED = 10  # the fake runs 10x fast; the fixture shortens sleeps to match


class FakeEaf(ec.Eaf):
    """The spec's ioctl semantics on 13 channels; a train's remaining count
    falls by one per period of wall time (no ramp) and the train ends when
    GET_MODE sees remaining 0. Records every STEP train as (DIR level, ENABLE
    level, both at START; pulses emitted)."""

    def __init__(self, n=13):
        super().__init__()
        self.mode = [0] * n
        self.level = [0] * n
        self.pwm = [[0, 0, 0, 0] for _ in range(n)]  # period, duty, cntr, backlash
        self.t0 = [None] * n
        self.trains = []

    def open(self):
        pass

    def close(self):
        pass

    def _remaining(self, ch):
        period, _, cntr, backlash = self.pwm[ch]
        if self.t0[ch] is None:
            return 0
        done = int(SPEED * (time.monotonic() - self.t0[ch]) / (max(period, 1) / 1e9)) - backlash
        return max(0, cntr - max(done, 0))

    def _end(self, ch, stopped):
        if self.t0[ch] is None:
            return 0
        rem = self._remaining(ch)
        cntr = self.pwm[ch][2]
        done = cntr - rem
        edges = ec.stopped_emitted(cntr, done) + self.pwm[ch][3] if stopped else cntr + self.pwm[ch][3]
        self.trains.append(self.started + (edges,))
        self.t0[ch] = None
        self.final_rem = rem
        return done

    def ioctl(self, req, buf):
        if (req >> 8) & 0xFF != ord("E") or not 1 <= req & 0xFF <= 8:
            raise OSError(errno.EINVAL, "bad cmd")
        nr = req & 0xFF
        ch = struct.unpack_from("<I", buf)[0]
        if ch >= len(self.mode):
            raise OSError(errno.EINVAL, "index")
        if nr == 1:
            if self.t0[ch] is not None and self._remaining(ch) == 0:
                self._end(ch, False)  # ended by itself: mode 2, remaining 0
            rem = self._remaining(ch) if self.t0[ch] is not None else getattr(self, "final_rem", 0)
            struct.pack_into("<3I", buf, 0, ch, self.mode[ch], rem)
        elif nr == 2:
            mode = struct.unpack_from("<3I", buf)[1]
            if mode != self.mode[ch] and mode in (0, 1):
                if self.mode[ch] == 2:
                    self._end(ch, True)
                self.mode[ch] = mode
                self.level[ch] = 0
        elif nr == 3:
            struct.pack_into("<5I", buf, 0, ch, *self.pwm[ch])
        elif nr == 4:
            _, period, duty, cntr, backlash = struct.unpack_from("<5I", buf)
            self._stop(ch)
            if duty > 100:
                raise OSError(errno.EINVAL, "duty")
            self.pwm[ch] = [period, duty, cntr or 0xFFFFFFFF, backlash]
        elif nr == 5:
            period, duty = self.pwm[ch][:2]
            if self.mode[ch] == 2 or period == 0 or not 1 <= duty <= 100:
                raise OSError(errno.EINVAL, "start")
            if self.pwm[ch][2] == 0xFFFFFFFF:
                assert self.level[10] == 1, "unlimited train started with ENABLE low"
            self.mode[ch] = 2
            self.started = (self.level[6], self.level[10])  # DIR, ENABLE at START
            self.t0[ch] = time.monotonic()
        elif nr == 6:
            return self._stop(ch)
        elif nr == 7:
            if self.mode[ch] == 2:
                raise OSError(errno.EINVAL, "pwm mode")
            struct.pack_into("<I", buf, 4, self.level[ch])
        elif nr == 8:
            if self.mode[ch] != 1:
                raise OSError(errno.EINVAL, "not output")
            self.level[ch] = 1 if struct.unpack_from("<2I", buf)[1] else 0
        return 0

    def errno_at(self, req, addr):
        """An ioctl whose argument is the raw address ADDR: every command first
        copies the index from it, so a bad address gives EFAULT."""
        self.bad_addrs = getattr(self, "bad_addrs", []) + [(req, addr)]
        return errno.EFAULT if addr < 4096 else None

    def _stop(self, ch):
        done = 0
        if self.mode[ch] == 2:
            if self.t0[ch] is not None:  # still running: a stop
                done = self._end(ch, True)
            else:  # ended by itself: configured - remaining (Ruling 9)
                done = self.pwm[ch][2] - getattr(self, "final_rem", 0)
        self.mode[ch] = 0
        return done


@pytest.fixture
def fake(monkeypatch):
    f = FakeEaf()
    # The imager's idle state: 2 4 5 6 7 9 10 11 12 outputs; 9 10 12 high.
    for ch in (2, 4, 5, 6, 7, 9, 10, 11, 12):
        f.mode[ch] = 1
    for ch in (9, 10, 12):
        f.level[ch] = 1
    monkeypatch.setattr(ec, "E", f)
    monkeypatch.setattr(ec, "NET", 0)
    monkeypatch.setattr(ec, "NET_GATED", 0)
    monkeypatch.setattr(ec, "SUSPECT", False)
    monkeypatch.setattr(ec, "ENABLED", False)
    monkeypatch.setattr(ec, "dmesg_lines", lambda: [])
    monkeypatch.setattr(ec, "read_gpio_text", lambda: " gpio-103 ( |zwo-eaf ) %s lo\n"
                        % ("out" if f.mode[3] else "in"))
    real_sleep = time.sleep
    monkeypatch.setattr(ec.time, "sleep", lambda s: real_sleep(s / SPEED))
    return f


def run_cases(monkeypatch, capsys, names, **args):
    a = dict(which="stock", only=None, ko="/nonexistent", gating="unconfirmed", gating_wait=0.0, first_dir=0)
    a.update(args)
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(**a))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    cases = [c for c in conf.CASES if c[0] in names and c[1].__module__ == ec.__name__]
    with pytest.raises(SystemExit) as e:
        conf.run(cases)
    ec.teardown()
    return e.value.code, capsys.readouterr().out


DEFAULT = [n for n, f in conf.CASES if n not in ec.EXPLICIT_ONLY and f.__module__ == ec.__name__]


def net_steps(trains, enable_only=False):
    """Signed steps of the recorded trains (DIR 0 = +)."""
    return sum((e if d == 0 else -e) for d, en, e in trains if not enable_only or en == 0)


def test_all_default_cases_pass_on_spec_fake_and_net_zero(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, DEFAULT)
    assert code == 0, out
    assert "PASS ramp_500us_duration: " in out and " ms / " in out
    assert "SKIP rmmod_during_train: ours only" in out
    assert "enable_gating_check" not in out
    assert ec.NET == 0 and "compensating" not in out
    assert net_steps(fake.trains) == 0
    assert all(e > 0 for _, _, e in fake.trains)
    # end state: ENABLE high, saved outputs back, STEP stopped (mode 0)
    assert fake.level[10] == 1 and fake.mode[10] == 1 and fake.mode[3] == 0
    assert [fake.level[c] for c in (2, 4, 5, 7, 9, 11, 12)] == [0, 0, 0, 0, 1, 0, 1]


def test_first_dir_1_is_also_net_zero(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["count_and_remaining", "stop_returns_completed"], first_dir=1)
    assert code == 0, out
    assert fake.trains[0][0] == 1 and net_steps(fake.trains) == 0


def test_every_enable_low_train_is_bounded_and_paired(fake, monkeypatch, capsys):
    run_cases(monkeypatch, capsys, DEFAULT)
    low = [t for t in fake.trains if t[1] == 0]
    assert low and net_steps(low) == 0


def test_gating_confirmed_storm_keeps_enable_high(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["start_stop_storm"], gating="confirmed")
    assert code == 0, out
    assert "ENABLE high, STOP 0-2 ms after START" in out
    assert all(en == 1 for _, en, _ in fake.trains)


def test_gating_unconfirmed_storm_one_pulse_per_cycle(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["start_stop_storm"])
    assert code == 0, out
    assert len(fake.trains) == 1000 and all(e == 1 and en == 0 for _, en, e in fake.trains)
    assert net_steps(fake.trains) == 0


def test_rmmod_skips_without_confirmed_gating(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["rmmod_during_train"], which="ours")
    assert code == 0 and "SKIP rmmod_during_train: needs --gating confirmed" in out


def test_gating_check_runs_only_by_name_and_is_net_zero(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["enable_gating_check"])
    assert code == 0, out
    assert "PASS enable_gating_check" in out
    assert [(en, e) for _, en, e in fake.trains] == [(1, 20), (1, 20)]
    assert net_steps(fake.trains) == 0


def test_stop_return_is_checked_and_reported(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, ["stop_returns_completed"])
    assert code == 0, out
    assert "PASS stop_returns_completed: STOP returned " in out


def test_imbalance_is_compensated_at_teardown(fake, monkeypatch, capsys):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="unconfirmed"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    ec.enable(True)
    ec.train(0, 7)
    ec.enable(False)
    ec.teardown()
    assert "compensating +7 steps" in capsys.readouterr().out
    assert ec.NET == 0 and net_steps(fake.trains) == 0


def test_suspect_ledger_is_not_compensated(fake, monkeypatch, capsys):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="unconfirmed"))
    monkeypatch.setattr(ec, "NET", 5)
    monkeypatch.setattr(ec, "SUSPECT", True)
    ec.SAVED = ec.save_outputs()
    ec.teardown()
    assert "NOT compensating a balance of +5" in capsys.readouterr().out
    assert fake.trains == []


def test_sigterm_mid_train_is_booked_and_compensated(fake, monkeypatch, capsys):
    """A SIGTERM (SystemExit) while waiting on an ENABLE-low train: the train
    is stopped and booked while ENABLE is still low, so teardown drives the
    partial train back and the net motion is zero."""
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    real_sleep = time.sleep
    calls = []

    def sleep(s):
        calls.append(s)
        if len(calls) == 20:
            raise SystemExit(143)
        real_sleep(s / SPEED)

    monkeypatch.setattr(ec.time, "sleep", sleep)
    with pytest.raises(SystemExit):
        ec.pair(400)
    monkeypatch.setattr(ec.time, "sleep", lambda s: real_sleep(s / SPEED))
    ec.teardown()
    out = capsys.readouterr().out
    assert fake.trains[0][1] == 0 and 0 < fake.trains[0][2] < 400  # stopped mid-train, ENABLE low
    assert "compensating" in out
    assert net_steps(fake.trains) == 0


@pytest.mark.parametrize("script", ["eaf_conf", "pwm_gpio_conf", "pwrled_conf"])
def test_main_installs_the_signal_handlers(script, monkeypatch):
    import importlib
    mod = importlib.import_module(script)
    seen = []
    monkeypatch.setattr(mod, "exit_on_signals", lambda: seen.append(1))
    monkeypatch.setattr(mod, "preconditions", lambda: "stop here")
    monkeypatch.setattr(sys, "argv", [script, "--which", "stock"])
    with pytest.raises(SystemExit) as e:
        mod.main()
    assert e.value.code == 64 and seen == [1]


def test_gating_defaults_to_confirmed():
    # ENABLE high blocks steps: OBSERVED 2026-12-03 (eaf.md channel table).
    assert ec.parse_args(["--which", "stock"]).gating == "confirmed"
    assert ec.parse_args(["--which", "ours", "--gating", "unconfirmed"]).gating == "unconfirmed"


def _enable_high_train(monkeypatch, gating):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating=gating))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    ec.train(0, 7)  # ENABLE high


def test_unconfirmed_enable_high_pulses_are_reported_never_driven_back(fake, monkeypatch, capsys):
    _enable_high_train(monkeypatch, "unconfirmed")
    assert ec.NET == 0 and ec.NET_GATED == 7
    ec.teardown()
    out = capsys.readouterr().out
    assert fake.trains == [(0, 1, 7)]  # nothing driven back, least of all with ENABLE low
    assert "compensating" not in out
    assert "+7 steps sent with ENABLE high" in out


def test_confirmed_enable_high_pulses_are_not_booked(fake, monkeypatch, capsys):
    _enable_high_train(monkeypatch, "confirmed")
    assert ec.NET == 0 and ec.NET_GATED == 0
    ec.teardown()
    assert fake.trains == [(0, 1, 7)] and "ENABLE high" not in capsys.readouterr().out


# --- deferred-minor cases (item 17) ---------------------------------------------

NEW = ["get_level_mode2_einval", "set_level_outside_mode1_einval", "set_mode_leaving_2_halts",
       "efault_bad_pointer", "unlimited_train_counts_down"]


def test_new_cases_are_registered_by_default():
    assert all(n in DEFAULT for n in NEW)


def test_new_cases_pass_on_the_spec_fake_with_enable_high(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, NEW, gating="confirmed")
    assert code == 0, out
    for n in NEW:
        assert "PASS %s" % n in out
    assert all(en == 1 for _, en, _ in fake.trains)  # every train with ENABLE high
    assert "PASS unlimited_train_counts_down: GET_PWM count 4294967295" in out
    assert "PASS set_mode_leaving_2_halts: " in out and "line in" in out
    assert fake.bad_addrs == [(ec.GET_MODE, 1)]
    assert fake.mode[3] == 0 and fake.level[10] == 1


def test_new_train_cases_skip_or_stay_net_zero_unconfirmed(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, NEW, gating="unconfirmed")
    assert code == 0, out
    assert "SKIP set_mode_leaving_2_halts: needs --gating confirmed" in out
    assert "SKIP unlimited_train_counts_down: needs --gating confirmed" in out
    assert "PASS get_level_mode2_einval" in out
    assert all(en == 1 for _, en, _ in fake.trains) and net_steps(fake.trains) == 0
    assert ec.NET == 0 and ec.NET_GATED == 0


def test_unlimited_refuses_with_enable_low(fake, monkeypatch, capsys):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed", which="stock"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    monkeypatch.setattr(ec, "fresh", lambda: ec.E.set_level(ec.ENABLE, 0))  # a broken fresh()
    with pytest.raises(conf.Fail, match="ENABLE"):
        ec.unlimited_train_counts_down()
    assert fake.trains == []


class DeadTty:
    """stdout after the ssh session dropped: every write fails."""

    def write(self, s):
        raise OSError(errno.EIO, "Input/output error")

    def flush(self):
        raise OSError(errno.EIO, "Input/output error")


def test_teardown_reaches_net_zero_when_stdout_is_gone(fake, monkeypatch, capsys):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    ec.enable(True)
    ec.train(0, 7)  # a leg with ENABLE low, booked, not yet paired
    ec.enable(False)
    monkeypatch.setattr(sys, "stdout", DeadTty())
    ec.teardown()
    assert net_steps(fake.trains) == 0
    assert fake.mode[3] == 0 and fake.level[10] == 1 and ec.NET == 0


def test_signal_landing_after_a_booked_train_is_not_booked_twice(fake, monkeypatch, capsys):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    real = ec.account

    def account_then_signal(direction, pulses):
        real(direction, pulses)
        if ec.ENABLED:
            raise SystemExit(143)  # right after the success-path booking

    monkeypatch.setattr(ec, "account", account_then_signal)
    ec.enable(True)
    with pytest.raises(SystemExit):
        ec.train(0, 5)
    monkeypatch.setattr(ec, "account", real)
    assert ec.NET == 5


def test_all_default_cases_pass_with_gating_confirmed(fake, monkeypatch, capsys):
    code, out = run_cases(monkeypatch, capsys, DEFAULT, gating="confirmed")
    assert code == 0, out
    assert ec.NET == 0 and ec.NET_GATED == 0 and "compensating" not in out
    low = [t for t in fake.trains if t[1] == 0]
    assert low and net_steps(low) == 0


# --- a signal during a normal teardown (fix round 1) -----------------------------

import os  # noqa: E402
import signal  # noqa: E402


@pytest.fixture
def armed():
    saved = {s: signal.getsignal(s) for s in (signal.SIGTERM, signal.SIGHUP)}
    conf.exit_on_signals()
    yield
    for s, h in saved.items():
        signal.signal(s, h)


def test_sigterm_during_compensate_lets_teardown_finish(fake, monkeypatch, capsys, armed):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    ec.enable(True)
    ec.train(0, 7)  # an unpaired ENABLE-low leg: teardown must drive it back
    ec.enable(False)
    steps = []
    real_train, real_restore, real_stop = ec.train, ec.restore_outputs, fake.stop

    def train(*a, **k):
        os.kill(os.getpid(), signal.SIGTERM)  # a late `timeout` hits the compensation
        for _ in range(1000):
            pass
        steps.append("compensate")
        return real_train(*a, **k)

    monkeypatch.setattr(ec, "train", train)
    monkeypatch.setattr(ec, "restore_outputs", lambda s: steps.append("restore") or real_restore(s))
    monkeypatch.setattr(fake, "stop", lambda ch: steps.append("stop") or real_stop(ch))
    ec.teardown()  # must neither raise nor stop early
    out = capsys.readouterr().out
    assert steps[:2] == ["stop", "restore"] and steps[2:] [:1] == ["compensate"]
    assert "restore" in steps[3:] and steps.count("stop") >= 2
    assert "# end: " in out
    assert net_steps(fake.trains) == 0 and ec.NET == 0
    assert fake.mode[3] == 0 and fake.level[10] == 1


def test_wait_done_books_a_signal_right_after_start(fake, monkeypatch, capsys):
    """A signal at wait_done's first line (right after START): still booked."""
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    real_wait = ec.wait_done
    real_mono = time.monotonic
    state = {"armed": False}

    def mono():
        if state["armed"]:
            state["armed"] = False
            raise SystemExit(143)
        return real_mono()

    def wait_done(*a, **k):
        state["armed"] = True  # the next clock read, wait_done's first line, is hit
        return real_wait(*a, **k)

    monkeypatch.setattr(ec, "wait_done", wait_done)
    monkeypatch.setattr(ec.time, "monotonic", mono)
    ec.enable(True)
    with pytest.raises(SystemExit):
        ec.train(0, 50)
    monkeypatch.setattr(ec.time, "monotonic", real_mono)
    assert fake.trains and ec.NET == fake.trains[0][2] >= 1


def test_unlimited_with_no_samples_fails_cleanly(fake, monkeypatch, capsys):
    monkeypatch.setattr(ec, "ARGS", argparse.Namespace(first_dir=0, gating="confirmed", which="stock"))
    ec.SAVED = ec.save_outputs()
    ec.restore_outputs(ec.SAVED)
    real_mono, n = time.monotonic, [0]

    def mono():  # START and the window start at 0; every later read is 100 s on
        n[0] += 1
        return 0.0 if n[0] <= 2 else 100.0

    monkeypatch.setattr(ec.time, "monotonic", mono)
    with pytest.raises(conf.Fail, match="no GET_MODE sample"):
        ec.unlimited_train_counts_down()
    monkeypatch.setattr(ec.time, "monotonic", real_mono)
    assert fake.mode[3] == 0
