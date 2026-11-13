from __future__ import annotations

import shutil
import subprocess
import time
from pathlib import Path
from typing import Callable

from .discover import DeviceProfile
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

    def reset(self) -> None:
        self._run("rd")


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
