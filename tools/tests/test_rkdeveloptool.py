from pathlib import Path

import pytest

from freestar_recovery.discover import DeviceProfile, Partition
from freestar_recovery.restore import RestoreAction, RestoreError
from freestar_recovery.rkdeveloptool import RockusbTool, gpt_total_sectors, profile_from_gpt, restore_via_rockusb
from freestar_recovery.ssh import RunResult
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


LOADER = Path("/loaders/rv1126_loader.bin")


class FakeTool:
    def __init__(self, available=True, device=True, sectors=122159104):
        self.available, self.device, self.writes = available, device, []
        self.sectors, self.events = sectors, []

    def is_available(self):
        return self.available

    def prepare_maskrom(self, loader, timeout_s=60):
        self.events.append(("prepare", loader))
        if not self.device:
            raise RestoreError("no Rockchip device found")
        return self.sectors

    def write_partition(self, s, p):
        self.events.append(("wl", s))
        self.writes.append((s, p))


def _prof():
    p, parts = _profile()
    p.partitions = parts
    p.sector_size = 512
    return p


def _act(tmp_path=None, size=10, name="rootfs"):
    d = Path(tmp_path) if tmp_path else Path("/b")
    if tmp_path:
        (d / f"{name}.img").write_bytes(b"\0" * size)
    return RestoreAction(name, d / f"{name}.img", "/dev/mmcblk0p7", size)


def test_rockusb_restore_errors_when_unavailable():
    with pytest.raises(RestoreError, match="rkdeveloptool not found"):
        restore_via_rockusb(FakeTool(available=False), [_act()], _prof(), Path("/b"), loader=LOADER)


def test_rockusb_restore_errors_when_no_device(tmp_path):
    t = FakeTool(device=False)
    with pytest.raises(RestoreError, match="no Rockchip device"):
        restore_via_rockusb(t, [_act(tmp_path)], _prof(), tmp_path, loader=LOADER)
    assert t.writes == []


def test_restore_writes_by_start_sector(tmp_path):
    t = FakeTool()
    a = _act(tmp_path)
    restore_via_rockusb(t, [a], _prof(), tmp_path, loader=LOADER)
    assert t.writes == [(1277952, a.image_path)]


def test_uboot_refused_by_default(tmp_path):
    prof = _prof()
    prof.partitions.append(Partition(1, "/dev/mmcblk0p1", "", "uboot", "u", "", 1 << 20, 16384))
    t = FakeTool()
    with pytest.raises(RestoreError, match="bootloader"):
        restore_via_rockusb(t, [_act(tmp_path, name="uboot")], prof, tmp_path, loader=LOADER)
    assert t.writes == []
    restore_via_rockusb(t, [_act(tmp_path, name="uboot")], prof, tmp_path, allow_bootloader=True, loader=LOADER)
    assert t.writes[0][0] == 16384


def test_oversized_image_refused_before_any_write(tmp_path):
    t = FakeTool()
    good = _act(tmp_path)
    big = _act(tmp_path, size=(1 << 20) + 1, name="rootfs")
    prof = _prof()
    prof.partitions.append(Partition(8, "/dev/mmcblk0p8", "", "data", "u", "", 100, 99))
    over = _act(tmp_path, size=101, name="data")
    with pytest.raises(RestoreError, match="larger than partition"):
        restore_via_rockusb(t, [good, over], prof, tmp_path, loader=LOADER)
    assert t.writes == []


def test_missing_image_refused(tmp_path):
    t = FakeTool()
    with pytest.raises(RestoreError, match="missing"):
        restore_via_rockusb(t, [_act()], _prof(), tmp_path, loader=LOADER)
    assert t.writes == []


def test_unknown_partition_errors_before_writes():
    t = FakeTool()
    bad = RestoreAction("nope", Path("/b/n.img"), "/dev/x", 1)
    with pytest.raises(RestoreError):
        restore_via_rockusb(t, [_act(), bad], _prof(), Path("/b"), loader=LOADER)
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


