"""The backup marker.

After a verified backup, freestar-backup writes a small JSON file to the scope
recording the backup's hashes. Freestar's first install refuses to run unless
the marker matches the unit (docs/superpowers/specs/2026-12-04-userspace-os-design.md,
§7.3), so a tester can't install without a backup of that exact scope.
"""
from __future__ import annotations

import hashlib
import json
import tempfile
from pathlib import Path

from .backup import TOOL_VERSION
from .manifest import BackupManifest
from .ssh import CommandRunner

MARKER_DIR = "/home/pi/freestar"
MARKER_PATH = f"{MARKER_DIR}/backup-marker.json"
MARKER_FORMAT = 1


class MarkerError(RuntimeError):
    pass


def build_marker(manifest: BackupManifest, manifest_bytes: bytes,
                 unit_id: str | None = None) -> dict:
    """The marker for a bundle whose manifest.json holds exactly manifest_bytes.
    unit_id (sha256 of the scope's eMMC CID) defaults to the manifest's."""
    return {
        "unit_id": unit_id or manifest.unit_id,
        "format": MARKER_FORMAT,
        "tool_version": TOOL_VERSION,
        "created_at": manifest.created_at,
        "acquisition": manifest.acquisition,
        "manifest_sha256": hashlib.sha256(manifest_bytes).hexdigest(),
        "partitions": {p.name: p.sha256 for p in manifest.partitions},
    }


def marker_json(marker: dict) -> str:
    return json.dumps(marker, sort_keys=True, indent=2) + "\n"


def write_marker(runner: CommandRunner, text: str) -> None:
    """Write the marker on the scope atomically (temp file, then mv)."""
    tmp = MARKER_PATH + ".tmp"
    script = (
        f"mkdir -p {MARKER_DIR} && cat > {tmp} && chmod 644 {tmp} && mv -f {tmp} {MARKER_PATH}"
    )
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        f.write(text)
        local = Path(f.name)
    try:
        r = runner.run(["sh", "-c", f"'{script}'"], stdin_file=local)
    finally:
        local.unlink(missing_ok=True)
    if r.returncode != 0:
        raise MarkerError(
            f"writing {MARKER_PATH} failed ({r.returncode}): "
            f"{r.stderr.decode(errors='replace').strip()}"
        )
