# SPDX-License-Identifier: GPL-3.0-or-later
"""The guest-mode fence (os/overlay/usr/lib/freestar/guest-fence.sh): the control ports only the master may reach (D117)."""
import os
import subprocess
from pathlib import Path

OS = Path(__file__).resolve().parent.parent.parent / "os"
SCRIPT = OS / "overlay" / "usr" / "lib" / "freestar" / "guest-fence.sh"
UNITS = OS / "overlay" / "etc" / "systemd" / "system"
PORTS = ("4030", "4040", "4400", "4701", "11111")


def run(tmp_path, allow):
    log, fake = tmp_path / "log", tmp_path / "iptables-legacy"
    # -C and -D fail, as on a table with no rule yet
    fake.write_text(f'#!/bin/sh\necho "$*" >> {log}\ncase "$*" in *" -C "*|*" -D "*) exit 1;; esac\n')
    fake.chmod(0o755)
    f = tmp_path / "guest-allow"
    if allow is not None:
        f.write_text(allow)
    env = {**os.environ, "PATH": f"{tmp_path}:{os.environ['PATH']}", "FREESTAR_GUEST_ALLOW": str(f)}
    subprocess.run(["sh", str(SCRIPT), "once"], env=env, check=True)
    return [line.removeprefix("-w 5 ") for line in log.read_text().splitlines()]


def test_with_guest_mode_on_only_the_master_reaches_the_control_ports(tmp_path):
    calls = run(tmp_path, "192.0.2.10\n")
    chain = [c for c in calls if c.split()[1] == "FS_GUEST" and c.split()[0] in ("-A", "-I")]
    assert chain == ["-A FS_GUEST -p tcp -j REJECT --reject-with tcp-reset", "-I FS_GUEST -s 192.0.2.10 -j RETURN"]
    for port in PORTS:
        assert f"-I INPUT ! -i lo -p tcp --dport {port} -j FS_GUEST" in calls


def test_with_no_master_nobody_outside_reaches_them(tmp_path):
    calls = run(tmp_path, "")
    assert not [c for c in calls if "RETURN" in c]
    assert "-I INPUT ! -i lo -p tcp --dport 4701 -j FS_GUEST" in calls


def test_with_guest_mode_off_the_fence_is_taken_down(tmp_path):
    calls = run(tmp_path, None)
    assert "-X FS_GUEST" in calls and not [c for c in calls if c.startswith(("-I", "-A", "-N"))]


def test_the_service_runs_it_as_root_and_the_front_gives_it_a_directory():
    unit = (UNITS / "freestar-guest-fence.service").read_text()
    assert "ExecStart=/usr/lib/freestar/guest-fence.sh run" in unit and "User=" not in unit
    assert "RuntimeDirectory=freestar-front\n" in (UNITS / "freestar-front.service").read_text()
    build = (OS / "build.sh").read_text()
    assert "freestar-guest-fence.service" in build.split("systemctl enable")[1].split("'")[0]
    assert os.access(SCRIPT, os.X_OK)