# --- Maskrom preparation (rd 3 + db) --------------------------------------
# Real `rkdeveloptool` output captured from an S50 on 2026-12-02.
LD_LOADER = b"DevNo=1\tVid=0x2207,Pid=0x110b,LocationID=1403\tLoader\n"
LD_MASKROM = b"DevNo=1\tVid=0x2207,Pid=0x110b,LocationID=1403\tMaskrom\n"
LD_NONE = b"not found any devices!\n"
RFI_OK = (b"Flash Info:\n\tManufacturer: SAMSUNG, value=00\n\tFlash Size: 59648 MB\n"
          b"\tFlash Size: 122159104 Sectors\n\tBlock Size: 512 KB\n\tPage Size: 2 KB\n"
          b"\tECC Bits: 0\n\tAccess Time: 40\n\tFlash CS: Flash<0> \n")
S50_SECTORS = 122159104


class ScriptedExec:
    """Per-subcommand scripted results; the last result for a command repeats."""

    def __init__(self, script):
        self.script = {k: list(v) for k, v in script.items()}
        self.calls: list[list[str]] = []

    def __call__(self, argv):
        self.calls.append(list(argv))
        key = " ".join(argv[1:2] if argv[1] != "rd" else argv[1:])
        seq = self.script.get(key)
        if not seq:
            return RunResult(1, b"", b"unscripted " + key.encode())
        return seq.pop(0) if len(seq) > 1 else seq[0]

    def cmds(self):
        return [" ".join(c[1:2] if c[1] not in ("rd", "db") else c[1:]) for c in self.calls]


def ok(out=b""):
    return RunResult(0, out, b"")


def fail(out=b""):
    return RunResult(1, out, b"")


def _mtool(ex):
    return RockusbTool(executor=ex, which=lambda _: "/usr/bin/rkdeveloptool",
                       sleep=lambda s: None)


def test_device_mode_parses_ld():
    assert _mtool(ScriptedExec({"ld": [ok(LD_LOADER)]})).device_mode() == "Loader"
    assert _mtool(ScriptedExec({"ld": [ok(LD_MASKROM)]})).device_mode() == "Maskrom"
    assert _mtool(ScriptedExec({"ld": [RunResult(1, LD_NONE, b"")]})).device_mode() is None


def test_flash_sectors_parses_sector_line_not_mb():
    assert _mtool(ScriptedExec({"rfi": [ok(RFI_OK)]})).flash_sectors() == S50_SECTORS


def test_flash_sectors_none_when_rfi_fails():
    assert _mtool(ScriptedExec({"rfi": [fail(b"Read Flash Info failed!\n")]})).flash_sectors() is None


def test_prepare_from_loader_resets_downloads_and_verifies(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({
        # waiting: Loader; after rd 3: gone, then Maskrom
        "ld": [ok(LD_LOADER), ok(LD_LOADER), RunResult(1, LD_NONE, b""), ok(LD_MASKROM)],
        "rd 3": [ok(b"Reset Device OK.\n")],
        "rfi": [fail(), ok(RFI_OK)],  # bare Maskrom refuses; after db works
        "db": [ok(b"Downloading bootloader succeeded.\n")],
    })
    assert _mtool(ex).prepare_maskrom(loader) == S50_SECTORS
    c = ex.cmds()
    assert "rd 3" in c and c.index("rd 3") < c.index(f"db {loader}")
    assert c[-1] == "rfi"


def test_prepare_already_prepared_skips_reset_and_db(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [ok(LD_MASKROM)], "rfi": [ok(RFI_OK)]})
    assert _mtool(ex).prepare_maskrom(loader) == S50_SECTORS
    assert not any(c.startswith(("rd", "db")) for c in ex.cmds())


def test_prepare_bare_maskrom_downloads_without_reset(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [ok(LD_MASKROM)], "rfi": [fail(), ok(RFI_OK)],
                       "db": [ok()]})
    assert _mtool(ex).prepare_maskrom(loader) == S50_SECTORS
    assert "rd 3" not in ex.cmds() and f"db {loader}" in ex.cmds()


