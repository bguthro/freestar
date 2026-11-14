from pathlib import Path

import pytest

from seestar_recovery.discover import DeviceProfile, Partition
from seestar_recovery.restore import RestoreAction, RestoreError
from seestar_recovery.rkdeveloptool import RockusbTool, profile_from_ppt, restore_via_rockusb
from seestar_recovery.ssh import RunResult
from tests.test_discover import FakeRunner

LD = b"DevNo=1\tVid=0x2207,Pid=0x350a,LocationID=101\tLoader\n"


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


def test_print_partition_runs_ppt():
    class Ex:
        calls = []

        def __call__(self, argv):
            self.calls.append(list(argv))
            return RunResult(0, b"table", b"")

    ex = Ex()
    assert _tool(ex).print_partition() == "table"
    assert ex.calls == [["rkdeveloptool", "ppt"]]
    with pytest.raises(RestoreError):
        _tool(StubExec(rc=1)).print_partition()


def test_profile_from_ppt_s50():
    prof = profile_from_ppt((FIXTURES / "ppt_s50.txt").read_text())
    assert len(prof.partitions) == 8
    by = {p.partlabel: p for p in prof.partitions}
    assert by["uboot"].start_sector == 16384
    assert by["uboot"].size_bytes == 4 * 1024 * 1024
    assert by["rootfs"].start_sector == 1277952
    assert by["rootfs"].size_bytes == 5 * 1024**3
    assert by["rootfs"].dev == "/dev/mmcblk0p6"
    assert prof.first_part_start_sector == 16384
    assert prof.root_dev == "" and prof.root_is_ro is None
    assert [p.index for p in prof.partitions] == list(range(1, 9))
    assert all(p.fstype == "" and p.label == "" for p in prof.partitions)


def test_profile_from_ppt_rejects_malformed():
    with pytest.raises(ValueError):
        profile_from_ppt("garbage\nNO LBA Size Name\nzz 0xQQ nope\n")
    with pytest.raises(ValueError):
        profile_from_ppt("")
