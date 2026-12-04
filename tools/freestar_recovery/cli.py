from __future__ import annotations

import argparse
import sys
from pathlib import Path

from .manifest import BackupManifest, verify_images

MANIFEST_NAME = "manifest.json"


def _verify(bundle_dir: Path, deep: bool = False) -> int:
    mpath = bundle_dir / MANIFEST_NAME
    if not mpath.is_file():
        print(f"error: {mpath} not found", file=sys.stderr)
        return 2
    manifest = BackupManifest.from_json(mpath.read_text())
    problems = verify_images(manifest, bundle_dir, deep=deep)
    for p in problems:
        print(p)
    if problems:
        return 1
    print("OK: all images verified")
    return 0


USB_ENTRY_HELP = (
    "USB mode: battery out, hold the reset button on the bottom, plug in USB-C, keep "
    "holding ~5 s, release. The tool then resets the device into Maskrom (rd 3) and "
    "downloads the loader (db) itself."
)
USB_EXIT_HELP = (
    "Device left in Maskrom. To boot normally: `rkdeveloptool rd` (with the battery "
    "out this leaves it off), reinstall the battery, press power."
)


def _check_loader(loader: str | None) -> Path | None:
    """--loader is required for --via usb and must exist; None (after printing) if not."""
    if not loader:
        print("error: --via usb requires --loader PATH (the RV1126 loader, e.g. "
              "rv1126_loader_v1.16.111.bin; see tools/README.md)", file=sys.stderr)
        return None
    path = Path(loader)
    if not path.is_file():
        print(f"error: loader {path} not found", file=sys.stderr)
        return None
    return path


def _backup_usb(out: Path, include_data: bool, loader: Path, compress: bool = False) -> int:
    from .backup import BackupError, run_backup_usb
    from .restore import RestoreError
    from .rkdeveloptool import RockusbTool

    tool = RockusbTool()
    if not tool.is_available():
        print("error: rkdeveloptool not found; build/install it (see tools/README.md)",
              file=sys.stderr)
        return 1
    print(USB_ENTRY_HELP)
    try:
        manifest = run_backup_usb(tool, out, loader=loader, include_data=include_data,
                                  compress=compress)
    except (BackupError, RestoreError) as e:
        print(f"backup failed: {e}", file=sys.stderr)
        return 1
    except ValueError as e:
        print(f"backup failed: could not parse the device GPT: {e}", file=sys.stderr)
        return 1
    (out / MANIFEST_NAME).write_text(manifest.to_json())
    print(f"backup complete: {out / MANIFEST_NAME}")
    print(USB_EXIT_HELP)
    return 0


def backup_main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="freestar-backup")
    ap.add_argument("--via", choices=["ssh", "usb"], default="ssh",
                    help="ssh (default) or usb (Maskrom via rd 3 + db, no --user)")
    ap.add_argument("--loader", help="with --via usb: RV1126 loader to download (db)")
    ap.add_argument("--host", default="seestar.local")
    ap.add_argument("--user")
    ap.add_argument("--out", help="output bundle directory")
    ap.add_argument("--include-data", action="store_true")
    ap.add_argument("--compress", action="store_true",
                    help="store each image zstd-compressed (<name>.img.zst); needs zstd")
    ap.add_argument("--verify-only", metavar="BUNDLE_DIR",
                    help="verify an existing bundle offline (no device needed)")
    ap.add_argument("--deep", action="store_true",
                    help="with --verify-only: also decompress compressed images and "
                         "check their raw content")
    ap.add_argument("--no-marker", action="store_true",
                    help="don't write the backup marker to the scope after an SSH backup")
    ap.add_argument("--write-marker", metavar="BUNDLE_DIR",
                    help="check an existing bundle (deep), then write its backup marker "
                         "to the scope over SSH (for bundles made over USB)")
    args = ap.parse_args(argv)

    if args.verify_only:
        return _verify(Path(args.verify_only), deep=args.deep)
    if args.write_marker:
        if not args.user:
            print("error: --user is required for --write-marker", file=sys.stderr)
            return 2
        return _write_marker_for(Path(args.write_marker), args.host, args.user)
    if args.compress:
        from .compress import zstd_available
        if not zstd_available():
            print("error: --compress needs the zstd command on PATH", file=sys.stderr)
            return 2

    if args.via == "ssh" and not args.user:
        print("error: --user is required for a backup", file=sys.stderr)
        return 2
    if not args.out:
        print("error: --out is required for a backup", file=sys.stderr)
        return 2

    if args.via == "usb":
        loader = _check_loader(args.loader)
        if loader is None:
            return 2
        return _backup_usb(Path(args.out), args.include_data, loader, compress=args.compress)

    from .backup import BackupError, run_backup
    from .discover import discover_device
    from .ssh import SSHRunner

    out = Path(args.out)
    runner = SSHRunner(args.host, args.user)
    try:
        profile = discover_device(runner)
        manifest = run_backup(runner, profile, out, include_data=args.include_data,
                              compress=args.compress)
    except BackupError as e:
        print(f"backup failed: {e}", file=sys.stderr)
        return 1
    except ValueError as e:
        print(f"backup failed: could not parse the device GPT: {e}", file=sys.stderr)
        return 1
    (out / MANIFEST_NAME).write_text(manifest.to_json())
    print(f"backup complete: {out / MANIFEST_NAME}")
    if args.no_marker:
        return 0
    return _send_marker(runner, out, after_backup=True)


