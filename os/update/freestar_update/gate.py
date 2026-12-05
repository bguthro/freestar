# SPDX-License-Identifier: GPL-3.0-or-later
"""The gate (spec §7.2 step 2), on the host: verify a package and classify it.

A Freestar release passes only if its trailer is ours, its manifest is signed
by the Freestar key, the manifest names this model, architecture and kernel,
and every payload's sha256 matches. Payloads are streamed into `workdir`
(on p6, never /tmp) and nothing else is written; on any failure what was
written there is removed. A ZWO package (ZWO's trailer, an update_package.sh
and no manifest.sig) is recognised and refused: nothing in it is run.
"""
from __future__ import annotations

import hashlib
import tarfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from . import manifest as _m
from . import package

MAX_PACKAGE = 416 * 1024 * 1024  # the 400 MiB root cap plus 16 MiB (plan, Global constraints)
MAX_SMALL = 64 * 1024            # manifest.json, manifest.sig
PAYLOADS = ("zImage", "root.sqfs")
EXPECT = {"model": "Seestar S50", "arch": "armhf", "kernel_release": "4.19.111"}


@dataclass
class Verdict:
    kind: Literal["freestar", "zwo", "invalid"]
    reason: str
    manifest: _m.Manifest | None = None
    extracted: dict[str, Path] = field(default_factory=dict)


class Refused(Exception):
    pass


def check(pkg: Path, pub_pem: bytes, workdir: Path) -> Verdict:
    pkg = Path(pkg)
    try:
        size = pkg.stat().st_size
        if size > MAX_PACKAGE:
            return Verdict("invalid", f"package too large: {size} bytes (limit {MAX_PACKAGE})")
        n, trailer = package.split(pkg)
    except (OSError, ValueError) as e:
        return Verdict("invalid", f"unreadable package: {e}")
    if trailer != package.trailer():
        return _classify_foreign(pkg, n)
    written: list[Path] = []
    try:
        m, out = _extract(pkg, n, pub_pem, Path(workdir), written)
    except Refused as e:
        _cleanup(written, Path(workdir))
        return Verdict("invalid", str(e))
    except (tarfile.TarError, EOFError, OSError, ValueError) as e:
        _cleanup(written, Path(workdir))
        return Verdict("invalid", f"damaged package: {e}")
    return Verdict("freestar", f"Freestar release {m.version}", m, out)


def _classify_foreign(pkg: Path, n: int) -> Verdict:
    """Names only; nothing is extracted or run."""
    names = []
    try:
        with open(pkg, "rb") as f, \
                tarfile.open(fileobj=package.Limited(f, n), mode="r|bz2") as t:
            for mem in t:
                names.append(mem.name)
    except (tarfile.TarError, EOFError, OSError, ValueError):
        return Verdict("invalid", "not a Freestar release, and not a package in ZWO's format")
    if any(x.lstrip("./") == "update_package.sh" for x in names) and "manifest.sig" not in names:
        return Verdict("zwo", "a ZWO firmware package: refused on a Freestar scope "
                              "(installing ZWO packages is not supported yet)")
    return Verdict("invalid", "not a Freestar release (unknown trailer)")


def _read_small(t: tarfile.TarFile, mem: tarfile.TarInfo) -> bytes:
    if mem.size > MAX_SMALL:
        raise Refused(f"{mem.name} too large")
    return t.extractfile(mem).read()


def _extract(pkg: Path, n: int, pub_pem: bytes, work: Path, written: list[Path]):
    m = None
    mb = sig = None
    hashes: dict[str, str] = {}
    out: dict[str, Path] = {}
    with open(pkg, "rb") as f, \
            tarfile.open(fileobj=package.Limited(f, n), mode="r|bz2") as t:
        for i, mem in enumerate(t):
            if i >= len(package.MEMBERS) or mem.name != package.MEMBERS[i]:
                raise Refused(f"unexpected member {mem.name!r} (position {i})")
            if not mem.isfile():
                raise Refused(f"{mem.name} is not a regular file")
            if mem.name == "manifest.json":
                mb = _read_small(t, mem)
            elif mem.name == "manifest.sig":
                sig = _read_small(t, mem)
                if not _m.verify(mb, sig, pub_pem):
                    raise Refused("manifest signature does not verify with the Freestar key")
                m = _m.Manifest.from_bytes(mb)
                _check_manifest(m)
            else:
                src = t.extractfile(mem)
                h = hashlib.sha256()
                if mem.name in PAYLOADS:
                    work.mkdir(parents=True, exist_ok=True)
                    part = work / f".{mem.name}.part"
                    written.append(part)
                    with open(part, "wb") as dst:
                        for b in iter(lambda: src.read(1 << 20), b""):
                            h.update(b)
                            dst.write(b)
                else:
                    for b in iter(lambda: src.read(1 << 20), b""):
                        h.update(b)
                hashes[mem.name] = h.hexdigest()
                if hashes[mem.name] != m.files[mem.name]:
                    raise Refused(f"{mem.name}: sha256 does not match the manifest")
                if mem.name in PAYLOADS:
                    final = work / mem.name
                    part.replace(final)
                    written.append(final)
                    out[mem.name] = final
    if set(hashes) != set(m.files if m else ()) or m is None:
        raise Refused("package is missing files")
    return m, out


def _check_manifest(m: _m.Manifest) -> None:
    for k, want in EXPECT.items():
        if getattr(m, k) != want:
            raise Refused(f"release is for {k} {getattr(m, k)!r}, this scope is {want!r}")
    if not package.VERSION_RE.match(m.version) or m.version.endswith("-dirty"):
        raise Refused(f"bad version {m.version!r}")
    if set(m.files) != set(package.MEMBERS[2:]):
        raise Refused("manifest lists the wrong files")


def _cleanup(written: list[Path], work: Path) -> None:
    for p in written:
        p.unlink(missing_ok=True)
