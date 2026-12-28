# SPDX-License-Identifier: GPL-3.0-or-later
"""A release is confirmed only when the updater and the guider are up and have stayed up (D91): a crash loop must end in rollback."""
import os
import re
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OVERLAY = REPO / "os" / "overlay"
SCRIPT = OVERLAY / "usr" / "lib" / "freestar" / "daemons-stable.sh"
UNIT = OVERLAY / "etc" / "systemd" / "system" / "freestar-confirm.service"

# a systemctl that answers from files: `state-<unit>` for is-active, `restarts-<unit>` (one value a look) for NRestarts
FAKE = """#!/bin/sh
d=$FAKE
case "$1" in
  is-active) [ "$(cat "$d/state-$3" 2>/dev/null || echo active)" = active ] ;;
  show) f="$d/restarts-$5"; head -n 1 "$f"; [ "$(wc -l < "$f")" -gt 1 ] && { tail -n +2 "$f" > "$f.new"; mv "$f.new" "$f"; }; true ;;
esac
"""


def run(tmp_path, updater=("0", "0"), guider=("0", "0"), states=(), pending=True):
    (tmp_path / "systemctl").write_text(FAKE)
    (tmp_path / "systemctl").chmod(0o755)
    for name, looks in (("freestar-updater", updater), ("freestar-guider", guider)):
        (tmp_path / f"restarts-{name}").write_text("".join(f"{n}\n" for n in looks))
    for unit, state in states:
        (tmp_path / f"state-{unit}").write_text(state)
    if pending:
        (tmp_path / "pending").write_text("")
    env = {**os.environ, "PENDING": str(tmp_path / "pending"), "PATH": f"{tmp_path}:{os.environ['PATH']}", "FAKE": str(tmp_path), "SETTLE_S": "0"}
    return subprocess.run(["sh", str(SCRIPT)], env=env, capture_output=True, text=True, timeout=20)


def test_daemons_that_stayed_up_pass(tmp_path):
    assert run(tmp_path).returncode == 0
    # one restart early in the boot, then steady, is not a loop
    assert run(tmp_path, guider=("1", "1")).returncode == 0


def test_a_daemon_that_restarted_during_the_wait_fails(tmp_path):
    for which in ("updater", "guider"):
        r = run(tmp_path, **{which: ("0", "1")})
        assert r.returncode != 0 and which in r.stderr, r.stderr


def test_a_daemon_that_is_not_up_fails(tmp_path):
    r = run(tmp_path, states=[("freestar-guider", "activating")])
    assert r.returncode != 0 and "guider" in r.stderr, r.stderr


def test_a_release_already_confirmed_is_not_watched(tmp_path):
    # every boot runs the confirm unit, and the hand-over waits for it: only a new release pays the wait
    assert run(tmp_path, states=[("freestar-guider", "failed")], pending=False).returncode == 0


def test_confirm_runs_the_check_after_both_daemons_and_within_its_time_limit():
    t = "\n".join(l for l in UNIT.read_text().splitlines() if not l.startswith("#"))
    after = re.search(r"^After=(.*)$", t, re.M).group(1)
    assert "freestar-updater.service" in after and "freestar-guider.service" in after
    assert t.index("has-ipv4.sh") < t.index("daemons-stable.sh") < t.index("ExecStart=/usr/bin/freestar confirm")
    assert os.access(SCRIPT, os.X_OK)
    # 120 s for an address and the wait fit the unit's limit, and that the 10 minutes before the unconfirmed reboot
    wait = int(re.search(r"SETTLE_S:-(\d+)", SCRIPT.read_text()).group(1))
    assert 120 + wait < int(re.search(r"^TimeoutStartSec=(\d+)$", t, re.M).group(1)) < 600
