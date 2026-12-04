import hashlib
import re
from dataclasses import replace

import pytest

from freestar_recovery.backup import BackupError, run_backup
from freestar_recovery.discover import discover_device
from freestar_recovery.ssh import RunResult
from test_discover import FakeRunner, s50_runner

TOTAL_SECTORS = 61079552 * 2


class BackupFake(FakeRunner):
    """Serves deterministic bytes per dd command and matching sha256sum output.

    ``absent`` names device-file source paths that do not exist on the device:
    their ``test -e`` probe and any capture attempt return non-zero (the latter
    writing an empty file first, as the real runner streams stdout to binary_out).
    """

    def __init__(self, absent=()):
        super().__init__()
        self.absent = list(absent)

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
        absent = any(p in cmd for p in self.absent)
        if "test -e" in cmd:  # device-file existence probe
            return RunResult(1 if absent else 0, b"", b"")
        if binary_out is not None:  # cat / tar device-file capture
            if absent:
                binary_out.write_bytes(b"")
                return RunResult(1, b"", b"No such file or directory\n")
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
    assert len(m.partitions) == 6
    assert "seestar" not in [p.name for p in m.partitions]
    assert "swap" not in [p.name for p in m.partitions]  # volatile, never imaged
    assert not any("dd if=/dev/mmcblk0p7 " in c for c in cmds)  # no read of swap dev
    assert m.preamble.name == "preamble" and m.backup_gpt.name == "backup_gpt"
    assert len(m.device_files) == 3
    for im in [*m.partitions, m.preamble, m.backup_gpt]:
        assert im.sha256
        assert (tmp_path / im.filename).is_file()
    assert (tmp_path / "rootfs.img").is_file()


def test_backup_skips_missing_device_file(tmp_path, capsys):
    # A device-unique file that is absent on this unit (e.g. ASIAIR files on an
    # S50) must be skipped, not abort the whole backup after imaging everything.
    runner = BackupFake(absent=["/home/pi/.ZWO/zwoair_license"])
    m = run_backup(runner, _profile(), tmp_path)
    assert len(m.partitions) == 6  # all imaged partitions still present (swap excluded)
    assert "device/zwoair_license" not in m.device_files
    assert len(m.device_files) == 2  # the two present files captured
    assert not (tmp_path / "device" / "zwoair_license").exists()  # no empty stub left
    assert "zwoair_license" in capsys.readouterr().err  # warned about the skip


def test_backup_fatal_when_present_device_file_unreadable(tmp_path):
    # Present but uncapturable (permissions/IO) is a real failure, still fatal.
    class Unreadable(BackupFake):
        def run(self, argv, *, capture=True, binary_out=None):
            cmd = " ".join(argv)
            if "cat /home/pi/.ZWO/zwoair_license" in cmd and binary_out is not None:
                self.calls.append(list(argv))
                binary_out.write_bytes(b"")
                return RunResult(1, b"", b"Permission denied\n")
            return super().run(argv, capture=capture, binary_out=binary_out)

    with pytest.raises(BackupError, match="zwoair_license"):
        run_backup(Unreadable(), _profile(), tmp_path)


def test_backup_include_data(tmp_path):
    m = run_backup(BackupFake(), _profile(), tmp_path, include_data=True)
    names = [p.name for p in m.partitions]
    assert len(m.partitions) == 7  # 6 system + exFAT data, still no swap
    assert "seestar" in names
    assert "swap" not in names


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
    # 6 partitions (swap excluded) + preamble + backup_gpt, each read once, tee'd to sha256sum
    assert len(dds) == 8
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


# ---- USB loader-mode backup ----
from pathlib import Path as _Path

from freestar_recovery.backup import run_backup_usb
from freestar_recovery.rkdeveloptool import profile_from_gpt

_GPT = (_Path(__file__).parent / "fixtures" / "gpt_s50.img").read_bytes()
_TOTAL = 122159104


_LOADER = _Path("/loaders/rv1126_loader.bin")


class FakeRockusb:
    def __init__(self, gpt_sig=False, short=None, sectors=_TOTAL):
        self.reads = []
        self.events = []
        self.gpt_sig = gpt_sig
        self.short = short
        self.sectors = sectors

    def prepare_maskrom(self, loader, timeout_s=60):
        self.events.append(("prepare", loader))
        return self.sectors

    def read_gpt(self):
        return _GPT

    def read_partition(self, start_sector, sector_len, out_path):
        self.reads.append((start_sector, sector_len, out_path.name))
        self.events.append(("rl", out_path.name))
        with open(out_path, "wb") as f:  # sparse stub: real sizes are GBs
            f.truncate((sector_len - 1 if out_path.stem == self.short else sector_len) * 512)
            if self.gpt_sig and out_path.stem == "backup_gpt":
                f.seek((sector_len - 1) * 512)
                f.write(b"EFI PART")


