from pathlib import Path

import pytest

from seestar_recovery.discover import DeviceProfile, Partition
from seestar_recovery.restore import RestoreAction, RestoreError
from seestar_recovery.rkdeveloptool import RockusbTool, gpt_total_sectors, profile_from_gpt, restore_via_rockusb
from seestar_recovery.ssh import RunResult
from tests.test_discover import FakeRunner

LD = b"DevNo=1\tVid=0x2207,Pid=0x110b,LocationID=101\tMaskrom\n"  # RV1126: both modes are 0x110b


class StubExec:
    def __init__(self, ld_outputs=None, rc=0):
        self.calls: list[list[str]] = []
        self.ld_outputs = list(ld_outputs or [b""])
        self.rc = rc

    def __call__(self, argv):
        self.calls.append(list(argv))
        if argv[1] == "ld":
            out = self.ld_outputs.pop(0) if len(self.ld_outputs) > 1 else self.ld_outputs[0]
            return RunResult(0, out, b"")
        return RunResult(self.rc, b"", b"boom" if self.rc else b"")


def _tool(ex, **kw):
    return RockusbTool(executor=ex, which=lambda _: "/usr/bin/rkdeveloptool", **kw)


def test_rockusb_write_builds_wl():
    ex = StubExec()
    _tool(ex).write_partition(1277952, Path("/b/rootfs.img"))
    assert ex.calls == [["rkdeveloptool", "wl", "1277952", "/b/rootfs.img"]]


def test_write_failure_raises():
    with pytest.raises(RestoreError):
        _tool(StubExec(rc=1)).write_partition(1, Path("/x"))


def test_rockusb_read_builds_rl():
    ex = StubExec()
    _tool(ex).read_partition(1277952, 10485760, Path("rootfs.img"))
    assert ex.calls == [["rkdeveloptool", "rl", "1277952", "10485760", "rootfs.img"]]
    with pytest.raises(RestoreError):
        _tool(StubExec(rc=1)).read_partition(1, 2, Path("x.img"))


def test_list_devices_and_wait():
    ex = StubExec([LD])
    t = _tool(ex)
    assert len(t.list_devices()) == 1
    assert t.wait_for_device(timeout_s=1) is True
    ex2 = StubExec([b"List of rockusb connected\nDevNo=1\tVid=0x1234\n", b""])
    t2 = _tool(ex2, sleep=lambda s: None)
    assert t2.wait_for_device(timeout_s=0) is False


def test_reset_and_enter_loader():
    ex = StubExec()
    _tool(ex).reset()
    assert ex.calls == [["rkdeveloptool", "rd"]]
    r = FakeRunner({"reboot loader": RunResult(0, b"", b"")})
    _tool(ex).enter_loader(r)
    assert r.calls == [["sudo", "reboot", "loader"]]


def _profile():
    parts = [Partition(7, "/dev/mmcblk0p7", "", "rootfs", "u", "ext4", 1 << 20, 1277952)]
    return DeviceProfile.__new__(DeviceProfile), parts


class FakeTool:
    def __init__(self, available=True, device=True):
        self.available, self.device, self.writes = available, device, []

    def is_available(self):
        return self.available

    def wait_for_device(self, timeout_s=60):
        return self.device

    def write_partition(self, s, p):
        self.writes.append((s, p))


def _prof():
    p, parts = _profile()
    p.partitions = parts
    return p


def _act(tmp_path=None, size=10, name="rootfs"):
    d = Path(tmp_path) if tmp_path else Path("/b")
    if tmp_path:
        (d / f"{name}.img").write_bytes(b"\0" * size)
    return RestoreAction(name, d / f"{name}.img", "/dev/mmcblk0p7", size)


def test_rockusb_restore_errors_when_unavailable():
    with pytest.raises(RestoreError, match="rkdeveloptool not found"):
        restore_via_rockusb(FakeTool(available=False), [_act()], _prof(), Path("/b"))


def test_rockusb_restore_errors_when_no_device(tmp_path):
    t = FakeTool(device=False)
    with pytest.raises(RestoreError, match="no device in loader mode"):
        restore_via_rockusb(t, [_act(tmp_path)], _prof(), tmp_path)
    assert t.writes == []


