# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwm_gpio.md and observations-2026-12.md,
# freestar commit 169f579.
"""Pure parts of device/pwm_restore.py: the debugfs parse, the diff and the
restore plan (channels 1-5 are never restored)."""
import itertools
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device"))
import pwm_restore as pr  # noqa: E402

# The S50 idle state (observations-2026-12.md, seestar-gpios table).
IDLE = {0: ("in", "hi"), 1: ("out", "hi"), 2: ("out", "hi"), 3: ("out", "hi"), 4: ("out", "hi"),
        5: ("in", "lo"), 6: ("in", "hi"), 7: ("out", "hi"), 8: ("out", "lo"), 9: ("out", "lo"),
        10: ("in", "hi"), 11: ("out", "lo"), 12: ("out", "hi"), 13: ("out", "lo")}


@pytest.fixture(autouse=True)
def this_boot(monkeypatch):
    """The host has no /proc: every snapshot and restore runs in boot A."""
    monkeypatch.setattr(pr, "boot_id", lambda: "boot-A")
    monkeypatch.setattr(pr, "boot_time", lambda: 1000)


def debugfs(states, extra=True):
    rows = ["gpiochip2: GPIOs 64-95, parent: platform/ff630000.gpio, gpio2:"]
    for ch, (d, lvl) in sorted(states.items()):
        rows.append(" gpio-%-3d (                    |pwm-gpio            ) %s %s ACTIVE LOW" % (pr.CHAN_GPIO[ch], d, lvl))
    if extra:
        rows.append(" gpio-85  (                    |pwrkeyled           ) out lo    ")
    return "\n".join(rows)


def test_chan_gpio_is_the_s50_table():
    assert pr.CHAN_GPIO == (109, 110, 111, 116, 117, 82, 83, 84, 72, 73, 96, 78, 74, 88)


def test_parse_lines_maps_gpios_to_channels_and_ignores_others():
    assert pr.parse_lines(debugfs(IDLE)) == IDLE
    assert pr.parse_lines(debugfs({7: ("out", "hi")})) == {7: ("out", "hi")}
    assert pr.parse_lines("") == {}


def test_diff():
    after = {**IDLE, **{7: ("in", "lo"), 1: ("in", "lo")}}
    del after[13]
    assert pr.diff(IDLE, after) == [(1, ("out", "hi"), ("in", "lo")), (7, ("out", "hi"), ("in", "lo")),
                                    (13, ("out", "lo"), None)]
    assert pr.diff(IDLE, dict(IDLE)) == []


def test_plan_after_a_reprobe_imager_redrove_1_to_4():
    # Everything an input after the reprobe; the imager put 1-4 back.
    after = {ch: ("in", "lo") for ch in range(14)}
    after.update({ch: IDLE[ch] for ch in (1, 2, 3, 4)})
    p = pr.plan(pr.diff(IDLE, after))
    assert p["restore"] == [(7, 1), (8, 0), (9, 0), (11, 0), (12, 1), (13, 0)]
    assert p["warn"] == []
    assert sorted(p["note"]) == [0, 6, 10]


def test_plan_warns_about_power_ports_and_notes_heater():
    after = {**IDLE, **{2: ("in", "lo"), 5: ("out", "hi")}}
    p = pr.plan(pr.diff(IDLE, after))
    assert p == {"restore": [], "warn": [2], "note": [5]}


def test_plan_never_restores_channels_0_to_5():
    states = [None, ("in", "lo"), ("in", "hi"), ("out", "lo"), ("out", "hi")]
    for b, a in itertools.product(states, repeat=2):
        if b == a:
            continue
        diffs = [(ch, b, a) for ch in range(14)]
        restored = {ch for ch, _ in pr.plan(diffs)["restore"]}
        assert not restored & {0, 1, 2, 3, 4, 5}
        assert restored <= set(range(6, 14))
        if b is not None and b[0] == "out":
            assert restored == set(range(6, 14))
        else:
            assert restored == set()


@pytest.mark.parametrize("ch", [0, 1, 2, 3, 4, 5])
def test_drive_refuses_channels_0_to_5(ch):
    with pytest.raises(ValueError):
        pr.drive(-1, ch, 1)  # refused before the fd is used


