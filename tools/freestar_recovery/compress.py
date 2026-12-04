"""Per-image zstd compression for backup bundles (`freestar-backup --compress`).

A compressed image is stored as `<name>.img.zst`. Its manifest entry keeps
`sha256` and `size_bytes` for the **raw** partition content (what was read from,
and is written back to, the device) and adds `compression = "zstd"` and
`stored_sha256`, the hash of the `.zst` file, so a bundle verifies without
decompressing. Needs the `zstd` command on PATH.
"""
from __future__ import annotations

import dataclasses
import hashlib
import shutil
import subprocess
from pathlib import Path

from .manifest import PartitionImage, _sha256_file

ZSTD = "zstd"
LEVEL = 3
_CHUNK = 1 << 20


class CompressError(RuntimeError):
    pass


def zstd_available() -> bool:
    return shutil.which(ZSTD) is not None


def _hash_decompressed(path: Path, dest: Path | None = None) -> tuple[str, int]:
    """sha256 and length of the decompressed stream; also written to `dest` if given."""
    h, n = hashlib.sha256(), 0
    proc = subprocess.Popen([ZSTD, "-q", "-d", "-c", str(path)],
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out = dest.open("wb") if dest is not None else None
    try:
        for chunk in iter(lambda: proc.stdout.read(_CHUNK), b""):
            h.update(chunk)
            n += len(chunk)
            if out is not None:
                out.write(chunk)
    finally:
        if out is not None:
            out.close()
        err = proc.stderr.read()
        rc = proc.wait()
    if rc != 0:
        raise CompressError(f"{path.name}: zstd -d failed ({rc}): {err.decode(errors='replace').strip()}")
    return h.hexdigest(), n


def compress_image(bundle_dir: Path, im: PartitionImage, *, level: int = LEVEL) -> PartitionImage:
    """Compress `<bundle>/<im.filename>` (a verified raw image) to `.zst`.

    The result is decompressed again and must reproduce `im.sha256` and
    `im.size_bytes` before the raw file is removed; on any failure the raw image
    is kept, the `.zst` removed, and CompressError raised."""
    bundle_dir = Path(bundle_dir)
    raw = bundle_dir / im.filename
    zst = raw.with_name(raw.name + ".zst")
    try:
        r = subprocess.run([ZSTD, "-q", "-f", f"-{level}", "-T0", str(raw), "-o", str(zst)],
                           capture_output=True)
        if r.returncode != 0:
            raise CompressError(f"{im.name}: zstd failed ({r.returncode}): "
                                f"{r.stderr.decode(errors='replace').strip()}")
        sha, size = _hash_decompressed(zst)
        if sha != im.sha256 or size != im.size_bytes:
            raise CompressError(f"{im.name}: round-trip check failed (decompressed {size} bytes, "
                                f"sha256 {sha}; expected {im.size_bytes}, {im.sha256})")
    except BaseException:
        zst.unlink(missing_ok=True)
        raise
    stored = _sha256_file(zst)
    raw.unlink()
    return dataclasses.replace(im, filename=zst.name, compression="zstd", stored_sha256=stored)


def decompress_image(src: Path, dest: Path) -> tuple[str, int]:
    """Decompress `src` to `dest`; return the sha256 and length of what was written."""
    return _hash_decompressed(Path(src), Path(dest))
