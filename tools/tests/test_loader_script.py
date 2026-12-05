# SPDX-License-Identifier: GPL-3.0-or-later
"""tools/loader/build-rv1126-loader.sh rebuilds the RV1126 USB loader from
Rockchip's public rkbin, pinned to one commit, and accepts the result only if
its sha256 is the loader every Maskrom operation has used since 2026-12-02."""
import hashlib
import os
import re
import subprocess
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "loader" / "build-rv1126-loader.sh"
KNOWN = "69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2"


def text():
    return SCRIPT.read_text()


def test_loader_script_pins_commit_and_hash():
    t = text()
    assert re.search(r"^RKBIN_COMMIT=[0-9a-f]{40}$", t, re.M)
    assert re.search(rf"^LOADER_SHA256={KNOWN}$", t, re.M)
    assert "git" in t and "sparse-checkout" in t and "RKBOOT/RV1126MINIALL.ini" in t
    assert "bin/rv11/" in t
    assert "rkdeveloptool pack" in t
    assert "MISMATCH" in t


def _verify_only(tmp_path, data: bytes):
    f = tmp_path / "rv1126_loader_v1.16.111.bin"
    f.write_bytes(data)
    env = dict(os.environ, LOADER_VERIFY_ONLY="1", FILE=str(f))
    return subprocess.run(["sh", str(SCRIPT), str(tmp_path)], env=env,
                          capture_output=True, text=True)


def test_loader_script_refuses_wrong_hash(tmp_path):
    r = _verify_only(tmp_path, b"not a loader")
    assert r.returncode == 1
    assert "MISMATCH" in r.stdout


def test_loader_script_accepts_known_loader(tmp_path):
    local = Path.home() / "seestar-loader" / "rv1126_loader_v1.16.111.bin"
    if not local.is_file() or hashlib.sha256(local.read_bytes()).hexdigest() != KNOWN:
        import pytest
        pytest.skip("reference loader not on this machine")
    r = _verify_only(tmp_path, local.read_bytes())
    assert r.returncode == 0
    assert "OK" in r.stdout


def test_loader_script_resolves_out_dir_before_cd():
    # Final review: a relative OUT_DIR was created inside the temp dir after
    # the `cd`, then deleted by the EXIT trap.
    t = text()
    resolve = t.index('OUT=$(mkdir -p "$1" && cd "$1" && pwd)')
    assert resolve < t.index('cd "$work/rkbin"')
