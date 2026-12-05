# SPDX-License-Identifier: GPL-3.0-or-later
"""Freestar release packages, in ZWO's iscope layout: a bzip2 tar, then a
128-byte trailer. Ours is FREESTAR-RELEASE-1 padded with NULs; the real
check is manifest.sig (Ed25519), verified by the gate on the scope."""
from __future__ import annotations

import hashlib
import io
import re
import tarfile
from pathlib import Path

from . import manifest as _m

TRAILER_MAGIC = b"FREESTAR-RELEASE-1"
TRAILER_LEN = 128
VERSION_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
MEMBERS = ("manifest.json", "manifest.sig", "zImage", "root.sqfs", "update_package.sh")
STUB = (b"#!/bin/sh\n"
        b"echo \"This is a Freestar release; it installs only on a Freestar scope.\" >&2\n"
        b"exit 1\n")
_CHUNK = 1 << 20


def trailer() -> bytes:
    return TRAILER_MAGIC.ljust(TRAILER_LEN, b"\0")


def _sha(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(_CHUNK), b""):
            h.update(b)
    return h.hexdigest()


def _info(name: str, size: int, mtime: int) -> tarfile.TarInfo:
    ti = tarfile.TarInfo(name)
    ti.size = size
    ti.mtime = mtime
    ti.mode = 0o755 if name == "update_package.sh" else 0o644
    ti.uid = ti.gid = 0
    ti.uname = ti.gname = ""
    return ti


def build(out_dir: Path, version: str, zimage: Path, root: Path, key_pem: bytes, *,
          mtime: int) -> Path:
    """Write out_dir/freestar-<version>.iscope.sign; return its path."""
    if not VERSION_RE.match(version) or version.endswith("-dirty"):
        raise ValueError(f"bad release version {version!r} (a dirty tree is never a release)")
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    m = _m.Manifest(version=version, files={
        "zImage": _sha(zimage), "root.sqfs": _sha(root),
        "update_package.sh": hashlib.sha256(STUB).hexdigest()})
    mb = m.to_bytes()
    sig = _m.sign(mb, key_pem)
    dest = out_dir / f"freestar-{version}.iscope.sign"
    tmp = dest.with_suffix(".tmp")
    with open(tmp, "wb") as f:
        with tarfile.open(fileobj=f, mode="w|bz2", format=tarfile.GNU_FORMAT) as t:
            t.addfile(_info("manifest.json", len(mb), mtime), io.BytesIO(mb))
            t.addfile(_info("manifest.sig", len(sig), mtime), io.BytesIO(sig))
            for name, p in (("zImage", zimage), ("root.sqfs", root)):
                with open(p, "rb") as src:
                    t.addfile(_info(name, Path(p).stat().st_size, mtime), src)
            t.addfile(_info("update_package.sh", len(STUB), mtime), io.BytesIO(STUB))
        f.write(trailer())
    tmp.replace(dest)
    return dest


def split(path: Path) -> tuple[int, bytes]:
    """(length of the tar, the 128-byte trailer)."""
    size = Path(path).stat().st_size
    if size < TRAILER_LEN:
        raise ValueError(f"{path}: shorter than the {TRAILER_LEN}-byte trailer")
    with open(path, "rb") as f:
        f.seek(size - TRAILER_LEN)
        return size - TRAILER_LEN, f.read()


class Limited:
    """A read-only view of the next n bytes of a file: the tar, not the trailer."""

    def __init__(self, f, n: int):
        self.f, self.left = f, n

    def read(self, size: int = -1) -> bytes:
        if size is None or size < 0 or size > self.left:
            size = self.left
        b = self.f.read(size)
        self.left -= len(b)
        return b