def _send_marker(runner, bundle: Path, *, after_backup: bool, unit_id: str | None = None) -> int:
    """Build the marker from the manifest bytes on disk and write it to the scope."""
    from .marker import MARKER_PATH, MarkerError, build_marker, marker_json, write_marker

    raw = (bundle / MANIFEST_NAME).read_bytes()
    marker = build_marker(BackupManifest.from_json(raw.decode()), raw, unit_id=unit_id)
    try:
        write_marker(runner, marker_json(marker))
    except MarkerError as e:
        hint = "The backup itself is fine. " if after_backup else ""
        print(f"error: {e}. {hint}Rerun with: freestar-backup --write-marker {bundle} "
              "--user <user> --host <host>", file=sys.stderr)
        return 1
    print(f"backup marker written: {MARKER_PATH}")
    return 0


def _write_marker_for(bundle: Path, host: str, user: str) -> int:
    """Check the bundle deeply first; only a fully verified bundle gets a marker."""
    rc = _verify(bundle, deep=True)
    if rc != 0:
        return rc
    from .backup import read_unit_id
    from .ssh import SSHRunner
    runner = SSHRunner(host, user)
    here = read_unit_id(runner)
    if here is None:
        print(f"error: couldn't read the eMMC ID of {host}; no marker written", file=sys.stderr)
        return 1
    theirs = BackupManifest.from_json((bundle / MANIFEST_NAME).read_text()).unit_id
    if theirs is not None and theirs != here:
        print(f"error: this backup was taken from a different scope than {host}; "
              "no marker written", file=sys.stderr)
        return 1
    if theirs is None:
        print("note: this backup has no scope ID (a USB backup, or an older one), so "
              f"freestar-backup can't confirm it came from {host}. The marker records "
              f"{host}'s ID.", file=sys.stderr)
    return _send_marker(runner, bundle, after_backup=False, unit_id=here)


def _connect(host: str, user: str | None):
    """Discover the device over SSH. Returns (runner, profile)."""
    from .discover import discover_device
    from .ssh import SSHRunner

    runner = SSHRunner(host, user)
    return runner, discover_device(runner)


def restore_main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="freestar-restore")
    ap.add_argument("--bundle", required=True, help="backup bundle directory")
    ap.add_argument("--targets", default="all",
                    help="comma-separated partition names, or 'all' (default)")
    ap.add_argument("--via", choices=["ssh", "usb"], default="ssh")
    ap.add_argument("--host", default="seestar.local")
    ap.add_argument("--user")
    ap.add_argument("--i-understand-bootloader-risk", action="store_true",
                    dest="allow_bootloader")
    ap.add_argument("--i-understand-foreign-device", action="store_true",
                    dest="allow_foreign",
                    help="allow restoring a backup taken from a different device")
    ap.add_argument("--loader", help="with --via usb: RV1126 loader to download (db)")
    ap.add_argument("--offline", action="store_true",
                    help="with --via usb: build the device profile from the device's "
                         "partition table (no SSH). Implies "
                         "--i-understand-foreign-device (identity cannot be verified)")
    ap.add_argument("--dry-run", action="store_true",
                    help="print the plan and exit without writing")
    ap.add_argument("--yes", action="store_true",
                    help="skip the interactive confirmation")
    ap.add_argument("--scratch-dir",
                    help="where compressed images are decompressed before writing "
                         "(default: the system temp directory)")
    args = ap.parse_args(argv)

    if args.offline and args.via != "usb":
        print("error: --offline requires --via usb", file=sys.stderr)
        return 2
    loader = None
    if args.via == "usb":
        loader = _check_loader(args.loader)
        if loader is None:
            return 2
    if args.offline:
        print("WARNING: --offline (USB) cannot verify model/arch; device "
              "identity is reduced to partuuid + start_sector + size. Make sure "
              "this bundle belongs to THIS device.", file=sys.stderr)
        if args.yes and not args.allow_foreign:
            print("error: --offline --yes requires --i-understand-foreign-device "
                  "(reduced identity must be acknowledged explicitly)", file=sys.stderr)
            return 2

    from .restore import (BOOTLOADER_PARTITION, RestoreError, plan_restore,
                          restore_via_ssh)

    bundle = Path(args.bundle)
    mpath = bundle / MANIFEST_NAME
    if not mpath.is_file():
        print(f"error: {mpath} not found", file=sys.stderr)
        return 2
    manifest = BackupManifest.from_json(mpath.read_text())

    if args.targets.strip() == "all":
        targets = [p.name for p in manifest.partitions
                   if args.allow_bootloader or p.name != BOOTLOADER_PARTITION]
    else:
        targets = [t.strip() for t in args.targets.split(",") if t.strip()]
    if not targets:
        print("error: no targets selected", file=sys.stderr)
        return 2

    import tempfile
    try:
        scratch_cm = tempfile.TemporaryDirectory(prefix="freestar-restore-", dir=args.scratch_dir)
    except OSError as e:
        print(f"error: cannot use scratch directory: {e}", file=sys.stderr)
        return 2
    with scratch_cm as scratch:
        return _plan_and_write(args, manifest, targets, bundle, loader, Path(scratch))


