# SPDX-License-Identifier: GPL-3.0-or-later
# Written from docs/specs/drivers/pwrled_gpio.md, freestar commit 460123a.
"""device/lib.sh's imager helpers with a fake pgrep, sleep and /proc: a zombie
zwoair_imager never counts as the running imager."""
import os
import subprocess
from pathlib import Path

LIB = Path(__file__).resolve().parent.parent / "validation" / "drivers" / "device" / "lib.sh"


def run(tmp_path, script, pids, states):
    bin_ = tmp_path / "bin"
    bin_.mkdir()
    (bin_ / "pgrep").write_text("#!/bin/sh\n[ \"$1 $2\" = '-x zwoair_imager' ] && printf '%s\\n' " +
                                " ".join(pids) + "\n")
    (bin_ / "sleep").write_text("#!/bin/sh\n")
    for f in ("pgrep", "sleep"):
        os.chmod(bin_ / f, 0o755)
    proc = tmp_path / "proc"
    for pid, st in states.items():
        (proc / pid).mkdir(parents=True)
        (proc / pid / "stat").write_text("%s (zwoair_imager) %s 962 %s 962 0 -1\n" % (pid, st, pid))
    env = dict(os.environ, PATH="%s:%s" % (bin_, os.environ["PATH"]), PROC=str(proc))
    r = subprocess.run(["sh", "-c", '. "%s"; %s' % (LIB, script)], env=env, capture_output=True, text=True)
    return r.stdout


def test_imager_pids_skips_zombies(tmp_path):
    assert run(tmp_path, "imager_pids", ["100", "200"], {"100": "Z", "200": "S"}).split() == ["200"]


def test_resume_reports_the_live_imager_not_the_zombie(tmp_path):
    out = run(tmp_path, "daemon=; resume", ["100", "200"], {"100": "Z", "200": "S"})
    assert out.strip() == "daemon resumed; imager pid=200"


def test_resume_reports_none_when_only_a_zombie(tmp_path):
    out = run(tmp_path, "daemon=; resume", ["100"], {"100": "Z"})
    assert out.strip() == "daemon resumed; imager pid=none"
