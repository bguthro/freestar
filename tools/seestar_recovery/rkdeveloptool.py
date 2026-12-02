from __future__ import annotations

import os
import re
import shutil
import struct
import subprocess
import tempfile
import time
import uuid
from pathlib import Path
from typing import Callable

from .discover import DeviceProfile, Partition
from .restore import BOOTLOADER_PARTITION, RestoreAction, RestoreError
from .ssh import CommandRunner, RunResult

ROCKCHIP_VID = "2207"
GPT_READ_SECTORS = 34
_RFI_SECTORS = re.compile(r"Flash Size:\s*(\d+)\s*Sectors")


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

    def read_gpt(self) -> bytes:
        """Read the primary GPT (LBA 0..33) via `rkdeveloptool rl 0 34 <tmp>`."""
        fd, tmp = tempfile.mkstemp(prefix="seestar-gpt-", suffix=".bin")
        os.close(fd)
        try:
            r = self._run("rl", "0", str(GPT_READ_SECTORS), tmp)
            if r.returncode != 0:
                raise RestoreError(
                    f"rkdeveloptool rl 0 {GPT_READ_SECTORS} failed "
                    f"({r.returncode}): {r.stderr.decode(errors='replace').strip()}"
                )
            return Path(tmp).read_bytes()
        finally:
            Path(tmp).unlink(missing_ok=True)

    def reset(self) -> None:
        self._run("rd")

    # --- Maskrom preparation ------------------------------------------------
    # U-Boot's rockusb ("Loader") can only address the first 32 MiB of the eMMC
    # and silently returns 0xCC past it. Full-device access needs the BootROM's
    # Maskrom plus a downloaded usbplug loader (`db`). On the RV1126 both modes
    # are PID 0x110b; only the mode word printed by `ld` tells them apart.

    def device_mode(self) -> str | None:
        """Mode word of the first Rockchip device in `ld` ("Loader", "Maskrom", ...)."""
        for line in self.list_devices():
            if ROCKCHIP_VID in line.lower():
                return line.split()[-1]
        return None

    def flash_sectors(self) -> int | None:
        """Total sectors from `rfi`, or None if flash info can't be read."""
        r = self._run("rfi")
        if r.returncode != 0:
            return None
        m = _RFI_SECTORS.search(r.stdout.decode(errors="replace"))
        return int(m.group(1)) if m else None

    def _wait_mode(self, accept, timeout_s: int) -> str | None:
        deadline = time.monotonic() + timeout_s
        while True:
            mode = self.device_mode()
            if accept(mode):
                return mode
            if time.monotonic() >= deadline:
                return mode
            self._sleep(1)

    def prepare_maskrom(self, loader: Path, timeout_s: int = 60) -> int:
        """Bring the device to Maskrom with the loader running; return flash sectors.

        Loader (rockusb) -> `rd 3` -> Maskrom -> `db loader` -> `rfi` must succeed.
        Idempotent: a device already in Maskrom with a working `rfi` is left alone.
        """
        loader = Path(loader)
        if not loader.is_file():
            raise RestoreError(
                f"loader {loader} not found; build rv1126_loader_*.bin (see tools/README.md)"
            )
        mode = self._wait_mode(lambda m: m is not None, timeout_s)
        if mode is None:
            raise RestoreError(
                "no Rockchip device found; battery out, hold the reset button, "
                "plug in USB-C, keep holding ~5 s (see tools/README.md)"
            )
        if mode == "Loader":
            r = self._run("rd", "3")
            if r.returncode != 0:
                raise RestoreError(f"rkdeveloptool rd 3 (reset to Maskrom) failed ({r.returncode})")
            mode = self._wait_mode(lambda m: m == "Maskrom", timeout_s)
            if mode != "Maskrom":
                raise RestoreError(
                    f"device did not come back in Maskrom after rd 3 (mode: {mode})"
                )
        elif mode != "Maskrom":
            raise RestoreError(f"unexpected Rockchip device mode {mode!r}; expected Loader or Maskrom")
        sectors = self.flash_sectors()
        if sectors is None:
            r = self._run("db", str(loader))
            if r.returncode != 0:
                raise RestoreError(
                    f"rkdeveloptool db {loader} failed ({r.returncode}): "
                    f"{r.stderr.decode(errors='replace').strip()}"
                )
            sectors = self.flash_sectors()
            if sectors is None:
                raise RestoreError(
                    "could not read flash info (rfi) after downloading the loader; "
                    "is it the right loader for this SoC?"
                )
        return sectors


