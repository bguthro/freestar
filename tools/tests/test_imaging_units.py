# SPDX-License-Identifier: GPL-3.0-or-later
"""The camera and stack daemons ship as units that are never started at boot: they take the camera from the stock imager."""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
UNITS = ROOT / "os/overlay/etc/systemd/system"
BUILD = (ROOT / "os/build.sh").read_text()


def unit(name):
    return (UNITS / name).read_text()


def test_neither_unit_can_start_at_boot():
    for n in ("freestar-camerad.service", "freestar-stackd.service"):
        assert "[Install]" not in unit(n), n
        assert n not in BUILD, f"{n} must not be enabled by the build"


def test_camerad_takes_the_camera_from_the_stock_world_and_serves_metrics_on_loopback():
    u = unit("freestar-camerad.service")
    # not a static Conflicts= (the camera hand-over keeps the stock world running without the camera): a start hook stops it unless
    # the hand-over flag is set (test_handover_wiring.py)
    assert "Conflicts=" not in u and "ExecStartPre=+/usr/lib/freestar/handover.sh claim" in u
    assert "ExecStart=/usr/lib/freestar/freestar-camerad --metrics 127.0.0.1:9478" in u


def test_stackd_needs_camerad_and_serves_metrics_on_loopback():
    u = unit("freestar-stackd.service")
    assert re.search(r"^Requires=.*freestar-camerad\.service", u, re.M)
    assert re.search(r"^After=.*freestar-camerad\.service", u, re.M)
    assert "ExecStart=/usr/lib/freestar/freestar-stackd --metrics 127.0.0.1:9477 $FREESTAR_STACKD_ARGS" in u
    assert "EnvironmentFile=-/home/pi/freestar/stackd.env" in u


def test_no_metrics_address_in_these_units_is_off_loopback():
    for n in ("freestar-camerad.service", "freestar-stackd.service"):
        assert "0.0.0.0" not in re.sub(r"(?m)^#.*$", "", unit(n)), n
