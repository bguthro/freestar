# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-journal: the journal lives on p5 (/home/pi), so an install, which resets the root's writable layer, keeps the old boots' logs.
A script run with fake tools shows what it does; the units show when."""
import os
import subprocess

from test_stock_world import LIB, UNITS

SCRIPT = LIB / "persist-journal.sh"
JOURNALD = UNITS.parent / "journald.conf.d" / "freestar.conf"


def run(tmp_path, mounted=False, kept_before=None, old_ids=(), machine_id=None):
    bin_ = tmp_path / "bin"
    bin_.mkdir(exist_ok=True)
    calls = tmp_path / "calls"
    # mountpoint says whether the bind is already there; the others only record what they were asked
    (bin_ / "mountpoint").write_text(f"#!/bin/sh\necho \"mountpoint $*\" >> \"{calls}\"\nexit {0 if mounted else 1}\n")
    for tool in ("mount", "journalctl"):
        (bin_ / tool).write_text(f"#!/bin/sh\necho \"{tool} $*\" >> \"{calls}\"\n")
    for f in bin_.iterdir():
        os.chmod(f, 0o755)
    live, kept = tmp_path / "var-log-journal", tmp_path / "p5-journal"
    (live / "machineid").mkdir(parents=True, exist_ok=True)
    (live / "machineid" / "system.journal").write_text("early boot lines")
    if kept_before is not None:
        (kept / "machineid").mkdir(parents=True, exist_ok=True)
        (kept / "machineid" / "system.journal").write_text(kept_before)
    # earlier boots' directories on p5, oldest first, each with a modification time in that order
    for i, name in enumerate(old_ids):
        (kept / name).mkdir(parents=True, exist_ok=True)
        (kept / name / "system.journal").write_text(f"boot {name}")
        os.utime(kept / name, (1000 + i, 1000 + i))
    env = {**os.environ, "PATH": f"{bin_}:{os.environ['PATH']}", "LIVE": str(live), "KEPT": str(kept), "JOURNAL_GROUP": ""}
    env["MACHINE_ID_FILE"] = str(tmp_path / "machine-id")  # never the host's own: a Linux machine has one
    if machine_id is not None:
        (tmp_path / "machine-id").write_text(machine_id + "\n")
    r = subprocess.run(["sh", str(SCRIPT)], env=env, capture_output=True, text=True, timeout=20)
    return r, live, kept, (calls.read_text().splitlines() if calls.exists() else [])


def test_the_early_journal_is_copied_to_p5_the_bind_made_and_the_journal_rotated(tmp_path):
    r, live, kept, calls = run(tmp_path)
    assert r.returncode == 0, r.stderr
    assert (kept / "machineid" / "system.journal").read_text() == "early boot lines", "what journald wrote before p5 was up is kept"
    # the early lines are put in an archive first (a name no other boot has), then p5 is bound over the directory and journald starts a file there
    assert calls[-3:] == ["journalctl --rotate", f"mount --bind {kept} {live}", "journalctl --rotate"], calls


def test_a_journal_already_on_p5_is_never_overwritten_by_the_stale_copy_under_the_bind(tmp_path):
    # a reboot without an install: the root still holds the file of an earlier boot, and p5 holds the same name with more in it
    r, live, kept, calls = run(tmp_path, kept_before="a whole boot of lines")
    assert r.returncode == 0, r.stderr
    assert (kept / "machineid" / "system.journal").read_text() == "a whole boot of lines"


def test_the_directories_of_old_installs_are_pruned_to_this_boot_and_the_newest_two(tmp_path):
    # every install gives the root a new machine id and journald caps each id's directory alone: 14 of them filled p5 in a day (2026-12-21)
    r, live, kept, calls = run(tmp_path, old_ids=["a", "b", "c", "d", "e"], machine_id="machineid")
    assert r.returncode == 0, r.stderr
    assert sorted(p.name for p in kept.iterdir()) == ["d", "e", "machineid"]
    assert (kept / "e" / "system.journal").read_text() == "boot e"


def test_without_a_machine_id_nothing_is_pruned(tmp_path):
    r, live, kept, calls = run(tmp_path, old_ids=["a", "b", "c", "d"])
    assert r.returncode == 0, r.stderr
    assert sorted(p.name for p in kept.iterdir()) == ["a", "b", "c", "d", "machineid"]


def test_a_second_run_changes_nothing(tmp_path):
    r, live, kept, calls = run(tmp_path, mounted=True)
    assert r.returncode == 0, r.stderr
    assert not any(c.startswith(("mount ", "journalctl")) for c in calls), calls


def test_the_unit_runs_after_p5_and_before_the_journal_is_flushed():
    t = (UNITS / "freestar-journal.service").read_text()
    assert "Requires=home-pi.mount" in t and "After=home-pi.mount" in t
    assert "Before=systemd-journal-flush.service" in t
    assert "Type=oneshot" in t and "RemainAfterExit=yes" in t
    assert "ExecStart=/usr/lib/freestar/persist-journal.sh" in t
    assert "WantedBy=sysinit.target" in t


def test_the_journal_has_a_size_cap_and_is_persistent():
    t = JOURNALD.read_text()
    assert "Storage=persistent" in t and "SystemMaxUse=" in t


def test_the_image_enables_it():
    assert "freestar-journal.service" in (UNITS.parent.parent.parent.parent / "build.sh").read_text()