def _gpt_header(gpt: bytes, ss: int) -> int:
    """Return the header offset (LBA1), validating the signature."""
    off = ss
    if len(gpt) < off + 92 or gpt[off:off + 8] != b"EFI PART":
        raise ValueError("GPT header signature 'EFI PART' not found at LBA 1")
    return off


def gpt_total_sectors(gpt_bytes: bytes, *, sector_size: int = 512) -> int:
    """Device size in sectors: AlternateLBA + 1."""
    h = _gpt_header(gpt_bytes, sector_size)
    return struct.unpack_from("<Q", gpt_bytes, h + 32)[0] + 1


def profile_from_gpt(gpt_bytes: bytes, *, sector_size: int = 512) -> DeviceProfile:
    """Build a DeviceProfile from the raw primary GPT (read over USB).

    USB access exposes only the GPT, so fs/label/model/arch/root are unknown;
    partuuid, start and size come from the table. `dev` is synthesized as
    /dev/mmcblk0p<N> (1-based entry order).
    """
    h = _gpt_header(gpt_bytes, sector_size)
    entries_lba, n, esize = struct.unpack_from("<QII", gpt_bytes, h + 72)
    if esize < 128 or n == 0 or n > 4096:
        raise ValueError(f"implausible GPT entry table (n={n}, size={esize})")
    base = entries_lba * sector_size
    parts: list[Partition] = []
    for i in range(n):
        o = base + i * esize
        if o + esize > len(gpt_bytes):
            raise ValueError("GPT truncated: partition entry table extends past data")
        ent = gpt_bytes[o:o + esize]
        if not any(ent[:16]):
            continue
        first, last = struct.unpack_from("<QQ", ent, 32)
        if last < first:
            raise ValueError(f"GPT entry {i + 1} has LastLBA < FirstLBA")
        name = ent[56:128].decode("utf-16-le", errors="replace").split("\x00", 1)[0]
        parts.append(
            Partition(
                index=i + 1,
                dev=f"/dev/mmcblk0p{i + 1}",
                label="",
                partlabel=name,
                partuuid=str(uuid.UUID(bytes_le=bytes(ent[16:32]))),
                fstype="",
                size_bytes=(last - first + 1) * sector_size,
                start_sector=first,
            )
        )
    if not parts:
        raise ValueError("no used partition entries in GPT")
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
    loader: Path,
    allow_bootloader: bool = False,
) -> None:
    """Write each action's image by start sector, in Maskrom with `loader` running.

    Every action is validated before the device is touched; the device is then
    brought to Maskrom (`prepare_maskrom`) and nothing is written to a range past
    the end of the flash it reports.
    """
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
    sectors = tool.prepare_maskrom(loader)
    for a in actions:
        p = parts[a.name]
        if p.start_sector + p.size_bytes // profile.sector_size > sectors:
            raise RestoreError(
                f"{a.name}: partition ends beyond the device's reported flash "
                f"({sectors} sectors); refusing to write"
            )
    for a in actions:
        tool.write_partition(parts[a.name].start_sector, a.image_path)


def profile_via_maskrom(tool: RockusbTool, loader: Path) -> DeviceProfile:
    """Prepare Maskrom, read the primary GPT and build a profile from it.

    Refuses if the GPT's device size disagrees with the flash size `rfi`
    reports (a sign of the wrong mode/device or a bad read).
    """
    sectors = tool.prepare_maskrom(loader)
    gpt = tool.read_gpt()
    total = gpt_total_sectors(gpt)
    if total != sectors:
        raise RestoreError(
            f"partition table says {total} sectors but the device reports {sectors}; "
            "refusing to continue"
        )
    return profile_from_gpt(gpt)
