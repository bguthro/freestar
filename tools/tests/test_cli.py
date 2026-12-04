import hashlib
from pathlib import Path

from freestar_recovery import cli
from freestar_recovery.cli import backup_main
from freestar_recovery.manifest import BackupManifest, PartitionImage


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

from freestar_recovery.discover import DeviceProfile, Partition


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
    monkeypatch.setattr("freestar_recovery.restore.restore_via_ssh",
                        lambda *a, **k: called.append(1))
    monkeypatch.setattr("sys.stdin", io.StringIO("no\n"))
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs"])
    assert rc != 0
    assert called == [] and runner.calls == []


def test_restore_cli_yes_dispatches_ssh(tmp_path, monkeypatch):
    b = _bundle(tmp_path)
    _patch_device(monkeypatch)
    seen = {}
    monkeypatch.setattr("freestar_recovery.restore.restore_via_ssh",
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
    import freestar_recovery.restore as R
    real_plan = R.plan_restore

    def plan(manifest, profile, targets, **k):
        seen["plan"].append((list(targets), k))
        return real_plan(manifest, profile, targets, **k)
    monkeypatch.setattr(R, "plan_restore", plan)
    monkeypatch.setattr(R, "restore_via_ssh",
                        lambda runner, actions, root_dev, **k: seen["ssh"].append(
                            (actions, root_dev, k)))
    import freestar_recovery.rkdeveloptool as K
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
    ldr = _ldr(tmp_path)
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes",
                             "--via", "usb", "--loader", str(ldr)]) == 0
    assert seen["ssh"] == []
    (a, k), = seen["usb"]
    assert k["loader"] == ldr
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


# --- M0.5 Task 6: --via usb backup / --offline restore -----------------------
import struct as _struct
import uuid as _uuid


def _tiny_gpt(entries):
    g = bytearray(34 * 512)  # tiny and in-memory
    g[512:520] = b"EFI PART"
    _struct.pack_into("<QII", g, 512 + 72, 2, 128, 128)
    _struct.pack_into("<Q", g, 512 + 32, 99999)
    for i, (name, first, last) in enumerate(entries):
        o = 1024 + i * 128
        g[o:o + 16] = b"\x01" * 16
        g[o + 16:o + 32] = _uuid.UUID(int=i + 1).bytes_le
        _struct.pack_into("<QQ", g, o + 32, first, last)
        g[o + 56:o + 56 + 2 * len(name)] = name.encode("utf-16-le")
    return bytes(g)


_OFFLINE_GPT = _tiny_gpt([("uboot", 0x40, 0x7FF), ("rootfs", 0x800, 0xFFF)])
_U1 = str(_uuid.UUID(int=1))
_U2 = str(_uuid.UUID(int=2))


def _offline_bundle(tmp_path, rootfs_uuid=_U2):
    b = _bundle2(tmp_path)
    m = BackupManifest.from_json((b / "manifest.json").read_text())
    for im in m.partitions:
        im.partuuid = {"uboot": _U1, "rootfs": rootfs_uuid}[im.name]
        im.start_sector = {"uboot": 0x40, "rootfs": 0x800}[im.name]
    (b / "manifest.json").write_text(m.to_json())
    return b


def _ldr(tmp_path):
    f = tmp_path / "rv1126_loader.bin"
    f.write_bytes(b"loader")
    return f


class _StubTool:
    def __init__(self, gpt=_OFFLINE_GPT, present=True, sectors=100000):
        self.gpt, self.present, self.calls = gpt, present, []
        self.sectors = sectors

    def is_available(self):
        return True

    def prepare_maskrom(self, loader, timeout_s=60):
        self.calls.append("prepare")
        if not self.present:
            from freestar_recovery.restore import RestoreError
            raise RestoreError("no Rockchip device found; hold the reset button")
        return self.sectors

    def read_gpt(self):
        self.calls.append("gpt")
        return self.gpt

    def write_partition(self, *a):
        raise AssertionError("dry run must not write")


def test_backup_cli_via_usb(tmp_path, monkeypatch):
    import freestar_recovery.backup as B
    import freestar_recovery.rkdeveloptool as K
    tool = _StubTool()
    seen = {}
    monkeypatch.setattr(K, "RockusbTool", lambda *a, **k: tool)

    def fake_usb(t, out, *, loader, profile=None, include_data=False, compress=False):
        seen["usb"] = (t, Path(out), include_data, loader)
        return BackupManifest("0.1", "2026-11-13T00:00:00Z", "", "", 512,
                              None, None, [], [])

    def no_ssh(*a, **k):
        raise AssertionError("SSH run_backup must not be used")
    monkeypatch.setattr(B, "run_backup_usb", fake_usb)
    monkeypatch.setattr(B, "run_backup", no_ssh)
    ldr = _ldr(tmp_path)
    assert backup_main(["--via", "usb", "--out", str(tmp_path), "--loader", str(ldr)]) == 0
    assert seen["usb"] == (tool, tmp_path, False, ldr)
    assert (tmp_path / "manifest.json").is_file()


