"""--compress: per-image zstd bundles (`<name>.img.zst`)."""
import hashlib
import shutil
from collections import namedtuple

import pytest

from freestar_recovery import cli, compress
from freestar_recovery.backup import run_backup, run_backup_usb
from freestar_recovery.compress import CompressError, compress_image, decompress_image
from freestar_recovery.manifest import BackupManifest, PartitionImage, verify_images
from freestar_recovery.restore import RestoreError, plan_restore
from test_backup import _LOADER, BackupFake, FakeRockusb, _profile
from test_restore import _img, _manifest
from test_restore import _profile as _restore_profile

needs_zstd = pytest.mark.skipif(shutil.which("zstd") is None, reason="zstd not installed")

DATA = bytes(range(256)) * 64  # 16 KiB, compressible


def _raw(tmp_path, name="pi", data=DATA):
    (tmp_path / f"{name}.img").write_bytes(data)
    return _img(name, data)


def _zst(tmp_path, name="pi", data=DATA):
    return compress_image(tmp_path, _raw(tmp_path, name, data))


# --- compress / decompress ---------------------------------------------------

@needs_zstd
def test_compress_image_replaces_raw_and_records_both_hashes(tmp_path):
    im = _zst(tmp_path)
    assert im.filename == "pi.img.zst" and im.compression == "zstd"
    assert not (tmp_path / "pi.img").exists()
    zf = tmp_path / "pi.img.zst"
    assert im.stored_sha256 == hashlib.sha256(zf.read_bytes()).hexdigest()
    assert im.sha256 == hashlib.sha256(DATA).hexdigest() and im.size_bytes == len(DATA)
    assert zf.stat().st_size < len(DATA)


@needs_zstd
def test_compress_round_trip_failure_keeps_raw(tmp_path, monkeypatch):
    raw = _raw(tmp_path)
    monkeypatch.setattr(compress, "_hash_decompressed", lambda p: ("0" * 64, len(DATA)))
    with pytest.raises(CompressError, match="round-trip"):
        compress_image(tmp_path, raw)
    assert (tmp_path / "pi.img").read_bytes() == DATA
    assert not (tmp_path / "pi.img.zst").exists()


@needs_zstd
def test_decompress_image(tmp_path):
    _zst(tmp_path)
    sha, size = decompress_image(tmp_path / "pi.img.zst", tmp_path / "out.img")
    assert (tmp_path / "out.img").read_bytes() == DATA
    assert sha == hashlib.sha256(DATA).hexdigest() and size == len(DATA)


def test_manifest_without_compression_fields_loads(tmp_path):
    m = _manifest(_img("pi", DATA))
    text = m.to_json().replace('"compression": null,', "").replace('"stored_sha256": null,', "")
    assert "compression" not in text
    back = BackupManifest.from_json(text)
    assert back.partitions[0].compression is None and back.partitions[0].stored_sha256 is None


# --- backup ------------------------------------------------------------------

@needs_zstd
def test_ssh_backup_compress(tmp_path):
    m = run_backup(BackupFake(), _profile(), tmp_path, compress=True)
    imgs = [m.preamble, m.backup_gpt, *m.partitions]
    assert all(i.filename.endswith(".img.zst") and i.compression == "zstd" for i in imgs)
    assert not list(tmp_path.glob("*.img"))
    assert verify_images(m, tmp_path) == []
    assert verify_images(m, tmp_path, deep=True) == []


def test_usb_backup_compress_wiring(tmp_path, monkeypatch):
    import freestar_recovery.backup as B
    monkeypatch.setattr(B, "_sha256_file", lambda p: "ab" * 32)  # the fake's images are GB-sized sparse files
    seen = []

    def fake(d, im, **kw):
        seen.append(im.name)
        return im
    monkeypatch.setattr(B, "compress_image", fake)
    m = run_backup_usb(FakeRockusb(), tmp_path, loader=_LOADER, compress=True)
    assert seen == [i.name for i in (m.preamble, m.backup_gpt, *m.partitions)]


def test_backup_cli_compress_needs_zstd(tmp_path, monkeypatch, capsys):
    monkeypatch.setattr(compress.shutil, "which", lambda _: None)
    assert cli.backup_main(["--user", "pi", "--out", str(tmp_path), "--compress"]) == 2
    assert "zstd" in capsys.readouterr().err


# --- verify ------------------------------------------------------------------

@needs_zstd
def test_verify_detects_damaged_compressed_file(tmp_path):
    im = _zst(tmp_path)
    zf = tmp_path / im.filename
    b = bytearray(zf.read_bytes())
    b[-1] ^= 0xFF
    zf.write_bytes(bytes(b))
    probs = verify_images(_manifest(im), tmp_path)
    assert probs and "pi.img.zst" in probs[0]


