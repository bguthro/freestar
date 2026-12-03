# SPDX-License-Identifier: GPL-2.0
# Written from docs/specs/drivers/pwm_gpio.md and observations-2026-12.md,
# seestar-os commit 169f579.
"""Pure parts of device/pwm_restore.py: the debugfs parse, the diff and the
restore plan (channels 1-5 are never restored)."""
import itertools
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device"))
import pwm_restore as pr  # noqa: E402

# The S50 idle state (observations-2026-12.md, seestar-gpios table).
IDLE = {0: ("in", "hi"), 1: ("out", "hi"), 2: ("out", "hi"), 3: ("out", "hi"), 4: ("out", "hi"),
        5: ("in", "lo"), 6: ("in", "hi"), 7: ("out", "hi"), 8: ("out", "lo"), 9: ("out", "lo"),
        10: ("in", "hi"), 11: ("out", "lo"), 12: ("out", "hi"), 13: ("out", "lo")}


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
