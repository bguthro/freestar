from __future__ import annotations

import re
from dataclasses import dataclass, field

from .ssh import CommandRunner

SECTOR_SIZE = 512  # /proc/partitions reports 1 KiB blocks; eMMC logical sector is 512


@dataclass
class Partition:
    index: int
    dev: str
    label: str
    partlabel: str
    partuuid: str
    fstype: str
    size_bytes: int
    start_sector: int


@dataclass
class DeviceProfile:
    model: str
    arch: str
    emmc_dev: str
    root_dev: str
    root_is_ro: bool
    first_part_start_sector: int
    sector_size: int
    partitions: list[Partition] = field(default_factory=list)


class DiscoveryError(RuntimeError):
    pass


def _sh(runner: CommandRunner, argv: list[str]) -> str:
    r = runner.run(argv)
    if r.returncode != 0:
        raise DiscoveryError(f"{' '.join(argv)} failed ({r.returncode}): {r.stderr.decode(errors='replace').strip()}")
    return r.stdout.decode(errors="replace")


def _parse_blkid(text: str) -> dict[str, dict[str, str]]:
    out: dict[str, dict[str, str]] = {}
    for line in text.splitlines():
        dev, _, rest = line.partition(":")
        if not dev.startswith("/dev/"):
            continue
        out[dev] = dict(re.findall(r'(\w+)="([^"]*)"', rest))
    return out


def _root_from_mount(text: str) -> tuple[str, bool]:
    for line in text.splitlines():
        m = re.match(r"(\S+) on / type \S+ \(([^)]*)\)", line)
        if m:
            return m.group(1), "ro" in m.group(2).split(",")
    raise DiscoveryError("no root mount found")


def discover_device(runner: CommandRunner) -> DeviceProfile:
    model = _sh(runner, ["cat", "/proc/device-tree/model"]).replace("\x00", "").strip()
    arch = _sh(runner, ["uname", "-m"]).strip()
    cmdline = _sh(runner, ["cat", "/proc/cmdline"])
    parts_txt = _sh(runner, ["cat", "/proc/partitions"])
    blk = _parse_blkid(_sh(runner, ["sudo", "blkid"]))
    root_dev, root_ro = _root_from_mount(_sh(runner, ["mount"]))

    if not root_dev.startswith("/dev/mmcblk"):
        # e.g. "/dev/root": resolve via root=PARTUUID= on the kernel cmdline
        m = re.search(r"root=PARTUUID=(\S+)", cmdline)
        prefix = m.group(1).lower() if m else None
        match = [d for d, a in blk.items() if prefix and a.get("PARTUUID", "").lower().startswith(prefix)]
        if len(match) != 1:
            raise DiscoveryError(f"cannot resolve root device from {root_dev!r}")
        root_dev = match[0]

    sizes: dict[str, int] = {}
    for line in parts_txt.splitlines()[1:]:
        f = line.split()
        if len(f) == 4 and f[2].isdigit():
            sizes[f[3]] = int(f[2]) * 1024

    emmc = re.match(r"(/dev/mmcblk\d+)p\d+$", root_dev)
    if not emmc:
        raise DiscoveryError(f"root device {root_dev!r} is not an eMMC partition")
    emmc_dev = emmc.group(1)
    emmc_name = emmc_dev.removeprefix("/dev/")

    partitions: list[Partition] = []
    for name, size in sizes.items():
        m = re.fullmatch(re.escape(emmc_name) + r"p(\d+)", name)
        if not m:
            continue
        idx = int(m.group(1))
        dev = f"/dev/{name}"
        start = int(_sh(runner, ["cat", f"/sys/class/block/{name}/start"]).strip())
        a = blk.get(dev, {})
        partitions.append(
            Partition(
                index=idx,
                dev=dev,
                label=a.get("LABEL", ""),
                partlabel=a.get("PARTLABEL", ""),
                partuuid=a.get("PARTUUID", ""),
                fstype=a.get("TYPE", ""),
                size_bytes=size,
                start_sector=start,
            )
        )
    if not partitions:
        raise DiscoveryError(f"no partitions found on {emmc_dev}")
    partitions.sort(key=lambda p: p.index)

    return DeviceProfile(
        model=model,
        arch=arch,
        emmc_dev=emmc_dev,
        root_dev=root_dev,
        root_is_ro=root_ro,
        first_part_start_sector=min(p.start_sector for p in partitions),
        sector_size=SECTOR_SIZE,
        partitions=partitions,
    )
