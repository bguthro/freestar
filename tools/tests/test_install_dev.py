# SPDX-License-Identifier: GPL-3.0-or-later
"""os/dev/install-remote.sh, the on-scope half of the P2 development install
(Task 5): a root image into p6:/freestar, and optionally our boot.img to p3.
Run locally with $R as the scope's / and fake mount/df/blockdev/sync."""
import hashlib
import os
import subprocess
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parent.parent.parent / "os" / "dev" / "install-remote.sh"
MiB = 1024 * 1024


def setup(tmp_path, avail, p3_name="boot", p3_size=64 * MiB):
    r = tmp_path / "scope"
    (r / "sys" / "class" / "block" / "mmcblk0p3").mkdir(parents=True)
    (r / "sys" / "class" / "block" / "mmcblk0p3" / "uevent").write_text(
        f"DEVNAME=mmcblk0p3\nPARTNAME={p3_name}\n")
    (r / "dev").mkdir()
    (r / "dev" / "mmcblk0p3").write_bytes(b"\0" * 4096)
    bin_ = tmp_path / "bin"
    bin_.mkdir()
    calls = tmp_path / "calls"
    fakes = {
        "mount": f'echo "mount $*" >> {calls}\ncase " $FAKE_FAIL " in *" remount-rw "*) case "$*" in *rw*) exit 1;; esac;; esac\n',
        "df": f'echo Avail; echo {avail}\n',
        "blockdev": f'echo {p3_size}\n',
        "sync": f'echo sync >> {calls}\n',
    }
    for n, b in fakes.items():
        (bin_ / n).write_text("#!/bin/sh\n" + b)
        os.chmod(bin_ / n, 0o755)
    env = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", R=str(r), FAKE_FAIL="")
    return r, env, calls


def run(env, args, data):
    return subprocess.run(["sh", str(SCRIPT), *args], input=data, env=env, capture_output=True)


def test_root_install(tmp_path):
    data = b"squashfs" * 1000
    r, env, calls = setup(tmp_path, avail=1000 * MiB)
    p = run(env, ["root", "v1", hashlib.sha256(data).hexdigest(), str(len(data))], data)
    assert p.returncode == 0, p.stderr
    assert (r / "freestar" / "roots" / "v1.sqfs").read_bytes() == data
    assert (r / "freestar" / "current").read_text() == "v1\n"
    # P3: each release makes its own overlays/<v>; P2's overlay/ is not made.
    assert not (r / "freestar" / "overlay").exists()
    c = calls.read_text().splitlines()
    assert c[0] == f"mount -o remount,rw {r}/" and c[-1] == f"mount -o remount,ro {r}/"
    # Nothing outside /freestar was written.
    assert sorted(p.name for p in r.iterdir()) == ["dev", "freestar", "sys"]


def test_root_install_clears_the_try_counter(tmp_path):
    """A new release starts at zero tries, as `freestar install` does: on
    2026-12-06 0.3.0 inherited the unconfirmed attempt of the release before
    it and booted as "try 2" (a third unconfirmed boot rolls back)."""
    data = b"squashfs" * 1000
    r, env, calls = setup(tmp_path, avail=1000 * MiB)
    (r / "freestar").mkdir()
    (r / "freestar" / "tries").write_text("1\n")
    p = run(env, ["root", "v2", hashlib.sha256(data).hexdigest(), str(len(data))], data)
    assert p.returncode == 0, p.stderr
    assert (r / "freestar" / "current").read_text() == "v2\n"
    assert not (r / "freestar" / "tries").exists()


def test_root_refuses_without_space(tmp_path):
    data = b"x" * 1000
    r, env, calls = setup(tmp_path, avail=100 * MiB)
    p = run(env, ["root", "v1", hashlib.sha256(data).hexdigest(), str(200 * MiB)], data)
    assert p.returncode != 0 and b"space" in p.stderr
    assert not calls.exists() or "remount,rw" not in calls.read_text()


def test_root_bad_hash_keeps_current_and_remounts_ro(tmp_path):
    data = b"x" * 1000
    r, env, calls = setup(tmp_path, avail=1000 * MiB)
    (r / "freestar").mkdir()
    (r / "freestar" / "current").write_text("v0\n")
    p = run(env, ["root", "v1", "0" * 64, str(len(data))], data)
    assert p.returncode != 0
    assert (r / "freestar" / "current").read_text() == "v0\n"
    assert not (r / "freestar" / "roots" / "v1.sqfs").exists()
    assert calls.read_text().splitlines()[-1] == f"mount -o remount,ro {r}/"


def test_boot_flash_reads_back(tmp_path):
    data = os.urandom(8192)
    r, env, calls = setup(tmp_path, avail=0, p3_size=64 * MiB)
    p = run(env, ["boot", hashlib.sha256(data).hexdigest(), str(len(data))], data)
    assert p.returncode == 0, p.stderr
    assert (r / "dev" / "mmcblk0p3").read_bytes()[:8192] == data
    assert b"read back OK" in p.stdout


@pytest.mark.parametrize("kw", [dict(p3_name="rootfs"), dict(p3_size=4096)])
def test_boot_refuses_wrong_partition_or_size(tmp_path, kw):
    data = os.urandom(8192)
    r, env, _ = setup(tmp_path, avail=0, **kw)
    p = run(env, ["boot", hashlib.sha256(data).hexdigest(), str(len(data))], data)
    assert p.returncode != 0
    assert (r / "dev" / "mmcblk0p3").read_bytes() == b"\0" * 4096


def test_only_p3_is_ever_named():
    t = SCRIPT.read_text()
    devs = {w for w in t.replace('"', " ").split() if "mmcblk0" in w}
    assert all("mmcblk0p3" in d for d in devs), devs
