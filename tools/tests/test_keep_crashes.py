# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-keep-crashes: the stock imager's crash reports (written to RAM, so lost at reboot) are copied to p5, with the tail of its log, which
shows the request it died on. A script run on a made-up report directory shows what it keeps; the units show when."""
import os
import stat
import subprocess

from test_stock_world import LIB, UNITS

SCRIPT = LIB / "keep-crashes.sh"


def report(src, name, manifest=True):
    d = src / name
    d.mkdir(parents=True)
    (d / "abc.dmp").write_bytes(b"minidump")
    (d / "abc.meta").write_text("meta")
    (d / "log_imager.txt").write_text("".join(f"line {i}\n" for i in range(100)))
    if manifest:
        (d / "manifest.json").write_text("{}")
    return d


def run(tmp_path, keep="20", tail="5"):
    src, kept = tmp_path / "zwo-log", tmp_path / "p5-crashes"
    src.mkdir(exist_ok=True)
    env = {**os.environ, "SRC": str(src), "KEPT": str(kept), "KEEP": keep, "TAIL": tail}
    r = subprocess.run(["sh", str(SCRIPT)], env=env, capture_output=True, text=True, timeout=20)
    return r, src, kept


def test_a_finished_report_is_kept_with_its_manifest_dump_and_the_end_of_the_log(tmp_path):
    report(tmp_path / "zwo-log", "crash_imager_20261221_09_32_07")
    r, src, kept = run(tmp_path)
    assert r.returncode == 0, r.stderr
    d = kept / "crash_imager_20261221_09_32_07"
    assert sorted(p.name for p in d.iterdir()) == ["abc.dmp", "log-tail.txt", "manifest.json"]
    assert (d / "log-tail.txt").read_text().splitlines() == [f"line {i}" for i in range(95, 100)], "only the last lines: the request it died on"


def test_what_is_kept_is_private_to_root(tmp_path):
    report(tmp_path / "zwo-log", "crash_imager_20261221_09_32_07")
    r, src, kept = run(tmp_path)
    assert r.returncode == 0, r.stderr
    d = kept / "crash_imager_20261221_09_32_07"
    assert stat.S_IMODE(d.stat().st_mode) == 0o700
    assert all(stat.S_IMODE(p.stat().st_mode) == 0o600 for p in d.iterdir())


def test_a_report_still_being_written_is_left_for_the_next_run(tmp_path):
    report(tmp_path / "zwo-log", "crash_imager_20261221_09_32_07", manifest=False)
    r, src, kept = run(tmp_path)
    assert r.returncode == 0, r.stderr
    assert not kept.exists() or not list(kept.iterdir())
    (src / "crash_imager_20261221_09_32_07" / "manifest.json").write_text("{}")
    r, src, kept = run(tmp_path)
    assert (kept / "crash_imager_20261221_09_32_07" / "manifest.json").exists()


def test_a_report_already_kept_is_not_copied_again(tmp_path):
    report(tmp_path / "zwo-log", "crash_imager_20261221_09_32_07")
    run(tmp_path)
    kept_log = tmp_path / "p5-crashes" / "crash_imager_20261221_09_32_07" / "log-tail.txt"
    kept_log.write_text("edited")
    r, src, kept = run(tmp_path)
    assert r.returncode == 0, r.stderr
    assert kept_log.read_text() == "edited"


def test_only_the_newest_reports_are_kept(tmp_path):
    for i in range(4):
        report(tmp_path / "zwo-log", f"crash_imager_20261221_09_3{i}_00")
        r, src, kept = run(tmp_path, keep="2")
        assert r.returncode == 0, r.stderr
    # the two oldest are gone from p5 even though they are still in the source (a later run copies one back and prunes it again)
    assert sorted(p.name for p in kept.iterdir()) == ["crash_imager_20261221_09_32_00", "crash_imager_20261221_09_33_00"]


def test_no_reports_is_not_an_error(tmp_path):
    r, src, kept = run(tmp_path)
    assert r.returncode == 0, r.stderr


def test_the_timer_runs_it_after_p5_is_up_and_the_image_enables_it():
    s = (UNITS / "freestar-keep-crashes.service").read_text()
    assert "Type=oneshot" in s and "ExecStart=/usr/lib/freestar/keep-crashes.sh" in s
    assert "After=home-pi.mount" in s and "Requires=home-pi.mount" in s
    t = (UNITS / "freestar-keep-crashes.timer").read_text()
    assert "OnUnitActiveSec=" in t and "OnBootSec=" in t and "WantedBy=timers.target" in t
    assert "freestar-keep-crashes.timer" in (UNITS.parent.parent.parent.parent / "build.sh").read_text()
