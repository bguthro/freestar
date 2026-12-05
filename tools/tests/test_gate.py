# SPDX-License-Identifier: GPL-3.0-or-later
"""P3 Task 5: the gate verifies and classifies packages before any write."""
import bz2
import hashlib
import io
import os
import sys
import tarfile
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "os" / "update"))

from cryptography.hazmat.primitives import serialization  # noqa: E402
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey  # noqa: E402

from freestar_update import gate, manifest, package  # noqa: E402


def keypair():
    k = Ed25519PrivateKey.generate()
    return (k.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                            serialization.NoEncryption()),
            k.public_key().public_bytes(serialization.Encoding.PEM,
                                        serialization.PublicFormat.SubjectPublicKeyInfo))


PRIV, PUB = keypair()
ZIMAGE = b"\x00" * 36 + b"\x18\x28\x6f\x01" + b"kernel" * 50
ROOT = b"hsqs" + b"r" * 5000


def craft(path, members, trailer=None, mode="w:bz2", sym=None):
    """members: list of (name, bytes). Writes tar + trailer to path."""
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode=mode) as t:
        for name, data in members:
            ti = tarfile.TarInfo(name)
            ti.size = len(data)
            t.addfile(ti, io.BytesIO(data))
        if sym:
            ti = tarfile.TarInfo(sym[0])
            ti.type = sym[1]
            ti.linkname = "/etc/passwd"
            t.addfile(ti)
    path.write_bytes(buf.getvalue() + (package.trailer() if trailer is None else trailer))
    return path


def release(path, *, model="Seestar S50", arch="armhf", files=None, sign_with=PRIV,
            root=ROOT, zimage=ZIMAGE, version="20261205-abcdef0", extra=(), drop=()):
    f = files or {"zImage": hashlib.sha256(zimage).hexdigest(),
                  "root.sqfs": hashlib.sha256(root).hexdigest(),
                  "update_package.sh": hashlib.sha256(package.STUB).hexdigest()}
    mb = manifest.Manifest(version=version, files=f, model=model, arch=arch).to_bytes()
    sig = manifest.sign(mb, sign_with)
    mem = [("manifest.json", mb), ("manifest.sig", sig), ("zImage", zimage), ("root.sqfs", root),
           ("update_package.sh", package.STUB), *extra]
    mem = [m for m in mem if m[0] not in drop]
    return craft(path, mem)


def snapshot(d):
    return {p: p.read_bytes() for p in Path(d).rglob("*") if p.is_file()}


def test_gate_accepts_a_good_release(tmp_path):
    pkg = release(tmp_path / "p.sign")
    v = gate.check(pkg, PUB, tmp_path / "work")
    assert v.kind == "freestar", v.reason
    assert v.manifest.version == "20261205-abcdef0"
    assert v.extracted["zImage"].read_bytes() == ZIMAGE
    assert v.extracted["root.sqfs"].read_bytes() == ROOT
    assert all(p.parent == tmp_path / "work" for p in v.extracted.values())


def test_gate_accepts_a_built_package(tmp_path):
    z, r = tmp_path / "z", tmp_path / "r"
    z.write_bytes(ZIMAGE)
    r.write_bytes(ROOT)
    pkg = package.build(tmp_path / "o", "20261205-abcdef0", z, r, PRIV, mtime=1)
    assert gate.check(pkg, PUB, tmp_path / "work").kind == "freestar"


def bad_cases(tmp_path):
    _, other_pub = keypair()
    other_priv, _ = keypair()
    good = {"zImage": hashlib.sha256(ZIMAGE).hexdigest(),
            "root.sqfs": hashlib.sha256(ROOT).hexdigest(),
            "update_package.sh": hashlib.sha256(package.STUB).hexdigest()}
    yield "bad signature", release(tmp_path / "a", sign_with=other_priv)
    yield "payload hash mismatch", release(tmp_path / "b", root=ROOT + b"x",
                                           files=good)
    yield "missing file", release(tmp_path / "c", drop=("root.sqfs",))
    yield "extra file", release(tmp_path / "c2", extra=(("evil.sh", b"x"),))
    yield "wrong model", release(tmp_path / "d", model="Seestar S30")
    yield "wrong arch", release(tmp_path / "e", arch="arm64")
    yield "bad version", release(tmp_path / "e2", version="../../x")
    yield "trailer, no tar", _raw(tmp_path / "f", b"garbage" * 10 + package.trailer())
    yield "trailer only", _raw(tmp_path / "g", package.trailer())
    yield "truncated", _raw(tmp_path / "h", release(tmp_path / "h0").read_bytes()[:-500] +
                            package.trailer())
    yield "symlink member", craft(tmp_path / "i", [("manifest.json", b"{}")],
                                  sym=("zImage", tarfile.SYMTYPE))
    yield "path traversal", craft(tmp_path / "j", [("../manifest.json", b"{}")])
    yield "gzip not bzip2", release_gz(tmp_path / "k")
    yield "unknown key", release(tmp_path / "l"), other_pub


def _raw(p, b):
    p.write_bytes(b)
    return p


def release_gz(p):
    r = release(p.with_suffix(".x"))
    n, _ = package.split(r)
    data = bz2.decompress(r.read_bytes()[:n])
    import gzip
    p.write_bytes(gzip.compress(data) + package.trailer())
    return p


def test_gate_refuses_before_any_write(tmp_path):
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "keep").write_text("x")
    (tmp_path / "pk").mkdir()
    for case in bad_cases(tmp_path / "pk"):
        name, pkg, *pub = case
        work = tmp_path / ("w-" + name.replace(" ", "_"))
        before = snapshot(outside)
        v = gate.check(pkg, pub[0] if pub else PUB, work)
        assert v.kind != "freestar", name
        assert v.reason, name
        assert v.extracted == {}, name
        assert not work.exists() or not any(work.iterdir()), name
        assert snapshot(outside) == before


def test_gate_refuses_oversized_package(tmp_path, monkeypatch):
    monkeypatch.setattr(gate, "MAX_PACKAGE", 100)
    v = gate.check(release(tmp_path / "p"), PUB, tmp_path / "w")
    assert v.kind == "invalid" and "large" in v.reason


def test_gate_size_cap_is_root_cap_plus_16_mib():
    assert gate.MAX_PACKAGE == 416 * 1024 * 1024


def test_zwo_package_is_refused(tmp_path):
    # ZWO's layout (spec §3): a bzip2 tar holding update_package.sh, then a
    # 128-byte RSA signature. A fixture with no ZWO code in it.
    marker = tmp_path / "ran"
    script = f"#!/bin/sh\ntouch {marker}\n".encode()
    pkg = craft(tmp_path / "zwo.sign", [("update_package.sh", script), ("asiair.deb", b"deb")],
                trailer=os.urandom(128))
    v = gate.check(pkg, PUB, tmp_path / "w")
    assert v.kind == "zwo"
    assert "ZWO" in v.reason
    assert v.extracted == {}
    assert not marker.exists()


def test_random_trailer_garbage_is_invalid(tmp_path):
    v = gate.check(_raw(tmp_path / "x", os.urandom(4000)), PUB, tmp_path / "w")
    assert v.kind == "invalid"
