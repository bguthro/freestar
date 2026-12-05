# SPDX-License-Identifier: GPL-3.0-or-later
"""The freestar-release command (Mac side). See os/update/freestar-release."""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import Path

from . import package

REPO = Path(__file__).resolve().parents[3]
DEFAULT_PUB = REPO / "os" / "overlay" / "usr" / "share" / "freestar" / "release-key.pub"


def key_path() -> Path:
    return Path(os.path.expanduser("~/.config/freestar/release-key.pem"))


def keygen(a) -> int:
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    k = key_path()
    if k.exists():
        print(f"error: {k} exists; refusing to replace a release key", file=sys.stderr)
        return 1
    k.parent.mkdir(parents=True, exist_ok=True)
    key = Ed25519PrivateKey.generate()
    pem = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                            serialization.NoEncryption())
    fd = os.open(k, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(pem)
    pub = Path(a.pub)
    pub.parent.mkdir(parents=True, exist_ok=True)
    pub.write_bytes(key.public_key().public_bytes(
        serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo))
    print(f"private key: {k} (back it up; it never goes in the repo)\npublic key: {pub}")
    return 0


def _git(*a: str) -> str:
    return subprocess.run(["git", "-C", str(REPO), *a], capture_output=True, text=True,
                          check=True).stdout.strip()


def build(a) -> int:
    version = a.version or subprocess.run(
        ["sh", "-c", f'. "{REPO}/os/lib.sh"; freestar_version "{REPO}"'],
        capture_output=True, text=True, check=True).stdout.strip()
    mtime = a.mtime if a.mtime is not None else int(_git("show", "-s", "--format=%ct", "HEAD"))
    key = Path(a.key) if a.key else key_path()
    try:
        p = package.build(Path(a.out), version, Path(a.zimage), Path(a.root), key.read_bytes(),
                          mtime=mtime)
    except (OSError, ValueError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    print(p)
    return 0


def verify(a) -> int:
    """The scope's own check (the gate), run here."""
    import tempfile
    from . import gate
    with tempfile.TemporaryDirectory() as d:
        v = gate.check(Path(a.package), Path(a.pub).read_bytes(), Path(d))
    if v.kind != "freestar":
        print(f"FAIL {a.package}: {v.reason}", file=sys.stderr)
        return 1
    print(f"OK {v.manifest.version}")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="freestar-release")
    sub = ap.add_subparsers(dest="cmd", required=True)
    k = sub.add_parser("keygen")
    k.add_argument("--pub", default=str(DEFAULT_PUB))
    b = sub.add_parser("build")
    b.add_argument("--zimage", required=True)
    b.add_argument("--root", required=True)
    b.add_argument("--out", required=True)
    b.add_argument("--version")
    b.add_argument("--mtime", type=int)
    b.add_argument("--key")
    v = sub.add_parser("verify")
    v.add_argument("package")
    v.add_argument("--pub", default=str(DEFAULT_PUB))
    a = ap.parse_args(argv)
    return {"keygen": keygen, "build": build, "verify": verify}[a.cmd](a)
