from __future__ import annotations

import dataclasses
import shutil
from dataclasses import dataclass
from pathlib import Path

from .discover import DeviceProfile
from .manifest import BackupManifest, _sha256_file
from .ssh import CommandRunner

BOOTLOADER_PARTITION = "uboot"


class RestoreError(RuntimeError):
    pass


@dataclass
class RestoreAction:
    name: str
    image_path: Path
    target_dev: str
    size_bytes: int


def plan_restore(
    manifest: BackupManifest,
    profile: DeviceProfile,
    targets: list[str],
    *,
    bundle_dir,
    allow_bootloader: bool = False,
    allow_foreign: bool = False,
    scratch_dir=None,
    decompress: bool = True,
) -> list[RestoreAction]:
    """Validate every target and return write actions; raises before any write.

    Guards (all mandatory, evaluated for ALL targets before returning):
      1. image must not exceed the target partition (would corrupt neighbours)
      2. `uboot` is never written unless allow_bootloader (USB-C recovery lifeline)
      3. on-disk image SHA-256 must match the manifest
      4. backup must come from this device: model/arch and each target's
         partuuid + start_sector must match unless allow_foreign
      5. the device must expose a recognizable bootloader partition (fail
         closed on unknown models) unless allow_bootloader
    `bundle_dir` is required so the SHA guard cannot be skipped.

    Compressed images (`compression = "zstd"`): the stored file must match
    stored_sha256. Then, after every target has passed the checks above and
    `scratch_dir` has room for all of them, each is decompressed into
    `scratch_dir` and must reproduce the raw sha256 and size; the action points
    at that raw file, so `scratch_dir` must outlive the write. With
    decompress=False (a dry run) actions point at the `.zst` files and the raw
    check is left to the real run.
    """
    bundle = Path(bundle_dir)
    images = {p.name: p for p in manifest.partitions}
    parts = {p.partlabel: p for p in profile.partitions}
    actions: list[RestoreAction] = []
    # Loader-mode (raw GPT) profiles carry no model/arch. Only those checks are
    # unavailable: proceeding requires the explicit acknowledgement
    # (allow_foreign). partuuid, start_sector and size stay enforced.
    ident_unavailable = not profile.model or not profile.arch
    if ident_unavailable and not allow_foreign:
        raise RestoreError(
            "device identity (model/arch) is unavailable (loader-mode partition "
            "table only); cannot verify this backup belongs to this device -- pass "
            "the acknowledgement (--i-understand-foreign-device, or use "
            "--via usb --offline which implies it) to proceed with reduced checks"
        )
    if not allow_foreign:
        if manifest.model != profile.model or manifest.arch != profile.arch:
            raise RestoreError(
                f"backup is from a different device (backup model/arch "
                f"{manifest.model!r}/{manifest.arch!r} vs device "
                f"{profile.model!r}/{profile.arch!r}); pass allow_foreign to override"
            )
    if not allow_bootloader and not any(
        p.partlabel == BOOTLOADER_PARTITION for p in profile.partitions
    ):
        raise RestoreError(
            "no recognizable bootloader partition; refusing -- pass "
            "--i-understand-bootloader-risk to override"
        )
    for name in targets:
        if name not in images:
            raise RestoreError(f"{name}: not present in backup manifest")
        if name not in parts:
            raise RestoreError(f"{name}: no such partition on target device")
        img, part = images[name], parts[name]

        # Identity checks run unless acknowledged foreign; a loader-mode profile
        # (model/arch unavailable) always enforces them since the GPT supplies both.
        if not allow_foreign or ident_unavailable:
            if img.partuuid != part.partuuid:
                raise RestoreError(
                    f"{name}: partuuid mismatch (backup {img.partuuid!r} vs device "
                    f"{part.partuuid!r}); backup is from a different device"
                )
            if img.start_sector != part.start_sector:
                raise RestoreError(
                    f"{name}: start_sector mismatch (backup {img.start_sector} vs "
                    f"device {part.start_sector}); partition layout differs"
                )

        if name == BOOTLOADER_PARTITION and not allow_bootloader:
            raise RestoreError(
                f"{name}: refusing to write bootloader without allow_bootloader "
                "(stock U-Boot is the USB-C recovery lifeline)"
            )
        if img.size_bytes > part.size_bytes:
            raise RestoreError(
                f"{name}: image ({img.size_bytes} bytes) is larger than partition "
                f"{part.dev} ({part.size_bytes} bytes)"
            )
        path = bundle / img.filename
        if not path.is_file():
            raise RestoreError(f"{name}: image file {img.filename} missing from bundle")
        if img.compression is not None:
            if img.compression != "zstd":
                raise RestoreError(f"{name}: unknown compression {img.compression!r}")
            if decompress and scratch_dir is None:
                raise RestoreError(f"{name}: compressed image needs a scratch directory to "
                                   "decompress into")
            actual = _sha256_file(path)
            if actual != (img.stored_sha256 or "").lower():
                raise RestoreError(f"{name}: sha256 mismatch of {img.filename} (expected "
                                   f"{img.stored_sha256}, got {actual})")
            actions.append(RestoreAction(name, path, part.dev, img.size_bytes))
            continue
        real_size = path.stat().st_size
        if real_size != img.size_bytes:
            raise RestoreError(
                f"{name}: image file is {real_size} bytes but manifest says "
                f"{img.size_bytes}; manifest/file inconsistent"
            )
        if real_size > part.size_bytes:
            raise RestoreError(
                f"{name}: image file ({real_size} bytes) is larger than partition "
                f"{part.dev} ({part.size_bytes} bytes)"
            )
        actual = _sha256_file(path)
        if actual != img.sha256.lower():
            raise RestoreError(
                f"{name}: sha256 mismatch (expected {img.sha256}, got {actual})"
            )
        actions.append(RestoreAction(name, path, part.dev, img.size_bytes))
    if decompress:
        actions = _decompress_actions(actions, images, Path(scratch_dir) if scratch_dir else None)
    return actions