@pytest.fixture(autouse=True)
def _cheap_sha(monkeypatch):
    import freestar_recovery.backup as b

    orig = b._sha256_file
    monkeypatch.setattr(
        b, "_sha256_file",
        lambda p: orig(p) if p.stat().st_size < 1 << 24 else "ab" * 32,
    )


def test_usb_backup_plan(tmp_path):
    tool = FakeRockusb()
    m = run_backup_usb(tool, tmp_path, loader=_LOADER)
    prof = profile_from_gpt(_GPT)
    by_name = {n[:-4]: (s, l) for s, l, n in tool.reads}
    for p in prof.partitions:
        if p.partlabel in ("seestar", "swap"):
            continue
        assert by_name[p.partlabel] == (p.start_sector, p.size_bytes // 512)
    assert len([n for n in by_name if n not in ("preamble", "backup_gpt")]) == 6
    assert "seestar" not in by_name
    assert "swap" not in by_name  # volatile, never imaged in loader mode either
    swap = next(p for p in prof.partitions if p.partlabel == "swap")
    assert not any(s == swap.start_sector for s, _, _ in tool.reads)  # no rl of swap sectors
    assert by_name["preamble"] == (0, prof.first_part_start_sector) == (0, 16384)
    total = _TOTAL
    assert total - 33 == 122159071
    assert by_name["backup_gpt"] == (total - 33, 33)
    assert m.acquisition == "usb-loader"
    assert m.device_files == []
    imgs = [m.preamble, m.backup_gpt, *m.partitions]
    assert all(len(i.sha256) == 64 for i in imgs)
    assert m.backup_gpt.start_sector == total - 33
    assert all((tmp_path / i.filename).stat().st_size == i.size_bytes for i in imgs)


def test_usb_backup_include_data(tmp_path):
    tool = FakeRockusb()
    m = run_backup_usb(tool, tmp_path, loader=_LOADER, include_data=True)
    assert "seestar" in [p.name for p in m.partitions]
    assert "swap" not in [p.name for p in m.partitions]  # data added, swap still not
    assert any(n == "seestar.img" for _, _, n in tool.reads)
    assert not any(n == "swap.img" for _, _, n in tool.reads)


def test_usb_backup_gpt_signature_ok_no_warning(tmp_path, capsys):
    run_backup_usb(FakeRockusb(gpt_sig=True), tmp_path, loader=_LOADER)
    assert "WARNING" not in capsys.readouterr().err


def test_usb_backup_gpt_signature_missing_warns(tmp_path, capsys):
    m = run_backup_usb(FakeRockusb(gpt_sig=False), tmp_path, loader=_LOADER)
    assert "backup_gpt signature not found" in capsys.readouterr().err
    assert m.backup_gpt.sha256


def test_usb_backup_short_read_detected(tmp_path):
    with pytest.raises(BackupError, match="rootfs"):
        run_backup_usb(FakeRockusb(gpt_sig=True, short="rootfs"), tmp_path, loader=_LOADER)


def test_usb_backup_bad_gpt_raises_valueerror(tmp_path):
    class Bad(FakeRockusb):
        def read_gpt(self):
            return b"\0" * 17408

    with pytest.raises(ValueError):
        run_backup_usb(Bad(), tmp_path, loader=_LOADER)


def test_usb_backup_prepares_maskrom_before_any_read(tmp_path):
    tool = FakeRockusb(gpt_sig=True)
    run_backup_usb(tool, tmp_path, loader=_LOADER)
    assert tool.events[0] == ("prepare", _LOADER)
    assert sum(1 for e in tool.events if e[0] == "prepare") == 1


def test_usb_backup_refuses_when_flash_size_disagrees_with_gpt(tmp_path):
    tool = FakeRockusb(gpt_sig=True, sectors=65536)  # e.g. a 32 MiB-capped view
    with pytest.raises(BackupError, match="65536"):
        run_backup_usb(tool, tmp_path, loader=_LOADER)
    assert tool.reads == []
