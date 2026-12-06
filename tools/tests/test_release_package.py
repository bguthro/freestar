# SPDX-License-Identifier: GPL-3.0-or-later
"""P3 Task 4: Freestar release packages (os/update/freestar_update)."""
import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "os" / "update"))

from cryptography.hazmat.primitives import serialization  # noqa: E402
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey  # noqa: E402

from freestar_update import manifest, package  # noqa: E402

FILES = {"zImage": "a" * 64, "root.sqfs": "b" * 64}


def keypair():
    k = Ed25519PrivateKey.generate()
    priv = k.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                           serialization.NoEncryption())
    pub = k.public_key().public_bytes(serialization.Encoding.PEM,
                                      serialization.PublicFormat.SubjectPublicKeyInfo)
    return priv, pub


def test_manifest_roundtrip_and_canonical():
    m = manifest.Manifest(version="20261205-abcdef0", files=FILES)
    b = m.to_bytes()
    assert b.endswith(b"\n") and b", " not in b and b": " not in b
    d = json.loads(b)
    assert list(d) == sorted(d)
    assert d == {"arch": "armhf", "files": FILES, "format": 1, "kernel_release": "4.19.111",
                 "model": "Seestar S50", "version": "20261205-abcdef0"}
    assert manifest.Manifest.from_bytes(b) == m


def test_manifest_from_bytes_rejects_garbage():
    for bad in (b"", b"{", b"[]", b'{"format":2}'):
        with pytest.raises(ValueError):
            manifest.Manifest.from_bytes(bad)


def test_sign_verify_and_tamper():
    priv, pub = keypair()
    _, other = keypair()
    data = manifest.Manifest(version="v", files=FILES).to_bytes()
    sig = manifest.sign(data, priv)
    assert manifest.verify(data, sig, pub)
    assert not manifest.verify(data[:-2] + b"x\n", sig, pub)
    assert not manifest.verify(data, sig, other)
    assert not manifest.verify(data, b"short", pub)
    assert not manifest.verify(data, sig, b"not a key")


def payloads(tmp_path):
    z = tmp_path / "zImage"
    z.write_bytes(b"\x00" * 36 + b"\x18\x28\x6f\x01" + b"kernel" * 100)
    r = tmp_path / "root.sqfs"
    r.write_bytes(b"hsqs" + os.urandom(4096))
    return z, r


def build(tmp_path, out, priv, version="20261205-abcdef0"):
    z, r = payloads(tmp_path)
    return package.build(out, version, z, r, priv, mtime=1764892800)


def test_package_layout(tmp_path):
    priv, pub = keypair()
    z, r = payloads(tmp_path)
    p = package.build(tmp_path / "out", "20261205-abcdef0", z, r, priv, mtime=1764892800)
    assert p.name == "freestar-20261205-abcdef0.iscope.sign"
    n, trailer = package.split(p)
    assert len(trailer) == package.TRAILER_LEN == 128
    assert trailer.startswith(package.TRAILER_MAGIC) and trailer == package.trailer()
    assert n == p.stat().st_size - 128
    with tarfile.open(fileobj=io.BytesIO(p.read_bytes()[:n]), mode="r:bz2") as t:
        members = t.getmembers()
        assert [m.name for m in members] == ["manifest.json", "manifest.sig", "zImage",
                                             "root.sqfs", "update_package.sh"]
        for m in members:
            assert m.isfile() and m.uid == 0 and m.gid == 0 and m.mtime == 1764892800
            assert m.mode == (0o755 if m.name == "update_package.sh" else 0o644)
        mb = t.extractfile("manifest.json").read()
        assert manifest.verify(mb, t.extractfile("manifest.sig").read(), pub)
        m = manifest.Manifest.from_bytes(mb)
        assert m.files == {"zImage": hashlib.sha256(z.read_bytes()).hexdigest(),
                           "root.sqfs": hashlib.sha256(r.read_bytes()).hexdigest(),
                           "update_package.sh": hashlib.sha256(
                               t.extractfile("update_package.sh").read()).hexdigest()}
        stub = t.extractfile("update_package.sh").read().decode()
        assert "only on a Freestar scope" in stub and "exit 1" in stub


def test_package_is_reproducible(tmp_path):
    priv, _ = keypair()
    z, r = payloads(tmp_path)
    a = package.build(tmp_path / "a", "v1", z, r, priv, mtime=1)
    b = package.build(tmp_path / "b", "v1", z, r, priv, mtime=1)
    assert a.read_bytes() == b.read_bytes()


def test_split_rejects_short_file(tmp_path):
    f = tmp_path / "x"
    f.write_bytes(b"x" * 127)
    with pytest.raises(ValueError):
        package.split(f)


def test_build_refuses_bad_version(tmp_path):
    priv, _ = keypair()
    z, r = payloads(tmp_path)
    for v in ("", "../x", "a b", "v1-dirty"):
        with pytest.raises(ValueError):
            package.build(tmp_path / "o", v, z, r, priv, mtime=1)


# --- the version string ------------------------------------------------------

def git(d, *a, **env):
    subprocess.run(["git", "-C", str(d), *a], check=True, capture_output=True,
                   env=dict(os.environ, **env))


