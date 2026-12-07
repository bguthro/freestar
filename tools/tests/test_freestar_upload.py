# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-upload: the host's client for the updater protocol (4350 JSON, 4361 raw).

Runs the real client against the real daemon (built by cargo) on loopback, with a fake
`freestar` and `systemctl` so nothing is installed and nothing reboots."""
import os
import socket
import subprocess
import sys
import time
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from test_updater_conformance import Daemon, binary  # noqa: E402,F401  (binary is a fixture)

REPO = HERE.parent.parent
CLIENT = REPO / "os" / "update" / "freestar-upload"

def run(d, pkg, *extra, timeout=60):
    return subprocess.run(
        [sys.executable, "-I", str(CLIENT), "127.0.0.1", str(pkg),
         "--port", str(d.cp), "--upload-port", str(d.up), *extra],
        capture_output=True, text=True, timeout=timeout)


def reboot_called(tmp, wait=10):
    deadline = time.time() + wait
    while time.time() < deadline:
        f = tmp / "calls"
        if f.exists() and any(l.split() == ["reboot"] for l in f.read_text().splitlines()):
            return True
        time.sleep(0.05)
    return False


def test_a_good_release_is_sent_installed_and_reported(binary, tmp_path):
    pkg = tmp_path / "rel.fsp"
    pkg.write_bytes(b"r" * 20000)
    d = Daemon(binary, tmp_path, "freestar Freestar release 0.3.1", 0)
    try:
        r = run(d, pkg)
        assert r.returncode == 0, r.stdout + r.stderr
        for line in ("Receive complete", "Update working copy file",
                     "Update working write disk", "Update working restart server"):
            assert line in r.stdout, r.stdout
        assert reboot_called(tmp_path)
    finally:
        d.stop()


def test_a_refused_package_exits_1_and_names_the_reason(binary, tmp_path):
    pkg = tmp_path / "zwo.bin"
    pkg.write_bytes(b"z" * 5000)
    d = Daemon(binary, tmp_path, "zwo a ZWO firmware package: not installed on a Freestar scope", 0)
    try:
        r = run(d, pkg)
        assert r.returncode == 1, r.stdout + r.stderr
        assert "Update fail" in r.stdout and "ZWO" in r.stdout, r.stdout
        assert not reboot_called(tmp_path, wait=0.5)
    finally:
        d.stop()


def test_the_client_computes_the_md5_so_a_clean_upload_never_fails_it(binary, tmp_path):
    pkg = tmp_path / "x.bin"
    pkg.write_bytes(os.urandom(70000))
    d = Daemon(binary, tmp_path, "freestar Freestar release 0.3.1", 0)
    try:
        r = run(d, pkg)
        assert "verify_fail" not in r.stdout and r.returncode == 0, r.stdout + r.stderr
    finally:
        d.stop()


def test_no_daemon_is_a_clear_error_not_a_traceback(tmp_path):
    pkg = tmp_path / "x.bin"
    pkg.write_bytes(b"x")
    s = socket.socket(); s.bind(("127.0.0.1", 0)); closed = s.getsockname()[1]; s.close()
    r = subprocess.run([sys.executable, "-I", str(CLIENT), "127.0.0.1", str(pkg),
                        "--port", str(closed), "--upload-port", str(closed)],
                       capture_output=True, text=True, timeout=30)
    assert r.returncode == 2
    assert "Traceback" not in r.stderr
    assert "4350" in r.stderr or str(closed) in r.stderr, r.stderr


def test_a_missing_file_is_a_clear_error(tmp_path):
    r = subprocess.run([sys.executable, "-I", str(CLIENT), "127.0.0.1", str(tmp_path / "nope")],
                       capture_output=True, text=True, timeout=30)
    assert r.returncode == 2 and "Traceback" not in r.stderr and "nope" in r.stderr


def test_a_daemon_that_never_answers_times_out(tmp_path):
    """A listener that accepts and says nothing: the client gives up (exit 2), it does not hang."""
    pkg = tmp_path / "x.bin"
    pkg.write_bytes(b"x")
    srv = socket.socket(); srv.bind(("127.0.0.1", 0)); srv.listen(4)
    port = srv.getsockname()[1]
    try:
        r = subprocess.run([sys.executable, "-I", str(CLIENT), "127.0.0.1", str(pkg),
                            "--port", str(port), "--upload-port", str(port), "--timeout", "1"],
                           capture_output=True, text=True, timeout=30)
        assert r.returncode == 2 and "Traceback" not in r.stderr, r.stderr
    finally:
        srv.close()
