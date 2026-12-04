from __future__ import annotations

import hashlib

import re
import shlex
import sys
from datetime import datetime, timezone
from pathlib import Path

from .compress import compress_image
from .discover import DeviceProfile
from .manifest import (
    DATA_PARTITION_LABEL,
    BackupManifest,
    PartitionImage,
    _sha256_file,
    system_partition_names,
)
from .rkdeveloptool import gpt_total_sectors, profile_from_gpt
from .ssh import CommandRunner

TOOL_VERSION = "0.1.0"
GPT_BACKUP_SECTORS = 33
DEVICE_DIR = "device"
# (remote source path to probe, capture argv, local filename under out_dir/device/)
# These are convenience extracts of per-unit files that already live inside the
# imaged partitions (/boot is on rootfs, /home/pi is on the pi partition), and
# they vary by product/firmware (the ASIAIR files are absent on a stock S50), so
# a missing source is skipped with a warning rather than aborting the backup.
DEVICE_FILES = [
    # Per-unit ZWO license (JSON); lives under /home/pi/.ZWO on the S50 (p5/pi).
    ("/home/pi/.ZWO/zwoair_license", ["sudo", "cat", "/home/pi/.ZWO/zwoair_license"], "zwoair_license"),
    ("/boot/ASIAIR_Config.txt", ["sudo", "cat", "/boot/ASIAIR_Config.txt"], "ASIAIR_Config.txt"),
    ("/home/pi/.config", ["sudo", "tar", "-C", "/home/pi", "-cf", "-", ".config"], "home_pi_config.tar"),
]


class BackupError(RuntimeError):
    pass


def _dd_args(dev: str, sector_size: int, skip: int | None, count: int | None) -> list[str]:
    if count is None:
        return ["dd", f"if={dev}", "bs=1M"]
    args = ["dd", f"if={dev}", f"bs={sector_size}"]
    if skip:
        args.append(f"skip={skip}")
    args.append(f"count={count}")
    return args


def _image(
    runner: CommandRunner,
    out_dir: Path,
    name: str,
    dev: str,
    *,
    sector_size: int,
    partuuid: str = "",
    start_sector: int = 0,
    skip: int | None = None,
    count: int | None = None,
    expected_size: int | None = None,
) -> PartitionImage:
    dd = _dd_args(dev, sector_size, skip, count)
    filename = f"{name}.img"
    dest = out_dir / filename

    # Single device read: dd output goes to stdout (host file) and, via tee, to
    # sha256sum whose digest is emitted on stderr. The hash covers exactly the
    # bytes transferred, so live/rw partitions cannot cause false mismatches.
    script = "set -o pipefail; " + " ".join(dd) + " 2>/dev/null | tee >(sha256sum 1>&2)"
    r = runner.run(["sudo", "bash", "-c", shlex.quote(script)], binary_out=dest)
    if r.returncode != 0:
        raise BackupError(f"{name}: dd failed ({r.returncode}): {r.stderr.decode(errors='replace').strip()}")
    m = re.search(rb"\b([0-9a-fA-F]{64})\b", r.stderr)
    if not m:
        raise BackupError(f"{name}: no on-device sha256 digest received")
    device_sha = m.group(1).decode().lower()

    size = dest.stat().st_size
    if count is not None and size != count * sector_size:
        raise BackupError(f"{name}: short read ({size} bytes, expected {count * sector_size})")
    if expected_size is not None and size != expected_size:
        raise BackupError(f"{name}: size mismatch ({size} bytes, expected {expected_size})")
    host_sha = _sha256_file(dest)
    if host_sha != device_sha:
        raise BackupError(f"{name}: sha256 mismatch (device {device_sha}, host {host_sha})")
    return PartitionImage(
        name=name,
        source_dev=dev,
        filename=filename,
        size_bytes=size,
        sha256=host_sha,
        partuuid=partuuid,
        start_sector=start_sector,
    )


def read_unit_id(runner: CommandRunner, emmc_dev: str = "/dev/mmcblk0") -> str | None:
    """sha256 of the eMMC's CID, read from sysfs over SSH (world-readable), or
    None if it can't be read. Only the hash is ever stored."""
    blk = emmc_dev.rsplit("/", 1)[-1]
    r = runner.run(["cat", f"/sys/block/{blk}/device/cid"])
    cid = r.stdout.strip() if r.returncode == 0 else b""
    return hashlib.sha256(cid).hexdigest() if cid else None