def test_restore_writes_by_start_sector(tmp_path):
    t = FakeTool()
    a = _act(tmp_path)
    restore_via_rockusb(t, [a], _prof(), tmp_path)
    assert t.writes == [(1277952, a.image_path)]


def test_uboot_refused_by_default(tmp_path):
    prof = _prof()
    prof.partitions.append(Partition(1, "/dev/mmcblk0p1", "", "uboot", "u", "", 1 << 20, 16384))
    t = FakeTool()
    with pytest.raises(RestoreError, match="bootloader"):
        restore_via_rockusb(t, [_act(tmp_path, name="uboot")], prof, tmp_path)
    assert t.writes == []
    restore_via_rockusb(t, [_act(tmp_path, name="uboot")], prof, tmp_path, allow_bootloader=True)
    assert t.writes[0][0] == 16384


def test_oversized_image_refused_before_any_write(tmp_path):
    t = FakeTool()
    good = _act(tmp_path)
    big = _act(tmp_path, size=(1 << 20) + 1, name="rootfs")
    prof = _prof()
    prof.partitions.append(Partition(8, "/dev/mmcblk0p8", "", "data", "u", "", 100, 99))
    over = _act(tmp_path, size=101, name="data")
    with pytest.raises(RestoreError, match="larger than partition"):
        restore_via_rockusb(t, [good, over], prof, tmp_path)
    assert t.writes == []


def test_missing_image_refused(tmp_path):
    t = FakeTool()
    with pytest.raises(RestoreError, match="missing"):
        restore_via_rockusb(t, [_act()], _prof(), tmp_path)
    assert t.writes == []


def test_unknown_partition_errors_before_writes():
    t = FakeTool()
    bad = RestoreAction("nope", Path("/b/n.img"), "/dev/x", 1)
    with pytest.raises(RestoreError):
        restore_via_rockusb(t, [_act(), bad], _prof(), Path("/b"))
    assert t.writes == []


FIXTURES = Path(__file__).parent / "fixtures"


GPT = (FIXTURES / "gpt_s50.img").read_bytes()


def test_read_gpt_runs_rl_and_cleans_up():
    seen = {}

    def ex(argv):
        seen["argv"] = list(argv)
        Path(argv[4]).write_bytes(GPT)
        seen["tmp"] = argv[4]
        return RunResult(0, b"", b"")

    assert _tool(ex).read_gpt() == GPT
    assert seen["argv"][:4] == ["rkdeveloptool", "rl", "0", "34"]
    assert not Path(seen["tmp"]).exists()
    with pytest.raises(RestoreError):
        _tool(StubExec(rc=1)).read_gpt()


def test_profile_from_gpt_s50():
    prof = profile_from_gpt(GPT)
    assert len(prof.partitions) == 8
    by = {p.partlabel: p for p in prof.partitions}
    assert by["uboot"].start_sector == 16384
    assert by["uboot"].size_bytes == 8192 * 512
    assert by["uboot"].partuuid == "b750e44e-833f-4a30-c38c-b117241d84d4"
    r = by["rootfs"]
    assert r.start_sector == 1277952 and r.size_bytes == 10485760 * 512
    assert r.partuuid == "614e0000-0000-4b53-8000-1d2800005999"
    assert r.dev == "/dev/mmcblk0p6"
    s = by["seestar"]
    assert s.partlabel == "seestar" and s.partlabel != "seestar\x00grow"
    assert s.start_sector == 15958016 and s.start_sector + s.size_bytes // 512 - 1 == 122159040
    assert prof.first_part_start_sector == 16384
    assert prof.root_dev == "" and prof.root_is_ro is None
    assert [p.index for p in prof.partitions] == list(range(1, 9))


def test_gpt_total_sectors():
    assert gpt_total_sectors(GPT) == 122159104


def test_profile_from_gpt_rejects_bad_input():
    bad = bytearray(GPT)
    bad[512:520] = b"XXXXXXXX"
    with pytest.raises(ValueError):
        profile_from_gpt(bytes(bad))
    with pytest.raises(ValueError):
        gpt_total_sectors(bytes(bad))
    with pytest.raises(ValueError):
        profile_from_gpt(b"")
    empty = bytearray(GPT)
    empty[1024:1024 + 128 * 128] = bytes(128 * 128)
    with pytest.raises(ValueError):
        profile_from_gpt(bytes(empty))