@needs_zstd
def test_verify_deep_detects_wrong_raw_hash(tmp_path):
    im = _zst(tmp_path)
    im.sha256 = "0" * 64  # compressed file intact, but not the recorded content
    m = _manifest(im)
    assert verify_images(m, tmp_path) == []
    assert "content" in verify_images(m, tmp_path, deep=True)[0]


@needs_zstd
def test_cli_verify_only_deep(tmp_path, capsys):
    im = _zst(tmp_path)
    (tmp_path / "manifest.json").write_text(_manifest(im).to_json())
    assert cli.backup_main(["--verify-only", str(tmp_path), "--deep"]) == 0


# --- restore -----------------------------------------------------------------

@needs_zstd
def test_plan_restore_decompresses_into_scratch(tmp_path):
    b, s = tmp_path / "b", tmp_path / "s"
    b.mkdir(), s.mkdir()
    im = _zst(b, data=b"p" * 1024)
    acts = plan_restore(_manifest(im), _restore_profile(), ["pi"], bundle_dir=b, scratch_dir=s)
    assert acts[0].image_path.parent == s and acts[0].image_path.read_bytes() == b"p" * 1024
    assert acts[0].size_bytes == 1024


@needs_zstd
def test_plan_restore_compressed_needs_scratch(tmp_path):
    im = _zst(tmp_path, data=b"p" * 1024)
    with pytest.raises(RestoreError, match="scratch"):
        plan_restore(_manifest(im), _restore_profile(), ["pi"], bundle_dir=tmp_path)


@needs_zstd
def test_plan_restore_refuses_damaged_compressed_file(tmp_path):
    b, s = tmp_path / "b", tmp_path / "s"
    b.mkdir(), s.mkdir()
    im = _zst(b, data=b"p" * 1024)
    (b / im.filename).write_bytes(b"garbage")
    with pytest.raises(RestoreError, match="sha256"):
        plan_restore(_manifest(im), _restore_profile(), ["pi"], bundle_dir=b, scratch_dir=s)


@needs_zstd
def test_plan_restore_refuses_wrong_decompressed_content(tmp_path):
    b, s = tmp_path / "b", tmp_path / "s"
    b.mkdir(), s.mkdir()
    im = _zst(b, data=b"p" * 1024)
    im.sha256 = "0" * 64
    with pytest.raises(RestoreError, match="decompressed"):
        plan_restore(_manifest(im), _restore_profile(), ["pi"], bundle_dir=b, scratch_dir=s)


@needs_zstd
def test_plan_restore_checks_free_space_first(tmp_path, monkeypatch):
    b, s = tmp_path / "b", tmp_path / "s"
    b.mkdir(), s.mkdir()
    im = _zst(b, data=b"p" * 1024)
    import freestar_recovery.restore as R
    monkeypatch.setattr(R.shutil, "disk_usage", lambda p: namedtuple("U", "total used free")(0, 0, 100))
    with pytest.raises(RestoreError, match="free"):
        plan_restore(_manifest(im), _restore_profile(), ["pi"], bundle_dir=b, scratch_dir=s)
    assert not list(s.iterdir())


@needs_zstd
def test_plan_restore_dry_run_does_not_decompress(tmp_path):
    b, s = tmp_path / "b", tmp_path / "s"
    b.mkdir(), s.mkdir()
    im = _zst(b, data=b"p" * 1024)
    acts = plan_restore(_manifest(im), _restore_profile(), ["pi"], bundle_dir=b, scratch_dir=s,
                        decompress=False)
    assert acts[0].image_path == b / "pi.img.zst" and not list(s.iterdir())


@needs_zstd
def test_restore_cli_scratch_outlives_planning_and_is_removed(tmp_path, monkeypatch):
    b, s = tmp_path / "b", tmp_path / "s"
    b.mkdir(), s.mkdir()
    im = _zst(b, data=b"p" * 1024)
    (b / "manifest.json").write_text(_manifest(im).to_json())
    import freestar_recovery.restore as R
    seen = {}
    monkeypatch.setattr(cli, "_connect", lambda host, user: (object(), _restore_profile()))

    def fake_write(runner, actions, **kw):
        seen["data"] = actions[0].image_path.read_bytes()  # still there at write time
        seen["path"] = actions[0].image_path
    monkeypatch.setattr(R, "restore_via_ssh", fake_write)
    assert cli.restore_main(["--bundle", str(b), "--targets", "pi", "--yes",
                             "--scratch-dir", str(s)]) == 0
    assert seen["data"] == b"p" * 1024 and seen["path"].parent.parent == s
    assert not seen["path"].exists()  # cleaned up afterwards
