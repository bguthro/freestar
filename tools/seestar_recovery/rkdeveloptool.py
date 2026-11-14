from __future__ import annotations

import re
import shutil
import subprocess
import time
from pathlib import Path
from typing import Callable

from .discover import DeviceProfile, Partition
from .restore import BOOTLOADER_PARTITION, RestoreAction, RestoreError
from .ssh import CommandRunner, RunResult

ROCKCHIP_VID = "2207"


def _default_exec(argv: list[str]) -> RunResult:
    p = subprocess.run(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    return RunResult(p.returncode, p.stdout or b"", p.stderr or b"")


class RockusbTool:
    """Thin wrapper over the host `rkdeveloptool` binary.

    `executor`, `which` and `sleep` are injectable seams so tests never shell out.
    """

    def __init__(
        self,
        tool_path: str = "rkdeveloptool",
        *,
        executor: Callable[[list[str]], RunResult] = _default_exec,
        which: Callable[[str], str | None] = shutil.which,
        sleep: Callable[[float], None] = time.sleep,
    ):
        self.tool_path = tool_path
        self._exec = executor
        self._which = which
        self._sleep = sleep

    def is_available(self) -> bool:
        return self._which(self.tool_path) is not None

    def _run(self, *args: str) -> RunResult:
        return self._exec([self.tool_path, *args])

    def list_devices(self) -> list[str]:
        r = self._run("ld")
        if r.returncode != 0:
            return []
        return [
            ln.strip()
            for ln in r.stdout.decode(errors="replace").splitlines()
            if ln.strip().startswith("DevNo=")
        ]

    def enter_loader(self, runner: CommandRunner) -> None:
        # The SSH connection drops as the device reboots; a non-zero exit is expected.
        runner.run(["sudo", "reboot", "loader"])

    def wait_for_device(self, timeout_s: int = 60) -> bool:
        deadline = time.monotonic() + timeout_s
        while True:
            if any(ROCKCHIP_VID in d.lower() for d in self.list_devices()):
                return True
            if time.monotonic() >= deadline:
                return False
            self._sleep(1)

    def write_partition(self, start_sector: int, image_path: Path) -> None:
        r = self._run("wl", str(start_sector), str(image_path))
        if r.returncode != 0:
            raise RestoreError(
                f"rkdeveloptool wl {start_sector} {image_path} failed "
                f"({r.returncode}): {r.stderr.decode(errors='replace').strip()}"
            )

    def read_partition(self, start_sector: int, sector_len: int, out_path: Path) -> None:
        """Run `rkdeveloptool rl`; `sector_len` is a count of 512-byte sectors."""
        r = self._run("rl", str(start_sector), str(sector_len), str(out_path))
        if r.returncode != 0:
            raise RestoreError(
                f"rkdeveloptool rl {start_sector} {sector_len} {out_path} failed "
                f"({r.returncode}): {r.stderr.decode(errors='replace').strip()}"
            )

    def print_partition(self) -> str:
        """Run `rkdeveloptool ppt` and return the GPT listing."""
        r = self._run("ppt")
        if r.returncode != 0:
            raise RestoreError(
                f"rkdeveloptool ppt failed ({r.returncode}): "
                f"{r.stderr.decode(errors='replace').strip()}"
            )
        return r.stdout.decode(errors="replace")

    def reset(self) -> None:
        self._run("rd")


# `NO  LBA  Size  Name` rows; banner/header lines never match (hex 0x fields required).
_PPT_ROW = re.compile(
    r"^\s*(\d+)\s+0x([0-9a-fA-F]+)\s+0x([0-9a-fA-F]+)\s+(\S+)\s*$"
)


def profile_from_ppt(ppt_text: str, *, sector_size: int = 512) -> DeviceProfile:
    """Build a DeviceProfile from `rkdeveloptool ppt` output (loader mode).

    Loader mode exposes only the GPT, so fs/label/model/root info is unknown.
    ASSUMPTION: `dev` is synthesized as /dev/mmcblk0p<NO+1> (GPT entry NO is
    0-based; Linux partition numbers are 1-based on the eMMC).
    """
    parts: list[Partition] = []
    for line in ppt_text.splitlines():
        m = _PPT_ROW.match(line)
        if not m:
            continue
        no = int(m.group(1))
        parts.append(
            Partition(
                index=no + 1,
                dev=f"/dev/mmcblk0p{no + 1}",
                label="",
                partlabel=m.group(4),
                partuuid="",
                fstype="",
                size_bytes=int(m.group(3), 16) * sector_size,
                start_sector=int(m.group(2), 16),
            )
        )
    if not parts:
        raise ValueError("no partition rows found in rkdeveloptool ppt output")
    parts.sort(key=lambda p: p.index)
    return DeviceProfile(
        model="",
        arch="",
        emmc_dev="/dev/mmcblk0",
        root_dev="",
        root_is_ro=None,
        first_part_start_sector=min(p.start_sector for p in parts),
        sector_size=sector_size,
        partitions=parts,
    )


def restore_via_rockusb(
    tool: RockusbTool,
    actions: list[RestoreAction],
    profile: DeviceProfile,
    bundle_dir: Path,
    *,
    allow_bootloader: bool = False,
) -> None:
    """Write each action's image by start sector while the device is in loader mode."""
    if not tool.is_available():
        raise RestoreError(
            "rkdeveloptool not found; build/install it (see tools/README.md)"
        )
    parts = {p.partlabel: p for p in profile.partitions}
    for a in actions:  # validate everything before the first write
        if a.name not in parts:
            raise RestoreError(f"{a.name}: no such partition in device profile")
        if a.name == BOOTLOADER_PARTITION and not allow_bootloader:
            raise RestoreError(
                f"{a.name}: refusing to write bootloader without allow_bootloader "
                "(stock U-Boot is the USB-C recovery lifeline)"
            )
        if not a.image_path.is_file():
            raise RestoreError(f"{a.name}: image file {a.image_path} missing")
        size = a.image_path.stat().st_size
        if size > parts[a.name].size_bytes:
            raise RestoreError(
                f"{a.name}: image file ({size} bytes) is larger than partition "
                f"{parts[a.name].dev} ({parts[a.name].size_bytes} bytes)"
            )
    if not tool.wait_for_device():
        raise RestoreError(
            "no device in loader mode; run `sudo reboot loader` over SSH or "
            "hold the recovery button and connect USB-C"
        )
    for a in actions:
        tool.write_partition(parts[a.name].start_sector, a.image_path)