def test_backup_cli_via_usb_no_device(tmp_path, monkeypatch, capsys):
    import freestar_recovery.rkdeveloptool as K
    monkeypatch.setattr(K, "RockusbTool", lambda *a, **k: _StubTool(present=False))
    assert backup_main(["--via", "usb", "--out", str(tmp_path),
                        "--loader", str(_ldr(tmp_path))]) == 1
    assert "no Rockchip device" in capsys.readouterr().err
    assert not (tmp_path / "manifest.json").exists()


def _patch_offline(monkeypatch, tool):
    import freestar_recovery.restore as R
    import freestar_recovery.rkdeveloptool as K
    monkeypatch.setattr(K, "RockusbTool", lambda *a, **k: tool)

    def no_ssh(*a, **k):
        raise AssertionError("SSH discovery must not be used offline")
    monkeypatch.setattr(cli, "_connect", no_ssh)
    seen = []
    real_plan = R.plan_restore

    def plan(manifest, profile, targets, **k):
        seen.append((profile, k))
        return real_plan(manifest, profile, targets, **k)
    monkeypatch.setattr(R, "plan_restore", plan)
    monkeypatch.setattr(K, "restore_via_rockusb",
                        lambda *a, **k: (_ for _ in ()).throw(AssertionError("no writes")))
    return seen


def test_restore_cli_usb_offline_plans_from_gpt(tmp_path, monkeypatch, capsys):
    b = _offline_bundle(tmp_path)
    tool = _StubTool()
    seen = _patch_offline(monkeypatch, tool)
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run",
                           "--via", "usb", "--offline", "--loader", str(_ldr(tmp_path))])
    cap = capsys.readouterr()
    assert rc == 0, cap.err
    (profile, k), = seen
    assert [p.partlabel for p in profile.partitions] == ["uboot", "rootfs"]
    assert profile.partitions[1].start_sector == 0x800
    assert k["allow_foreign"] is True
    assert tool.calls == ["prepare", "gpt"]  # Maskrom + loader before the GPT read
    assert "WARNING" in cap.err and "model/arch" in cap.err


def test_restore_cli_offline_partuuid_mismatch_refused(tmp_path, monkeypatch, capsys):
    b = _offline_bundle(tmp_path, rootfs_uuid="someone-elses")
    _patch_offline(monkeypatch, _StubTool())
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run",
                           "--via", "usb", "--offline", "--loader", str(_ldr(tmp_path))])
    assert rc == 1
    assert "partuuid mismatch" in capsys.readouterr().err


def test_restore_cli_offline_yes_requires_explicit_ack(tmp_path, monkeypatch, capsys):
    b = _offline_bundle(tmp_path)
    tool = _StubTool()
    _patch_offline(monkeypatch, tool)
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--yes",
                           "--via", "usb", "--offline", "--loader", str(_ldr(tmp_path))])
    cap = capsys.readouterr()
    assert rc == 2
    assert "--i-understand-foreign-device" in cap.err and "WARNING" in cap.err
    assert tool.calls == []  # refused before touching the device
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run", "--yes",
                           "--via", "usb", "--offline", "--i-understand-foreign-device",
                           "--loader", str(_ldr(tmp_path))])
    assert rc == 0


def test_restore_cli_offline_bad_gpt_clean_error(tmp_path, monkeypatch, capsys):
    b = _offline_bundle(tmp_path)
    _patch_offline(monkeypatch, _StubTool(gpt=b"\0" * 17408))
    rc = cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--dry-run",
                           "--via", "usb", "--offline", "--loader", str(_ldr(tmp_path))])
    cap = capsys.readouterr()
    assert rc == 1 and "GPT" in cap.err and "Traceback" not in cap.err


def test_backup_cli_usb_bad_gpt_clean_error(tmp_path, monkeypatch, capsys):
    import freestar_recovery.rkdeveloptool as K
    monkeypatch.setattr(K, "RockusbTool", lambda *a, **k: _StubTool(gpt=b"\0" * 17408))
    assert backup_main(["--via", "usb", "--out", str(tmp_path),
                        "--loader", str(_ldr(tmp_path))]) == 1
    assert "GPT" in capsys.readouterr().err


def test_restore_cli_offline_requires_usb(tmp_path, capsys):
    b = _bundle2(tmp_path)
    assert cli.restore_main(["--bundle", str(b), "--offline"]) == 2
    assert "--via usb" in capsys.readouterr().err


def test_backup_cli_usb_requires_loader(tmp_path, capsys):
    assert backup_main(["--via", "usb", "--out", str(tmp_path)]) == 2
    assert "--loader" in capsys.readouterr().err


def test_backup_cli_usb_missing_loader_file(tmp_path, capsys):
    assert backup_main(["--via", "usb", "--out", str(tmp_path),
                        "--loader", str(tmp_path / "nope.bin")]) == 2
    assert "nope.bin" in capsys.readouterr().err


def test_restore_cli_usb_requires_loader_before_discovery(tmp_path, monkeypatch, capsys):
    b = _bundle2(tmp_path)

    def no_connect(*a, **k):
        raise AssertionError("must refuse before SSH discovery")
    monkeypatch.setattr(cli, "_connect", no_connect)
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs",
                             "--via", "usb", "--dry-run"]) == 2
    assert "--loader" in capsys.readouterr().err
    assert cli.restore_main(["--bundle", str(b), "--targets", "rootfs", "--via", "usb",
                             "--dry-run", "--loader", str(tmp_path / "nope.bin")]) == 2
