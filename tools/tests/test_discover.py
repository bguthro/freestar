import subprocess
from pathlib import Path

from freestar_recovery.discover import discover_device
from freestar_recovery.ssh import RunResult, SSHRunner

FIX = Path(__file__).parent / "fixtures"


def _fx(name: str) -> RunResult:
    return RunResult(0, (FIX / name).read_bytes(), b"")


class FakeRunner:
    """Maps a command substring -> canned RunResult. Records calls."""

    def __init__(self, responses: dict[str, RunResult] | None = None):
        self.responses = responses or {}
        self.calls: list[list[str]] = []
        self.stdin_files: list = []

    def run(self, argv, *, capture=True, binary_out=None, stdin_file=None):
        self.calls.append(list(argv))
        self.stdin_files.append(stdin_file)
        cmd = " ".join(argv)
        for needle, result in self.responses.items():
            if needle in cmd:
                return result
        return RunResult(127, b"", b"no canned response")


def test_sshrunner_builds_argv(monkeypatch):
    seen = {}

    def fake_run(argv, **kw):
        seen["argv"] = argv
        return subprocess.CompletedProcess(argv, 0, b"ok", b"")

    monkeypatch.setattr(subprocess, "run", fake_run)
    r = SSHRunner("seestar.local", "bguthro").run(["cat", "/proc/cmdline"])
    assert seen["argv"][:9] == [
        "ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8",
        "bguthro@seestar.local", "--", "cat", "/proc/cmdline",
    ]
    assert r.returncode == 0 and r.stdout == b"ok"


def s50_runner() -> FakeRunner:
    responses = {
        "device-tree/model": _fx("model.txt"),
        "uname -m": _fx("uname_m.txt"),
        "cat /proc/cmdline": _fx("cmdline.txt"),
        "cat /proc/partitions": _fx("proc_partitions.txt"),
        "sudo blkid": _fx("blkid.txt"),
        "mount": _fx("mount_root.txt"),
    }
    for p in range(1, 9):
        responses[f"mmcblk0p{p}/start"] = _fx(f"sys_start_{p}.txt")
    return FakeRunner(responses)


def test_discover_parses_s50_layout():
    profile = discover_device(s50_runner())
    assert "RV1126" in profile.model
    assert profile.arch == "armv7l"
    assert profile.emmc_dev == "/dev/mmcblk0"
    assert profile.root_dev == "/dev/mmcblk0p6"
    assert profile.root_is_ro is True
    assert profile.first_part_start_sector == 16384
    assert profile.sector_size == 512
    assert len(profile.partitions) == 8
    by_label = {p.partlabel: p for p in profile.partitions}
    assert by_label["uboot"].index == 1
    assert by_label["uboot"].size_bytes == 4 * 1024 * 1024
    assert by_label["rootfs"].fstype == "ext4"
    assert by_label["rootfs"].partuuid.startswith("614e0000")
    assert by_label["rootfs"].start_sector == 1277952
    assert by_label["seestar"].fstype == "exfat"
