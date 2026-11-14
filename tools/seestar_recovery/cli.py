from __future__ import annotations

import argparse
import sys
from pathlib import Path

from .manifest import BackupManifest, verify_images

MANIFEST_NAME = "manifest.json"


def _verify(bundle_dir: Path) -> int:
    mpath = bundle_dir / MANIFEST_NAME
    if not mpath.is_file():
        print(f"error: {mpath} not found", file=sys.stderr)
        return 2
    manifest = BackupManifest.from_json(mpath.read_text())
    problems = verify_images(manifest, bundle_dir)
    for p in problems:
        print(p)
    if problems:
        return 1
    print("OK: all images verified")
    return 0


def _backup_usb(out: Path, include_data: bool) -> int:
    from .backup import BackupError, run_backup_usb
    from .restore import RestoreError
    from .rkdeveloptool import RockusbTool

    tool = RockusbTool()
    if not tool.is_available():
        print("error: rkdeveloptool not found; build/install it (see tools/README.md)",
              file=sys.stderr)
        return 1
    print("Put the device into USB loader mode now if not already.")
    if not tool.wait_for_device():
        print("error: no device in loader mode; hold the recovery button and "
              "connect USB-C", file=sys.stderr)
        return 1
    try:
        manifest = run_backup_usb(tool, out, include_data=include_data)
    except (BackupError, RestoreError) as e:
        print(f"backup failed: {e}", file=sys.stderr)
        return 1
    except ValueError as e:
        print(f"backup failed: could not parse the device GPT: {e}", file=sys.stderr)
        return 1
    (out / MANIFEST_NAME).write_text(manifest.to_json())
    print(f"backup complete: {out / MANIFEST_NAME}")
    return 0


def backup_main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="seestar-backup")
    ap.add_argument("--via", choices=["ssh", "usb"], default="ssh",
                    help="ssh (default) or usb (rockusb loader mode, no --user)")
    ap.add_argument("--host", default="seestar.local")
    ap.add_argument("--user")
    ap.add_argument("--out", help="output bundle directory")
    ap.add_argument("--include-data", action="store_true")
    ap.add_argument("--verify-only", metavar="BUNDLE_DIR",
                    help="verify an existing bundle offline (no device needed)")
    args = ap.parse_args(argv)

    if args.verify_only:
        return _verify(Path(args.verify_only))

    if args.via == "ssh" and not args.user:
        print("error: --user is required for a backup", file=sys.stderr)
        return 2
    if not args.out:
        print("error: --out is required for a backup", file=sys.stderr)
        return 2

    if args.via == "usb":
        return _backup_usb(Path(args.out), args.include_data)

    from .backup import BackupError, run_backup
    from .discover import discover_device
    from .ssh import SSHRunner

    out = Path(args.out)
    runner = SSHRunner(args.host, args.user)
    try:
        profile = discover_device(runner)
        manifest = run_backup(runner, profile, out, include_data=args.include_data)
    except BackupError as e:
        print(f"backup failed: {e}", file=sys.stderr)
        return 1
    except ValueError as e:
        print(f"backup failed: could not parse the device GPT: {e}", file=sys.stderr)
        return 1
    (out / MANIFEST_NAME).write_text(manifest.to_json())
    print(f"backup complete: {out / MANIFEST_NAME}")
    return 0


def _connect(host: str, user: str | None):
    """Discover the device over SSH. Returns (runner, profile)."""
    from .discover import discover_device
    from .ssh import SSHRunner

    runner = SSHRunner(host, user)
    return runner, discover_device(runner)


def restore_main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="seestar-restore")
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
    ap.add_argument("--offline", action="store_true",
                    help="with --via usb: build the device profile from the loader-mode "
                         "partition table (no SSH). Implies "
                         "--i-understand-foreign-device (identity cannot be verified)")
    ap.add_argument("--dry-run", action="store_true",
                    help="print the plan and exit without writing")
    ap.add_argument("--yes", action="store_true",
                    help="skip the interactive confirmation")
    args = ap.parse_args(argv)

    if args.offline and args.via != "usb":
        print("error: --offline requires --via usb", file=sys.stderr)
        return 2
    if args.offline:
        print("WARNING: --offline (loader mode) cannot verify model/arch; device "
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

    # Planning needs a DeviceProfile: over SSH (device reachable, for --via usb
    # BEFORE loader mode), or with --offline from the loader-mode partition table.
    # Offline has no model/arch/partuuid, so it implies the foreign-device
    # acknowledgement; start_sector and size checks still apply.
    runner = None
    try:
        if args.offline:
            from .rkdeveloptool import RockusbTool, profile_from_gpt
            tool = RockusbTool()
            print("Put the device into USB loader mode now if not already.")
            if not tool.is_available():
                raise RestoreError("rkdeveloptool not found; build/install it "
                                   "(see tools/README.md)")
            if not tool.wait_for_device():
                raise RestoreError("no device in loader mode; hold the recovery "
                                   "button and connect USB-C")
            profile = profile_from_gpt(tool.read_gpt())
        else:
            runner, profile = _connect(args.host, args.user)
        actions = plan_restore(manifest, profile, targets, bundle_dir=bundle,
                               allow_bootloader=args.allow_bootloader,
                               allow_foreign=args.allow_foreign or args.offline)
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
        print("dry run: nothing written")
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
                print("Put the device into USB loader mode now if not already.")
            restore_via_rockusb(tool if args.offline else RockusbTool(), actions, profile, bundle,
                                allow_bootloader=args.allow_bootloader)
    except RestoreError as e:
        print(f"restore failed: {e}", file=sys.stderr)
        return 1
    print("restore complete")
    return 0