def _plan_and_write(args, manifest, targets, bundle, loader, scratch: Path) -> int:
    from .restore import (BOOTLOADER_PARTITION, RestoreError, plan_restore,
                          restore_via_ssh)
    # Planning needs a DeviceProfile: over SSH (device reachable, for --via usb
    # BEFORE entering USB mode), or with --offline from the GPT read in Maskrom.
    # Offline has no model/arch/partuuid, so it implies the foreign-device
    # acknowledgement; start_sector and size checks still apply.
    runner = None
    try:
        if args.offline:
            from .rkdeveloptool import RockusbTool, profile_via_maskrom
            tool = RockusbTool()
            print(USB_ENTRY_HELP)
            if not tool.is_available():
                raise RestoreError("rkdeveloptool not found; build/install it "
                                   "(see tools/README.md)")
            profile = profile_via_maskrom(tool, loader)
        else:
            runner, profile = _connect(args.host, args.user)
        actions = plan_restore(manifest, profile, targets, bundle_dir=bundle,
                               allow_bootloader=args.allow_bootloader,
                               allow_foreign=args.allow_foreign or args.offline,
                               scratch_dir=scratch, decompress=not args.dry_run)
    except ValueError as e:
        print(f"error: could not parse the device GPT: {e}", file=sys.stderr)
        return 1
    except RestoreError as e:
        print(f"restore refused: {e}", file=sys.stderr)
        return 1
    except Exception as e:  # discovery / connection failure
        print(f"error: could not read device profile: {e}", file=sys.stderr)
        return 1

    print(f"restore plan ({args.via}):")
    for a in actions:
        print(f"  {a.name}: {a.image_path} -> {a.target_dev} ({a.size_bytes} bytes)")
    if args.dry_run:
        if any(p.compression for p in manifest.partitions if p.name in targets):
            print("dry run: compressed images checked against their stored sha256 only; "
                  "the decompressed content is checked before a real write")
        print("dry run: nothing written")
        if args.offline:
            print(USB_EXIT_HELP)
        return 0

    if not args.yes:
        print("This will OVERWRITE the partitions above. Type 'yes' to continue: ",
              end="", flush=True)
        if sys.stdin.readline().strip() != "yes":
            print("aborted: nothing written", file=sys.stderr)
            return 1

    try:
        if args.via == "ssh":
            boot = next((p.dev for p in profile.partitions
                         if p.partlabel == BOOTLOADER_PARTITION), None)
            restore_via_ssh(runner, actions, root_dev=profile.root_dev,
                            bootloader_dev=boot,
                            valid_devs={p.dev for p in profile.partitions},
                            allow_bootloader=args.allow_bootloader)
        else:
            from .rkdeveloptool import RockusbTool, restore_via_rockusb
            if not args.offline:
                print(USB_ENTRY_HELP)
            restore_via_rockusb(tool if args.offline else RockusbTool(), actions, profile, bundle,
                                loader=loader, allow_bootloader=args.allow_bootloader)
    except RestoreError as e:
        print(f"restore failed: {e}", file=sys.stderr)
        return 1
    print("restore complete")
    if args.via == "usb":
        print(USB_EXIT_HELP)
    return 0
