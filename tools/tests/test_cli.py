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


# --- restore CLI -----------------------------------------------------------
from types import SimpleNamespace

from seestar_recovery.discover import DeviceProfile, Partition


class _Runner:
    def __init__(self):
        self.calls = []

    def run(self, *a, **k):
        self.calls.append((a, k))
        raise AssertionError("runner must not be used for writes")


def _patch_device(monkeypatch):
    parts = [Partition(1, "/dev/mmcblk0p1", "", "uboot", "u1", "", 1 << 20, 64),
             Partition(6, "/dev/mmcblk0p6", "", "rootfs", "u6", "ext4", 1 << 20, 2048)]
    prof = DeviceProfile("Seestar S50", "aarch64", "/dev/mmcblk0", "/dev/mmcblk0p5",
                         True, 2048, 512, parts)
    runner = _Runner()
    monkeypatch.setattr(cli, "_connect", lambda host, user: (runner, prof))
    return runner


def test_restore_cli_dry_run_lists_actions(tmp_path, monkeypatch, capsys):
    b = _bundle(tmp_path)
    runner = _patch_device(monkeypatch)
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run"])
    out = capsys.readouterr().out
    assert rc == 0
    assert "rootfs" in out and "/dev/mmcblk0p6" in out
    assert runner.calls == []


def test_restore_cli_requires_confirmation(tmp_path, monkeypatch, capsys):
    import io
    b = _bundle(tmp_path)
    runner = _patch_device(monkeypatch)
    called = []
    monkeypatch.setattr("seestar_recovery.restore.restore_via_ssh",
                        lambda *a, **k: called.append(1))
    monkeypatch.setattr("sys.stdin", io.StringIO("no\n"))
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs"])
    assert rc != 0
    assert called == [] and runner.calls == []


def test_restore_cli_yes_dispatches_ssh(tmp_path, monkeypatch):
    b = _bundle(tmp_path)
    _patch_device(monkeypatch)
    seen = {}
    monkeypatch.setattr("seestar_recovery.restore.restore_via_ssh",
                        lambda runner, actions, root_dev, **k: seen.update(
                            n=len(actions), root=root_dev, k=k))
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes"]) == 0
    assert seen["n"] == 1 and seen["root"] == "/dev/mmcblk0p5"


def test_restore_cli_plan_error_is_clean(tmp_path, monkeypatch, capsys):
    b = _bundle(tmp_path)
    _patch_device(monkeypatch)
    assert cli.restore_main(["--bundle", str(b), "--targets", "nope", "--yes"]) == 1
    assert "refused" in capsys.readouterr().err


# --- safety-wiring tests (fix round 1) ---------------------------------------
def _bundle2(tmp_path):
    ims = []
    for name, dev, fn, data, uuid, start in [
            ("rootfs", "/dev/mmcblk0p6", "rootfs.img", b"hello rootfs", "u6", 2048),
            ("uboot", "/dev/mmcblk0p1", "uboot.img", b"uboot-bytes", "u1", 64)]:
        (tmp_path / fn).write_bytes(data)
        ims.append(PartitionImage(name, dev, fn, len(data),
                                  hashlib.sha256(data).hexdigest(), uuid, start))
    m = BackupManifest("0.1", "2026-11-13T00:00:00Z", "Seestar S50", "aarch64", 512,
                       None, None, ims, [])
    (tmp_path / "manifest.json").write_text(m.to_json())
    return tmp_path


def _patch_device2(monkeypatch):
    parts = [Partition(1, "/dev/mmcblk0p1", "", "uboot", "u1", "", 1 << 20, 64),
             Partition(6, "/dev/mmcblk0p6", "", "rootfs", "u6", "ext4", 1 << 20, 2048)]
    prof = DeviceProfile("Seestar S50", "aarch64", "/dev/mmcblk0", "/dev/mmcblk0p5",
                         True, 2048, 512, parts)
    runner = _Runner()
    monkeypatch.setattr(cli, "_connect", lambda host, user: (runner, prof))
    seen = {"plan": [], "ssh": [], "usb": []}
    import seestar_recovery.restore as R
    real_plan = R.plan_restore

    def plan(manifest, profile, targets, **k):
        seen["plan"].append((list(targets), k))
        return real_plan(manifest, profile, targets, **k)
    monkeypatch.setattr(R, "plan_restore", plan)
    monkeypatch.setattr(R, "restore_via_ssh",
                        lambda runner, actions, root_dev, **k: seen["ssh"].append(
                            (actions, root_dev, k)))
    import seestar_recovery.rkdeveloptool as K
    monkeypatch.setattr(K, "RockusbTool", lambda *a, **k: "TOOL")
    monkeypatch.setattr(K, "restore_via_rockusb",
                        lambda *a, **k: seen["usb"].append((a, k)))
    return prof, seen


