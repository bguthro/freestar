# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-timezone: the root helper that applies the zone the guider writes for pi_set_time."""
import os
import re
import subprocess
from pathlib import Path

from test_stock_world import LIB, UNITS

SCRIPT = LIB / "apply-timezone.sh"


def apply(tmp_path, request):
    zi = tmp_path / "zoneinfo"
    (zi / "America").mkdir(parents=True, exist_ok=True)
    (zi / "America" / "Chicago").write_text("tz")
    etc = tmp_path / "etc"
    etc.mkdir(exist_ok=True)
    req = tmp_path / "request"
    if request is not None:
        req.write_text(request)
    env = {**os.environ, "ZONEINFO": str(zi), "ETC": str(etc), "REQUEST": str(req)}
    r = subprocess.run(["sh", str(SCRIPT)], env=env, capture_output=True, text=True, timeout=20)
    return r, etc, req


def test_a_known_zone_is_linked_and_written_and_marked_set(tmp_path):
    r, etc, req = apply(tmp_path, "America/Chicago")
    assert r.returncode == 0, r.stderr
    assert os.readlink(etc / "localtime") == str(tmp_path / "zoneinfo" / "America" / "Chicago")
    assert (etc / "timezone").read_text().strip() == "America/Chicago"
    assert (etc / "freestar-tz-set").exists(), "stock-identity must not put the stock zone back"
    assert not req.exists(), "the request is consumed"


def test_a_bad_name_changes_nothing(tmp_path):
    for bad in ("../../etc/passwd", "America/Nowhere", "America/Chicago; reboot", "", "/America/Chicago"):
        r, etc, req = apply(tmp_path, bad)
        assert not (etc / "localtime").exists(), bad
        assert not (etc / "timezone").exists(), bad
        assert not req.exists(), bad


def test_the_units_watch_the_request_and_run_the_script_as_a_oneshot():
    p = (UNITS / "freestar-timezone.path").read_text()
    assert re.search(r"^PathChanged=/home/pi/freestar/timezone-request$", p, re.M)
    s = (UNITS / "freestar-timezone.service").read_text()
    assert "Type=oneshot" in s and "ExecStart=/usr/lib/freestar/apply-timezone.sh" in s
    assert "freestar-timezone.path" in (Path(__file__).resolve().parent.parent.parent / "os" / "build.sh").read_text()
