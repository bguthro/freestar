# SPDX-License-Identifier: GPL-3.0-or-later
"""night_run.py: an unattended run stops on a low kernel gauge and parks."""
import importlib.util
from pathlib import Path

SRC = Path(__file__).resolve().parents[1] / "validation" / "night_run.py"


def load():
    spec = importlib.util.spec_from_file_location("night_run", SRC)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def gauge(tmp_path, capacity, volts="3700000", status="Discharging"):
    for k, v in (("capacity", capacity), ("voltage_now", volts), ("status", status)):
        (tmp_path / k).write_text(v + "\n")
    return str(tmp_path) + "/"


def test_the_gauge_is_read_from_the_kernel_files(tmp_path):
    m = load()
    assert m.read_battery(gauge(tmp_path, "63")) == {"percent": 63, "millivolts": 3700, "status": "Discharging"}


def test_low_means_at_or_below_the_limit(tmp_path):
    m = load()
    assert m.is_low(20) and m.is_low(5) and not m.is_low(21)


def test_an_unreadable_gauge_counts_as_low(tmp_path):
    # Stop and park when the gauge cannot be read: never carry on blind.
    m = load()
    assert m.read_battery(str(tmp_path / "missing") + "/") is None
    assert m.is_low(None)


def test_stack_checks_the_gauge_and_run_ends_by_parking():
    src = SRC.read_text()
    assert "is_low(" in src.split("def stack")[1].split("def battery")[0]
    assert '"scope_park"' in src
    assert 'a[:1] == ["park"]' in src