def test_version_from_git_tags(tmp_path):
    """0.MINOR.PATCH from the newest v*.*.* tag: exactly 0.3.0 on the tagged
    commit, 0.3.0-<commits since>-g<sha7> after it, 0.0.0-<count>-g<sha7>
    before any tag, -dirty for a changed tree. Commit-derived, so a rebuild
    of a commit gives the same version."""
    d = tmp_path / "repo"
    d.mkdir()
    git(d, "init", "-q")
    ident = ("-c", "user.name=t", "-c", "user.email=t@example.invalid")
    when = "2026-11-30T23:30:00+00:00"

    def commit(n):
        (d / "f").write_text(n)
        git(d, "add", "f")
        git(d, *ident, "commit", "-q", "-m", n, GIT_COMMITTER_DATE=when, GIT_AUTHOR_DATE=when)

    def sha():
        return subprocess.run(["git", "-C", str(d), "rev-parse", "--short=7", "HEAD"],
                              capture_output=True, text=True).stdout.strip()

    v = lambda: subprocess.run(["sh", "-c", f'. "{REPO}/os/lib.sh"; freestar_version "{d}"'],
                               capture_output=True, text=True, check=True).stdout.strip()
    commit("1")
    assert v() == f"0.0.0-1-g{sha()}"          # no tag yet
    git(d, "tag", "release-notes")             # not a version tag: ignored
    assert v() == f"0.0.0-1-g{sha()}"
    git(d, "tag", "v0.3.0")
    assert v() == "0.3.0"                      # on the tag, plain
    commit("2")
    assert v() == f"0.3.0-1-g{sha()}"
    commit("3")
    assert v() == f"0.3.0-2-g{sha()}"
    git(d, "tag", "v0.3.1")
    assert v() == "0.3.1"
    (d / "f").write_text("changed")
    assert v() == "0.3.1-dirty"                # a dirty tree is never a release
    epoch = subprocess.run(["sh", "-c", f'. "{REPO}/os/lib.sh"; freestar_commit_time "{d}"'],
                           capture_output=True, text=True, check=True).stdout.strip()
    assert epoch == "1796081400"


def test_every_version_form_is_accepted_by_the_package_gate():
    from freestar_update import package
    for v in ("0.3.0", "0.3.0-14-gf299622", "0.0.0-271-gf299622", "0.3.0-rc1", "20261205-f299622"):
        assert package.VERSION_RE.match(v), v


def test_build_sh_uses_commit_version():
    s = (REPO / "os" / "build.sh").read_text()
    assert 'freestar_version "$here"' in s
    assert "date -u +%Y%m%d" not in s


# --- byte-reproducible roots (Step 4b) -----------------------------------------

def test_build_strips_nondeterministic_files(tmp_path):
    root = tmp_path / "root"
    files = ["etc/machine-id", "var/lib/dbus/machine-id", "etc/ssh/ssh_host_ed25519_key",
             "var/cache/ldconfig/aux-cache", "var/log/apt/history.log", "var/log/dpkg.log",
             "var/cache/apt/pkgcache.bin", "var/cache/apt/srcpkgcache.bin",
             "usr/lib/python3/dist-packages/x/__pycache__/m.cpython-313.pyc",
             "var/cache/debconf/templates.dat-old", "etc/keep.conf"]
    for f in files:
        (root / f).parent.mkdir(parents=True, exist_ok=True)
        (root / f).write_text("data")
    subprocess.run(["sh", "-c", f'. "{REPO}/os/lib.sh"; strip_nondeterminism "{root}"'], check=True)
    assert (root / "etc/machine-id").read_text() == ""
    assert (root / "etc/keep.conf").exists()
    assert (root / "var/log").is_dir() and not any((root / "var/log").rglob("*.log"))
    for f in files[1:-1]:
        assert not (root / f).exists(), f


def test_build_sh_pins_squashfs_times():
    s = (REPO / "os" / "build.sh").read_text()
    assert 'strip_nondeterminism "$1"' in s
    # mksquashfs takes every time from SOURCE_DATE_EPOCH, and refuses
    # -all-time/-mkfs-time alongside it (OBSERVED 2026-12-05).
    cmd = next(l for l in s.splitlines() if l.startswith("mksquashfs "))
    assert "export SOURCE_DATE_EPOCH=" in s and "-all-time" not in cmd and "-mkfs-time" not in cmd


# --- the freestar-release command ---------------------------------------------

RELEASE = REPO / "os" / "update" / "freestar-release"


def cli(*a, home):
    return subprocess.run([sys.executable, str(RELEASE), *a], capture_output=True, text=True,
                          env=dict(os.environ, HOME=str(home)))


def test_release_cli_keygen_build_verify(tmp_path):
    home = tmp_path / "home"
    pub = tmp_path / "release-key.pub"
    r = cli("keygen", "--pub", str(pub), home=home)
    assert r.returncode == 0, r.stderr
    key = home / ".config" / "freestar" / "release-key.pem"
    assert key.stat().st_mode & 0o777 == 0o600
    assert pub.read_text().startswith("-----BEGIN PUBLIC KEY-----")
    # never overwrites an existing key
    assert cli("keygen", "--pub", str(pub), home=home).returncode != 0
    z, root = payloads(tmp_path)
    r = cli("build", "--zimage", str(z), "--root", str(root), "--out", str(tmp_path / "o"),
            "--version", "20261205-abcdef0", "--mtime", "5", home=home)
    assert r.returncode == 0, r.stderr
    pkg = tmp_path / "o" / "freestar-20261205-abcdef0.iscope.sign"
    assert pkg.exists()
    r = cli("verify", str(pkg), "--pub", str(pub), home=home)
    assert r.returncode == 0 and "OK 20261205-abcdef0" in r.stdout, r.stdout + r.stderr
    _, other = keypair()
    (tmp_path / "other.pub").write_bytes(other)
    assert cli("verify", str(pkg), "--pub", str(tmp_path / "other.pub"), home=home).returncode != 0