def test_describe():
    assert pr.describe((7, ("out", "hi"), None)) == "ch7 gpio-84: out hi -> not listed"


def test_restore_drives_only_the_plan(monkeypatch, tmp_path, capsys):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    cur = {ch: ("in", "lo") for ch in range(14)}
    cur.update({ch: IDLE[ch] for ch in (1, 2, 3, 4)})
    driven = []

    def drive(fd, ch, level):
        driven.append((ch, level))
        cur[ch] = ("out", "hi" if level else "lo")

    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    monkeypatch.setattr(pr, "drive", drive)
    monkeypatch.setattr(pr.os, "open", lambda *a: -1)
    monkeypatch.setattr(pr.os, "close", lambda fd: None)
    rc = pr.restore(str(snap), 0)
    out = capsys.readouterr().out
    assert driven == [(7, 1), (8, 0), (9, 0), (11, 0), (12, 1), (13, 0)]
    assert rc == 0 and "WARNING" not in out
    assert "pwm_restore: diff ch0 gpio-109: in hi -> in lo" in out


def test_restore_warns_and_fails_when_a_power_port_differs(monkeypatch, tmp_path, capsys):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    cur = {**IDLE, **{3: ("in", "lo")}}
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    rc = pr.restore(str(snap), 0)
    out = capsys.readouterr().out
    assert rc == 1 and "WARNING: power port ch3 gpio-116: out hi -> in lo" in out


class FakeClock:
    """time.monotonic/time.sleep stand-ins: sleep advances the clock."""

    def __init__(self):
        self.t = 0.0
        self.sleeps = []

    def clock(self):
        return self.t

    def sleep(self, s):
        self.sleeps.append(s)
        self.t += s


def lost_after_reprobe():
    """Every line an input after the reprobe, the imager not yet back."""
    return {ch: ("in", "lo") for ch in range(14)}


def test_main_default_wait_is_30(monkeypatch):
    seen = {}
    monkeypatch.setattr(pr, "restore", lambda path, wait: seen.setdefault("wait", wait) and 0)
    pr.main(["restore", "x.json"])
    assert seen["wait"] == 30.0


def test_wait_for_match_stops_early_once_nothing_differs(monkeypatch):
    fc = FakeClock()
    cur = lost_after_reprobe()

    def read():
        if fc.t >= 6:  # the imager is back and nothing differs
            cur.update(IDLE)
        return debugfs(cur)

    monkeypatch.setattr(pr, "read_text", read)
    assert pr.wait_for_match(IDLE, 30, 2.0, fc.clock, fc.sleep) == []
    assert fc.sleeps == [2.0, 2.0, 2.0] and fc.t == 6


def test_wait_for_match_runs_to_the_deadline_and_clamps_the_last_sleep(monkeypatch):
    fc = FakeClock()
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(lost_after_reprobe()))
    d = pr.wait_for_match(IDLE, 5, 2.0, fc.clock, fc.sleep)
    assert fc.sleeps == [2.0, 2.0, 1.0] and fc.t == 5
    assert [ch for ch, _, _ in d] == [ch for ch in range(14) if ch != 5]  # ch5 idles in lo


def test_wait_for_match_zero_wait_checks_once(monkeypatch):
    fc = FakeClock()
    calls = []
    monkeypatch.setattr(pr, "read_text", lambda: calls.append(1) or debugfs(lost_after_reprobe()))
    pr.wait_for_match(IDLE, 0, 2.0, fc.clock, fc.sleep)
    assert fc.sleeps == [] and len(calls) == 1


def test_restore_power_port_late_no_false_warning(monkeypatch, tmp_path, capsys):
    """The 2026-12-03 case: ch1 is re-driven after 10 s. The loop keeps
    checking, so no WARNING; ch7 is restored only after the deadline."""
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    fc = FakeClock()
    cur = dict(IDLE)
    cur.update({1: ("in", "lo"), 7: ("in", "lo")})
    driven = []

    def read():
        if fc.t >= 14:
            cur[1] = IDLE[1]
        return debugfs(cur)

    def drive(fd, ch, level):
        assert fc.t >= 30, "restored before the deadline"
        driven.append((ch, level))
        cur[ch] = ("out", "hi" if level else "lo")

    monkeypatch.setattr(pr, "read_text", read)
    monkeypatch.setattr(pr, "drive", drive)
    monkeypatch.setattr(pr.os, "open", lambda *a: -1)
    monkeypatch.setattr(pr.os, "close", lambda fd: None)
    rc = pr.restore(str(snap), 30, 2.0, fc.clock, fc.sleep)
    out = capsys.readouterr().out
    assert driven == [(7, 1)]
    assert rc == 0 and "WARNING" not in out and "all 14 lines as before" in out