def test_restore_cli_ssh_wiring_no_bootloader_flag(tmp_path, monkeypatch):
    b = _bundle2(tmp_path)
    prof, seen = _patch_device2(monkeypatch)
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes"]) == 0
    (_, root_dev, k), = seen["ssh"]
    assert root_dev == prof.root_dev
    assert k["bootloader_dev"] == "/dev/mmcblk0p1"
    assert k["allow_bootloader"] is False
    assert seen["plan"][0][1]["allow_bootloader"] is False


def test_restore_cli_ssh_wiring_with_bootloader_flag(tmp_path, monkeypatch):
    b = _bundle2(tmp_path)
    prof, seen = _patch_device2(monkeypatch)
    assert cli.restore_main(["--bundle", str(b), "--targets", "uboot", "--yes",
                             "--i-understand-bootloader-risk"]) == 0
    (_, _, k), = seen["ssh"]
    assert k["bootloader_dev"] == "/dev/mmcblk0p1"
    assert k["allow_bootloader"] is True
    assert seen["plan"][0][1]["allow_bootloader"] is True


def test_restore_cli_all_excludes_uboot_unless_flag(tmp_path, monkeypatch):
    b = _bundle2(tmp_path)
    _, seen = _patch_device2(monkeypatch)
    assert cli.restore_main(["--bundle", str(b), "--targets", "all", "--dry-run"]) == 0
    assert "uboot" not in seen["plan"][0][0] and "rootfs" in seen["plan"][0][0]
    assert cli.restore_main(["--bundle", str(b), "--targets", "all", "--dry-run",
                             "--i-understand-bootloader-risk"]) == 0
    assert "uboot" in seen["plan"][1][0]


def test_restore_cli_usb_dispatch(tmp_path, monkeypatch):
    b = _bundle2(tmp_path)
    prof, seen = _patch_device2(monkeypatch)
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes",
                             "--via", "usb"]) == 0
    assert seen["ssh"] == []
    (a, k), = seen["usb"]
    tool, actions, profile, bundle = a
    assert tool == "TOOL" and profile is prof and bundle == b
    assert [x.name for x in actions] == ["rootfs"]
    assert k["allow_bootloader"] is False


def test_restore_cli_foreign_flag_threaded_and_default_refuses(tmp_path, monkeypatch, capsys):
    b = _bundle2(tmp_path)
    prof, seen = _patch_device2(monkeypatch)
    prof.model = "Other"
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run"]) == 1
    assert "different device" in capsys.readouterr().err
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run",
                             "--i-understand-foreign-device"]) == 0
    assert seen["plan"][-1][1]["allow_foreign"] is True


def test_restore_cli_no_bootloader_partition_refused_unless_flag(tmp_path, monkeypatch, capsys):
    b = _bundle2(tmp_path)
    prof, seen = _patch_device2(monkeypatch)
    prof.partitions = [p for p in prof.partitions if p.partlabel != "uboot"]
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes"]) == 1
    assert "no recognizable bootloader" in capsys.readouterr().err
    assert seen["ssh"] == []
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes",
                             "--i-understand-bootloader-risk"]) == 0


def test_restore_cli_passes_valid_devs(tmp_path, monkeypatch):
    b = _bundle2(tmp_path)
    prof, seen = _patch_device2(monkeypatch)
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes"]) == 0
    assert seen["ssh"][0][2]["valid_devs"] == {"/dev/mmcblk0p1", "/dev/mmcblk0p6"}