def run_backup(
    runner: CommandRunner, profile: DeviceProfile, out_dir: Path, *, include_data: bool = False,
    compress: bool = False,
) -> BackupManifest:
    """SSH backup. With compress, each image is zstd-compressed (and round-trip
    checked) right after it is read and verified, so the bundle never holds
    more than one raw image at a time."""
    if not profile.root_is_ro:
        raise BackupError("root not read-only; refusing inconsistent backup")
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    ss = profile.sector_size

    names = system_partition_names(profile)
    if include_data:
        # add the exFAT data partition, but never swap (volatile, never imaged)
        names = names + [
            p.partlabel for p in profile.partitions
            if p.partlabel.lower() == DATA_PARTITION_LABEL
        ]
    wanted = [p for p in profile.partitions if p.partlabel in names]

    sz = runner.run(["sudo", "blockdev", "--getsz", profile.emmc_dev])
    try:
        total_sectors = int(sz.stdout.strip())
    except ValueError:
        raise BackupError(f"cannot determine size of {profile.emmc_dev}") from None
    if sz.returncode != 0 or total_sectors <= GPT_BACKUP_SECTORS:
        raise BackupError(f"cannot determine size of {profile.emmc_dev}")

    done = (lambda im: compress_image(out_dir, im)) if compress else (lambda im: im)
    preamble = done(_image(
        runner, out_dir, "preamble", profile.emmc_dev,
        sector_size=ss, count=profile.first_part_start_sector,
    ))
    backup_gpt = done(_image(
        runner, out_dir, "backup_gpt", profile.emmc_dev,
        sector_size=ss, skip=total_sectors - GPT_BACKUP_SECTORS, count=GPT_BACKUP_SECTORS,
        start_sector=total_sectors - GPT_BACKUP_SECTORS,
    ))
    images = [
        done(_image(
            runner, out_dir, p.partlabel, p.dev,
            sector_size=ss, partuuid=p.partuuid, start_sector=p.start_sector,
            expected_size=p.size_bytes,
        ))
        for p in wanted
    ]

    dev_dir = out_dir / DEVICE_DIR
    dev_dir.mkdir(exist_ok=True)
    device_files: list[str] = []
    for src, argv, fname in DEVICE_FILES:
        if runner.run(["sudo", "test", "-e", src]).returncode != 0:
            print(
                f"WARNING: device file {src} not present on this unit; skipping "
                "(its bytes, if any, are already inside the imaged partitions)",
                file=sys.stderr,
            )
            continue
        r = runner.run(argv, binary_out=dev_dir / fname)
        if r.returncode != 0:
            raise BackupError(f"{fname}: capture failed ({r.returncode}): {r.stderr.decode(errors='replace').strip()}")
        device_files.append(f"{DEVICE_DIR}/{fname}")

    unit_id = read_unit_id(runner, profile.emmc_dev)
    if unit_id is None:
        print("WARNING: could not read the eMMC ID; the backup won't record which "
              "scope it came from", file=sys.stderr)
    return BackupManifest(
        tool_version=TOOL_VERSION,
        created_at=datetime.now(timezone.utc).isoformat(timespec="seconds"),
        model=profile.model,
        arch=profile.arch,
        sector_size=ss,
        preamble=preamble,
        backup_gpt=backup_gpt,
        partitions=images,
        device_files=device_files,
        unit_id=unit_id,
    )


def _image_usb(
    tool,
    out_dir: Path,
    name: str,
    *,
    start_sector: int,
    sector_len: int,
    sector_size: int,
    source_dev: str = "",
    partuuid: str = "",
) -> PartitionImage:
    filename = f"{name}.img"
    dest = out_dir / filename
    tool.read_partition(start_sector, sector_len, dest)
    expected = sector_len * sector_size
    size = dest.stat().st_size if dest.exists() else -1
    if size != expected:
        raise BackupError(f"{name}: size mismatch ({size} bytes, expected {expected})")
    return PartitionImage(
        name=name,
        source_dev=source_dev,
        filename=filename,
        size_bytes=size,
        sha256=_sha256_file(dest),
        partuuid=partuuid,
        start_sector=start_sector,
    )


def run_backup_usb(
    tool,
    out_dir: Path,
    *,
    loader: Path,
    profile: DeviceProfile | None = None,
    include_data: bool = False,
    compress: bool = False,
) -> BackupManifest:
    """Read-only USB backup in Maskrom (`loader` downloaded); same bundle format as run_backup."""
    done = (lambda im: compress_image(out_dir, im)) if compress else (lambda im: im)
    flash_sectors = tool.prepare_maskrom(loader)
    gpt = tool.read_gpt()  # read once: reused for the profile and the device size
    if profile is None:
        profile = profile_from_gpt(gpt)
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    ss = profile.sector_size

    names = system_partition_names(profile)
    if include_data:
        # add the exFAT data partition, but never swap (volatile, never imaged)
        names = names + [
            p.partlabel for p in profile.partitions
            if p.partlabel.lower() == DATA_PARTITION_LABEL
        ]
    wanted = [p for p in profile.partitions if p.partlabel in names]

    # No blockdev over USB: device size comes from the GPT's AlternateLBA + 1.
    total_sectors = gpt_total_sectors(gpt, sector_size=ss)
    if total_sectors <= GPT_BACKUP_SECTORS:
        raise BackupError("cannot determine device size from partition table")
    if total_sectors != flash_sectors:
        raise BackupError(
            f"partition table says {total_sectors} sectors but the device reports "
            f"{flash_sectors}; refusing to back up"
        )

    preamble = _image_usb(
        tool, out_dir, "preamble", start_sector=0,
        sector_len=profile.first_part_start_sector, sector_size=ss,
    )
    backup_gpt = _image_usb(
        tool, out_dir, "backup_gpt", start_sector=total_sectors - GPT_BACKUP_SECTORS,
        sector_len=GPT_BACKUP_SECTORS, sector_size=ss,
    )
    with open(out_dir / backup_gpt.filename, "rb") as f:
        f.seek(-ss, 2)
        if f.read(8) != b"EFI PART":
            print(
                "WARNING: backup_gpt signature not found - the device may have slack "
                "after the last partition; this secondary-GPT image may be inaccurate. "
                "The primary GPT in preamble.img is authoritative.",
                file=sys.stderr,
            )
    preamble, backup_gpt = done(preamble), done(backup_gpt)
    images = [
        done(_image_usb(
            tool, out_dir, p.partlabel, start_sector=p.start_sector,
            sector_len=p.size_bytes // ss, sector_size=ss,
            source_dev=p.dev, partuuid=p.partuuid,
        ))
        for p in wanted
    ]
    return BackupManifest(
        tool_version=TOOL_VERSION,
        created_at=datetime.now(timezone.utc).isoformat(timespec="seconds"),
        model=profile.model,
        arch=profile.arch,
        sector_size=ss,
        preamble=preamble,
        backup_gpt=backup_gpt,
        partitions=images,
        device_files=[],
        acquisition="usb-loader",
    )