def test_restore_power_port_never_back_warns_after_the_deadline(monkeypatch, tmp_path, capsys):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    fc = FakeClock()
    cur = {**IDLE, **{2: ("in", "lo")}}
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    monkeypatch.setattr(pr, "drive", lambda *a: pytest.fail("nothing to restore on 6-13"))
    rc = pr.restore(str(snap), 30, 2.0, fc.clock, fc.sleep)
    out = capsys.readouterr().out
    assert fc.t == 30
    assert rc == 1 and "WARNING: power port ch2 gpio-111: out hi -> in lo" in out


def test_restore_node_open_failure_still_reports(monkeypatch, tmp_path, capsys):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    cur = {**IDLE, **{7: ("in", "lo")}}
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))

    def no_node(*a):
        raise FileNotFoundError(2, "No such file or directory")

    monkeypatch.setattr(pr.os, "open", no_node)
    monkeypatch.setattr(pr, "drive", lambda *a: pytest.fail("no fd, nothing driven"))
    rc = pr.restore(str(snap), 0)
    out = capsys.readouterr().out
    assert rc == 1
    assert "pwm_restore: cannot open /dev/pwm-gpio-misc" in out
    assert "pwm_restore: diff ch7 gpio-84: out hi -> in lo" in out
    assert "WARNING: channels [7] still differ after the restore" in out


def _early_setup(monkeypatch, tmp_path):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    cur = lost_after_reprobe()  # right after insmod: everything an input
    driven = []

    def drive(fd, ch, level):
        driven.append((ch, level))
        cur[ch] = ("out", "hi" if level else "lo")

    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    monkeypatch.setattr(pr, "drive", drive)
    monkeypatch.setattr(pr.os, "open", lambda *a: -1)
    monkeypatch.setattr(pr.os, "close", lambda fd: None)
    return snap, driven


def test_restore_early_drives_6_to_13_at_once_and_is_quiet_about_power_ports(monkeypatch, tmp_path, capsys):
    snap, driven = _early_setup(monkeypatch, tmp_path)
    sleeps = []
    monkeypatch.setattr(pr.time, "sleep", lambda s: sleeps.append(s))
    rc = pr.main(["restore", str(snap), "--early"])
    out = capsys.readouterr().out
    assert driven == [(7, 1), (8, 0), (9, 0), (11, 0), (12, 1), (13, 0)]
    assert all(ch >= 6 for ch, _ in driven)
    assert rc == 0 and sleeps == []
    assert "WARNING" not in out and "power port" not in out
    assert "restored ch7 gpio-84 to out hi" in out


def test_restore_early_fails_when_a_restore_fails(monkeypatch, tmp_path, capsys):
    snap, driven = _early_setup(monkeypatch, tmp_path)

    def bad(fd, ch, level):
        raise OSError("EIO")
    monkeypatch.setattr(pr, "drive", bad)
    rc = pr.main(["restore", str(snap), "--early"])
    assert rc == 1 and "restoring ch7 failed" in capsys.readouterr().out


def test_plan_ignores_level_on_power_ports_that_stay_outputs():
    # Port 1 can run PWM (is_pwm), so its level differs from sample to sample
    # (OBSERVED 2026-12-03: high in 201 of 400 samples). Only a port left as
    # an input is a problem.
    before = {**IDLE, 1: ("out", "hi")}
    after = {**IDLE, 1: ("out", "lo")}
    assert pr.plan(pr.diff(before, after))["warn"] == []
    after_in = {**IDLE, 1: ("in", "lo")}
    assert pr.plan(pr.diff(before, after_in))["warn"] == [1]


