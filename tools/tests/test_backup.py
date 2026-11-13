import hashlib
import re
from dataclasses import replace

import pytest

from seestar_recovery.backup import BackupError, run_backup
from seestar_recovery.discover import discover_device
from seestar_recovery.ssh import RunResult
from test_discover import FakeRunner, s50_runner

TOTAL_SECTORS = 61079552 * 2


class BackupFake(FakeRunner):
    """Serves deterministic bytes per dd command and matching sha256sum output."""

    def _data(self, cmd: str) -> bytes:
        m = re.search(r"dd if=(\S+)", cmd)
        dev = m.group(1)
        if "count=" in cmd and "bs=512" in cmd:
            n = int(re.search(r"count=(\d+)", cmd).group(1)) * 512
        else:
            n = 4096
        key = re.findall(r"(?:skip|count)=\d+", cmd)
        return (dev.encode() + b"|" + " ".join(key).encode()).ljust(n, b"\0")[:n]

    def run(self, argv, *, capture=True, binary_out=None):
        self.calls.append(list(argv))
        cmd = " ".join(argv)
        if "blockdev --getsz" in cmd:
            return RunResult(0, f"{TOTAL_SECTORS}\n".encode(), b"")
        if "dd if=" in cmd and binary_out is not None:
            data = self._data(cmd)
            binary_out.write_bytes(data)
            err = f"{hashlib.sha256(data).hexdigest()}  -\n".encode() if "sha256sum" in cmd else b""
            return RunResult(0, b"", err)
        if binary_out is not None:  # cat / tar
            binary_out.write_bytes(b"devicefile:" + cmd.encode())
            return RunResult(0, b"", b"")
        return RunResult(127, b"", b"no canned response")


def _profile():
    prof = discover_device(s50_runner())
    # shrink partitions so the fake can serve full-size images cheaply
    return replace(prof, partitions=[replace(p, size_bytes=4096) for p in prof.partitions])


def test_backup_refuses_when_root_rw(tmp_path):
    profile = replace(_profile(), root_is_ro=False)
    runner = BackupFake()
    with pytest.raises(BackupError, match="root not read-only"):
        run_backup(runner, profile, tmp_path)
    assert not any("dd if=" in " ".join(c) for c in runner.calls)


def test_backup_plan_commands(tmp_path):
    runner = BackupFake()
    m = run_backup(runner, _profile(), tmp_path)
    cmds = [" ".join(c) for c in runner.calls]
    assert any("dd if=/dev/mmcblk0p6" in c and "bs=1M" in c for c in cmds)
    assert any("dd if=/dev/mmcblk0 " in c and "count=16384" in c for c in cmds)
    assert any(f"skip={TOTAL_SECTORS - 33}" in c and "count=33" in c for c in cmds)
    assert not any("mmcblk0p8" in c for c in cmds)
    assert len(m.partitions) == 7
    assert "seestar" not in [p.name for p in m.partitions]
    assert m.preamble.name == "preamble" and m.backup_gpt.name == "backup_gpt"
    assert len(m.device_files) == 3
    for im in [*m.partitions, m.preamble, m.backup_gpt]:
        assert im.sha256
        assert (tmp_path / im.filename).is_file()
    assert (tmp_path / "rootfs.img").is_file()


def test_backup_include_data(tmp_path):
    m = run_backup(BackupFake(), _profile(), tmp_path, include_data=True)
    assert len(m.partitions) == 8


def test_backup_detects_hash_mismatch(tmp_path):
    class Corrupt(BackupFake):
        def run(self, argv, *, capture=True, binary_out=None):
            r = super().run(argv, capture=capture, binary_out=binary_out)
            if binary_out is not None and "dd if=/dev/mmcblk0p6" in " ".join(argv):
                binary_out.write_bytes(b"corrupt" * 1000)
            return r

    with pytest.raises(BackupError, match="rootfs"):
        run_backup(Corrupt(), _profile(), tmp_path)


def test_backup_single_pass_read_per_region(tmp_path):
    runner = BackupFake()
    run_backup(runner, _profile(), tmp_path)
    dds = [" ".join(c) for c in runner.calls if "dd if=" in " ".join(c)]
    # 7 partitions + preamble + backup_gpt, each read exactly once, tee'd to sha256sum
    assert len(dds) == 9
    assert all("tee" in c and "sha256sum" in c for c in dds)
    assert not any(c.endswith("sha256sum") or c.split()[:2] == ["sudo", "sha256sum"] for c in dds)


def test_script_has_pipefail_and_nonzero_rc_raises(tmp_path):
    runner = BackupFake()
    run_backup(runner, _profile(), tmp_path)
    assert all("pipefail" in " ".join(c) for c in runner.calls if "dd if=" in " ".join(c))

    class Fail(BackupFake):
        def run(self, argv, *, capture=True, binary_out=None):
            r = super().run(argv, capture=capture, binary_out=binary_out)
            if "dd if=/dev/mmcblk0p6" in " ".join(argv):
                return RunResult(1, b"", r.stderr)
            return r

    with pytest.raises(BackupError, match="rootfs"):
        run_backup(Fail(), _profile(), tmp_path / "x")


def test_truncated_partition_detected_by_size(tmp_path):
    class Trunc(BackupFake):
        def _data(self, cmd):
            d = super()._data(cmd)
            return d[:100] if "dd if=/dev/mmcblk0p6" in cmd else d

    with pytest.raises(BackupError, match="size mismatch"):
        run_backup(Trunc(), _profile(), tmp_path)
