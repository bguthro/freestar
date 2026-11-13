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


def backup_main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="seestar-backup")
    ap.add_argument("--host", default="seestar.local")
    ap.add_argument("--user")
    ap.add_argument("--out", help="output bundle directory")
    ap.add_argument("--include-data", action="store_true")
    ap.add_argument("--verify-only", metavar="BUNDLE_DIR",
                    help="verify an existing bundle offline (no device needed)")
    args = ap.parse_args(argv)

    if args.verify_only:
        return _verify(Path(args.verify_only))

    if not args.user:
        print("error: --user is required for a backup", file=sys.stderr)
        return 2
    if not args.out:
        print("error: --out is required for a backup", file=sys.stderr)
        return 2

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
    (out / MANIFEST_NAME).write_text(manifest.to_json())
    print(f"backup complete: {out / MANIFEST_NAME}")
    return 0


def restore_main(argv: list[str] | None = None) -> int:
    print("seestar-restore: not implemented yet", file=sys.stderr)
    return 2