def _decompress_actions(actions: list[RestoreAction], images: dict,
                        scratch: Path | None) -> list[RestoreAction]:
    pending = [a for a in actions if images[a.name].compression is not None]
    if not pending:
        return actions
    from .compress import CompressError, decompress_image
    need = sum(images[a.name].size_bytes for a in pending)
    free = shutil.disk_usage(scratch).free
    if free < need:
        raise RestoreError(f"scratch directory {scratch} has {free} bytes free but the "
                           f"compressed images need {need} bytes decompressed "
                           "(use --scratch-dir)")
    out = []
    for a in actions:
        img = images[a.name]
        if img.compression is None:
            out.append(a)
            continue
        dest = scratch / f"{a.name}.img"
        try:
            sha, size = decompress_image(a.image_path, dest)
        except CompressError as e:
            raise RestoreError(f"{a.name}: {e}") from None
        if sha != img.sha256.lower() or size != img.size_bytes:
            raise RestoreError(f"{a.name}: decompressed image does not match the manifest "
                               f"(expected {img.size_bytes} bytes {img.sha256}, got {size} "
                               f"bytes {sha})")
        out.append(dataclasses.replace(a, image_path=dest))
    return out


def _mounts(runner: CommandRunner) -> dict[str, str]:
    r = runner.run(["mount"])
    if r.returncode != 0:
        raise RestoreError("cannot read device mount table; refusing to write")
    out: dict[str, str] = {}
    for line in r.stdout.decode(errors="replace").splitlines():
        parts = line.split()
        if len(parts) >= 3 and parts[1] == "on":
            out[parts[0]] = parts[2]
    return out


def _active_swaps(runner: CommandRunner) -> set[str]:
    r = runner.run(["cat", "/proc/swaps"])
    if r.returncode != 0:
        raise RestoreError("cannot read /proc/swaps; refusing to write")
    lines = r.stdout.decode(errors="replace").splitlines()[1:]  # skip header
    return {ln.split()[0] for ln in lines if ln.split()}


def restore_via_ssh(
    runner: CommandRunner,
    actions: list[RestoreAction],
    root_dev: str,
    *,
    bootloader_dev: str | None = None,
    allow_bootloader: bool = False,
    valid_devs: set[str] | None = None,
) -> None:
    """Stream each planned image to its device partition with dd.

    Independently of plan_restore (callers may hand-build actions), refuses:
    any action targeting root_dev or anything mounted at `/` (covers
    `/dev/root on /`), and the bootloader (name `uboot` or bootloader_dev)
    unless allow_bootloader. Raw block writes do not need `/` remounted rw, so
    none is done. A target mounted elsewhere (e.g. p5 at /home/pi) is unmounted
    first. All checks happen before the first write.

    `valid_devs` is the set of known partition devices; any action whose
    target is not in it (e.g. the whole disk /dev/mmcblk0) is refused. None
    means no device is known, so everything is refused (fail closed). Targets
    that are active swap (/proc/swaps) are refused.
    """
    mounts = _mounts(runner)
    swaps = _active_swaps(runner)
    for a in actions:
        if valid_devs is None or a.target_dev not in valid_devs:
            raise RestoreError(
                f"{a.name}: {a.target_dev} is not a known partition device of "
                "this device; refusing"
            )
        if a.target_dev in swaps:
            raise RestoreError(
                f"{a.name}: {a.target_dev} is active swap; refusing to overwrite "
                "(run swapoff first; restoring swap content is not meaningful)"
            )
        if a.target_dev == root_dev or mounts.get(a.target_dev) == "/":
            raise RestoreError(
                f"{a.name}: {a.target_dev} is the live root filesystem; "
                "cannot be overwritten over SSH (use recovery mode)"
            )
        if (
            a.name == BOOTLOADER_PARTITION or a.target_dev == bootloader_dev
        ) and not allow_bootloader:
            raise RestoreError(
                f"{a.name}: refusing to write bootloader without allow_bootloader"
            )
    for a in actions:
        if a.target_dev in mounts:
            r = runner.run(["sudo", "umount", a.target_dev])
            if r.returncode != 0:
                raise RestoreError(
                    f"{a.name}: umount {a.target_dev} failed: "
                    f"{r.stderr.decode(errors='replace').strip()}"
                )
        r = runner.run(
            ["sudo", "dd", f"of={a.target_dev}", "bs=1M", "conv=fsync"],
            stdin_file=a.image_path,
        )
        if r.returncode != 0:
            raise RestoreError(
                f"{a.name}: dd to {a.target_dev} failed ({r.returncode}): "
                f"{r.stderr.decode(errors='replace').strip()}"
            )
    runner.run(["sudo", "sync"])