def test_restore_no_warning_for_a_pwm_power_port(monkeypatch, tmp_path, capsys):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(IDLE))
    pr.snapshot(str(snap))
    cur = {**IDLE, 1: ("out", "lo")}
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    rc = pr.restore(str(snap), 0)
    assert rc == 0 and "WARNING" not in capsys.readouterr().out


# --- stale snapshots ---------------------------------------------------------------

def _snap(monkeypatch, tmp_path, states=IDLE):
    snap = tmp_path / "s.json"
    monkeypatch.setattr(pr, "read_text", lambda: debugfs(states))
    pr.snapshot(str(snap))
    return snap


def test_snapshot_records_the_boot(monkeypatch, tmp_path):
    snap = _snap(monkeypatch, tmp_path)
    d = json.loads(snap.read_text())
    assert d["boot_id"] == "boot-A" and d["btime"] == 1000 and d["taken"] >= 1000
    assert pr.load(str(snap)) == (IDLE, None)


def test_load_refuses_an_old_format_snapshot(tmp_path):
    snap = tmp_path / "s.json"
    snap.write_text(json.dumps({str(ch): list(st) for ch, st in IDLE.items()}))
    lines, why = pr.load(str(snap))
    assert lines is None and "no boot id" in why


def test_load_refuses_a_snapshot_from_an_earlier_boot(monkeypatch, tmp_path):
    snap = _snap(monkeypatch, tmp_path)
    monkeypatch.setattr(pr, "boot_id", lambda: "boot-B")
    lines, why = pr.load(str(snap))
    assert lines is None and "earlier boot" in why


def test_load_without_boot_id_compares_with_btime(monkeypatch, tmp_path):
    monkeypatch.setattr(pr, "boot_id", lambda: None)
    snap = _snap(monkeypatch, tmp_path)
    assert pr.load(str(snap))[1] is None
    monkeypatch.setattr(pr, "boot_time", lambda: 10 ** 12)  # booted after it was taken
    lines, why = pr.load(str(snap))
    assert lines is None and "older than the current boot" in why


def test_restore_from_a_stale_snapshot_restores_only_channel_7(monkeypatch, tmp_path, capsys):
    snap = _snap(monkeypatch, tmp_path)
    monkeypatch.setattr(pr, "boot_id", lambda: "boot-B")
    cur = lost_after_reprobe()
    driven = []

    def drive(fd, ch, level):
        driven.append((ch, level))
        cur[ch] = ("out", "hi" if level else "lo")

    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    monkeypatch.setattr(pr, "drive", drive)
    monkeypatch.setattr(pr.os, "open", lambda *a: -1)
    monkeypatch.setattr(pr.os, "close", lambda fd: None)
    for argv in (["restore", str(snap), "--early"], ["restore", str(snap), "--wait", "0"]):
        rc = pr.main(argv)
        assert rc == 1
    out = capsys.readouterr().out
    assert driven == [(7, 1)]  # once: the second run finds it out hi
    assert "REFUSING" in out and "earlier boot" in out


def test_channel_7_recorded_as_input_is_restored_out_hi(monkeypatch, tmp_path, capsys):
    # An earlier failed restore left ch7 an input before this snapshot.
    snap = _snap(monkeypatch, tmp_path, {**IDLE, 7: ("in", "lo")})
    cur = {**IDLE, 7: ("in", "lo")}
    driven = []

    def drive(fd, ch, level):
        driven.append((ch, level))
        cur[ch] = ("out", "hi" if level else "lo")

    monkeypatch.setattr(pr, "read_text", lambda: debugfs(cur))
    monkeypatch.setattr(pr, "drive", drive)
    monkeypatch.setattr(pr.os, "open", lambda *a: -1)
    monkeypatch.setattr(pr.os, "close", lambda fd: None)
    rc = pr.main(["restore", str(snap), "--early"])
    out = capsys.readouterr().out
    assert driven == [(7, 1)] and rc == 0
    assert "WARNING: the snapshot shows channel 7" in out
    rc = pr.main(["restore", str(snap), "--wait", "0"])
    out = capsys.readouterr().out
    assert rc == 0 and driven == [(7, 1)] and "all 14 lines as before" in out