def test_prepare_never_trusts_rfi_in_loader_mode(tmp_path):
    # rockusb answers rfi with the full size but can't read past 32 MiB:
    # a Loader-mode device must be reset, never accepted as ready.
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [ok(LD_LOADER)], "rfi": [ok(RFI_OK)], "rd 3": [ok()]})
    with pytest.raises(RestoreError, match="Maskrom"):
        _mtool(ex).prepare_maskrom(loader, timeout_s=0)
    assert "db" not in " ".join(ex.cmds())


def test_prepare_fails_when_db_does_not_enable_rfi(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [ok(LD_MASKROM)], "rfi": [fail()], "db": [ok()]})
    with pytest.raises(RestoreError, match="flash info"):
        _mtool(ex).prepare_maskrom(loader)


def test_prepare_fails_when_db_fails(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [ok(LD_MASKROM)], "rfi": [fail()], "db": [fail()]})
    with pytest.raises(RestoreError, match="db"):
        _mtool(ex).prepare_maskrom(loader)


def test_prepare_rejects_unknown_mode(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [ok(b"DevNo=1\tVid=0x2207,Pid=0x0000,LocationID=1\tMSC\n")]})
    with pytest.raises(RestoreError, match="MSC"):
        _mtool(ex).prepare_maskrom(loader)
    assert ex.cmds() == ["ld"] * len(ex.calls)


def test_prepare_no_device_times_out(tmp_path):
    loader = tmp_path / "loader.bin"
    loader.write_bytes(b"x")
    ex = ScriptedExec({"ld": [RunResult(1, LD_NONE, b"")]})
    with pytest.raises(RestoreError, match="no Rockchip device"):
        _mtool(ex).prepare_maskrom(loader, timeout_s=0)


def test_prepare_missing_loader_file_fails_before_usb(tmp_path):
    ex = ScriptedExec({"ld": [ok(LD_LOADER)]})
    with pytest.raises(RestoreError, match="loader"):
        _mtool(ex).prepare_maskrom(tmp_path / "nope.bin")
    assert ex.calls == []


def test_rockusb_restore_prepares_maskrom_after_validation_before_writes(tmp_path):
    t = FakeTool()
    a = _act(tmp_path)
    restore_via_rockusb(t, [a], _prof(), tmp_path, loader=LOADER)
    assert t.events == [("prepare", LOADER), ("wl", 1277952)]


def test_rockusb_restore_validation_failure_never_touches_usb(tmp_path):
    t = FakeTool()
    with pytest.raises(RestoreError, match="missing"):
        restore_via_rockusb(t, [_act()], _prof(), tmp_path, loader=LOADER)
    assert t.events == []


def test_rockusb_restore_refuses_partition_past_end_of_flash(tmp_path):
    t = FakeTool(sectors=65536)  # rootfs at 1277952 is beyond this
    with pytest.raises(RestoreError, match="beyond"):
        restore_via_rockusb(t, [_act(tmp_path)], _prof(), tmp_path, loader=LOADER)
    assert t.writes == []


class GptTool:
    def __init__(self, sectors):
        self.sectors, self.events = sectors, []

    def prepare_maskrom(self, loader, timeout_s=60):
        self.events.append("prepare")
        return self.sectors

    def read_gpt(self):
        self.events.append("read_gpt")
        return GPT


def test_profile_via_maskrom_prepares_then_reads_gpt():
    from freestar_recovery.rkdeveloptool import profile_via_maskrom
    t = GptTool(122159104)
    prof = profile_via_maskrom(t, LOADER)
    assert t.events == ["prepare", "read_gpt"]
    assert len(prof.partitions) == 8


def test_profile_via_maskrom_refuses_size_mismatch():
    from freestar_recovery.rkdeveloptool import profile_via_maskrom
    with pytest.raises(RestoreError, match="65536"):
        profile_via_maskrom(GptTool(65536), LOADER)
