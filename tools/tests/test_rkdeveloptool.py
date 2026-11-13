from pathlib import Path

import pytest

from seestar_recovery.discover import DeviceProfile, Partition
from seestar_recovery.restore import RestoreAction, RestoreError
from seestar_recovery.rkdeveloptool import RockusbTool, restore_via_rockusb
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


def _act():
    return RestoreAction("rootfs", Path("/b/rootfs.img"), "/dev/mmcblk0p7", 10)


def test_rockusb_restore_errors_when_unavailable():
    with pytest.raises(RestoreError, match="rkdeveloptool not found"):
        restore_via_rockusb(FakeTool(available=False), [_act()], _prof(), Path("/b"))


def test_rockusb_restore_errors_when_no_device():
    t = FakeTool(device=False)
    with pytest.raises(RestoreError, match="no device in loader mode"):
        restore_via_rockusb(t, [_act()], _prof(), Path("/b"))
    assert t.writes == []


def test_restore_writes_by_start_sector():
    t = FakeTool()
    restore_via_rockusb(t, [_act()], _prof(), Path("/b"))
    assert t.writes == [(1277952, Path("/b/rootfs.img"))]


def test_unknown_partition_errors_before_writes():
    t = FakeTool()
    bad = RestoreAction("nope", Path("/b/n.img"), "/dev/x", 1)
    with pytest.raises(RestoreError):
        restore_via_rockusb(t, [_act(), bad], _prof(), Path("/b"))
    assert t.writes == []
