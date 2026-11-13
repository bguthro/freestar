import hashlib

from seestar_recovery import cli
from seestar_recovery.cli import backup_main
from seestar_recovery.manifest import BackupManifest, PartitionImage


def _bundle(tmp_path):
    data = b"hello rootfs"
    (tmp_path / "rootfs.img").write_bytes(data)
    im = PartitionImage("rootfs", "/dev/mmcblk0p6", "rootfs.img", len(data),
                        hashlib.sha256(data).hexdigest(), "u6", 2048)
    m = BackupManifest("0.1", "2026-11-13T00:00:00Z", "Seestar S50", "aarch64", 512,
                       None, None, [im], [])
    (tmp_path / "manifest.json").write_text(m.to_json())
    return tmp_path


def test_cli_verify_only_ok(tmp_path, capsys):
    assert backup_main(["--verify-only", str(_bundle(tmp_path))]) == 0


def test_cli_verify_only_detects_corruption(tmp_path, capsys):
    b = _bundle(tmp_path)
    (b / "rootfs.img").write_bytes(b"corrupted!!!")
    assert backup_main(["--verify-only", str(b)]) == 1
    assert "rootfs.img" in capsys.readouterr().out


def test_cli_verify_only_missing_manifest(tmp_path, capsys):
    assert backup_main(["--verify-only", str(tmp_path)]) != 0


def test_cli_requires_user(capsys):
    assert backup_main(["--out", "x"]) != 0
    assert "--user" in capsys.readouterr().err


def test_restore_stub_resolves():
    assert callable(cli.restore_main)
