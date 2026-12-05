# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwrled_gpio.md, freestar commit 460123a.
"""pwrled_conf.py's previous_group_off against a fake /dev/pwrled-misc."""
import argparse
import errno
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device" / "conformance"))
import conf  # noqa: E402
import pwrled_conf as plc  # noqa: E402

GROUPS = {0: (), 1: (85,), 2: (86,), 3: (85, 86), 10: (87,)}


class FakeLed:
    """Steady commands only. ALL_OFF: a valid write switches every line off
    first (ours); otherwise only the group of the last valid command, which
    an invalid write resets to 0 (one reading of stock)."""

    def __init__(self, all_off):
        self.all_off, self.high, self.mode = all_off, set(), 0

    def write(self, payload):
        try:
            cmd = int(payload.decode())
        except ValueError:
            self.mode = 0
            raise OSError(errno.EFAULT, "bad")
        if self.all_off:
            self.high.clear()
        else:
            self.high -= set(GROUPS[self.mode])
        self.high |= set(GROUPS[cmd])
        self.mode = cmd
        return len(payload)

    def levels(self, lines):
        return {n: "hi" if n in self.high else "lo" for n in lines}


@pytest.fixture
def led(monkeypatch):
    def make(all_off, **args):
        f = FakeLed(all_off)
        monkeypatch.setattr(plc, "write", f.write)
        monkeypatch.setattr(plc, "read_gpio_levels", f.levels)
        monkeypatch.setattr(plc.time, "sleep", lambda s: None)
        a = dict(which="stock", stock_ref=None)
        a.update(args)
        monkeypatch.setattr(plc, "ARGS", argparse.Namespace(**a))
        return f
    return make


def test_stock_prints_the_line_states_as_ref(led):
    led(False)
    assert plc.previous_group_off() == "ref=85=hi,86=hi,87=lo"
    led(True)
    assert plc.previous_group_off() == "ref=85=hi,86=lo,87=lo"


def test_ours_compares_with_stock_ref(led):
    led(True, which="ours", stock_ref="85=hi,86=lo,87=lo")
    assert plc.previous_group_off() == "ref=85=hi,86=lo,87=lo (matches --stock-ref)"
    led(True, which="ours", stock_ref="85=hi,86=hi,87=lo")
    with pytest.raises(conf.Fail, match="stock 85=hi,86=hi"):
        plc.previous_group_off()
    led(True, which="ours")
    with pytest.raises(plc.Skip, match="needs --stock-ref"):
        plc.previous_group_off()


def test_stock_ref_option_parses():
    assert plc.parse_args(["--which", "ours", "--stock-ref", "85=hi,86=lo,87=lo"]).stock_ref == "85=hi,86=lo,87=lo"


def test_sigterm_during_style_restore_still_restores(monkeypatch, capsys):
    import os
    import signal
    saved = {s: signal.getsignal(s) for s in (signal.SIGTERM, signal.SIGHUP)}
    conf.exit_on_signals()
    written = []

    def write(payload):
        if not written:
            os.kill(os.getpid(), signal.SIGTERM)
            for _ in range(1000):
                pass
        written.append(payload)
        return len(payload)

    monkeypatch.setattr(plc, "write", write)
    monkeypatch.setattr(plc, "read_cmd", lambda: (1, "2"))
    try:
        plc.restore("2")
    finally:
        for s, h in saved.items():
            signal.signal(s, h)
    assert written == [b"2"] and "# restored style '2'" in capsys.readouterr().out
