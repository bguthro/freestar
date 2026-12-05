# SPDX-License-Identifier: GPL-3.0-or-later
"""P3 Task 6: the host installer and rollback, with a fake p3 and p6."""
import hashlib
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "os" / "update"))

from freestar_update import gate, install, manifest, state  # noqa: E402
from freestar_update import bootimage as fs_bootimage  # noqa: E402
from tests.fitbuilder import build_fdt, make_boot_image  # noqa: E402

P3_SIZE = 64 * 1024
DTB = build_fdt({"model": b"unit\0", "chosen": {"bootargs": b"console=ttyFIQ0 ro rootwait\0"}})


def zimage(fill: bytes, n=3000) -> bytes:
    b = bytearray(fill * n)
    b[0x24:0x28] = (0x016F2818).to_bytes(4, "little")
    return bytes(b)


def unit_p3() -> bytes:
    img = make_boot_image(DTB, zimage(b"S"), b"L" * 700)
    return img + b"\0" * (P3_SIZE - len(img))


class Unit:
    def __init__(self, tmp: Path, current="old", previous=None):
        self.sys = tmp / "freestar"
        (self.sys / "roots").mkdir(parents=True)
        (self.sys / "staging").mkdir()
        self.p3 = tmp / "dev" / "mmcblk0p3"
        self.p3.parent.mkdir()
        self.p3.write_bytes(unit_p3())
        self.sysfs = tmp / "sys"
        u = self.sysfs / "class" / "block" / "mmcblk0p3"
        u.mkdir(parents=True)
        u.joinpath("uevent").write_text("MAJOR=179\nDEVNAME=mmcblk0p3\nPARTNAME=boot\n")
        self.reboots = []
        for v in filter(None, (current, previous)):
            (self.sys / "roots" / f"{v}.sqfs").write_bytes(f"root {v}".encode())
            (self.sys / "overlays" / v / "upper").mkdir(parents=True)
        if current:
            (self.sys / "current").write_text(current + "\n")
        if previous:
            (self.sys / "previous").write_text(previous + "\n")

    def verdict(self, v="new", kernel=b"N"):
        z, r = zimage(kernel), f"root {v}".encode()
        work = self.sys / "staging"
        (work / "zImage").write_bytes(z)
        (work / "root.sqfs").write_bytes(r)
        m = manifest.Manifest(version=v, files={
            "zImage": hashlib.sha256(z).hexdigest(), "root.sqfs": hashlib.sha256(r).hexdigest(),
            "update_package.sh": "0" * 64})
        return gate.Verdict("freestar", "ok", m, {"zImage": work / "zImage",
                                                  "root.sqfs": work / "root.sqfs"})

    def install(self, verdict):
        return install.install(verdict, self.sys, self.p3, self.sysfs, lambda: self.reboots.append(1))

    def rollback(self):
        return install.rollback(self.sys, self.p3, self.sysfs, lambda: self.reboots.append(1))

    def bootable(self):
        """What the initramfs would boot: (current, its root exists, p3 kernel)."""
        st = state.read(self.sys)
        imgs = fs_bootimage.fit_images(self.p3.read_bytes())
        k = imgs["kernel"]
        kernel = self.p3.read_bytes()[k.data_position:k.data_position + k.data_size]
        return st, (self.sys / "roots" / f"{st.current}.sqfs").exists(), kernel


def test_state_read_write(tmp_path):
    u = Unit(tmp_path, current="a", previous="b")
    st = state.read(u.sys)
    assert (st.current, st.previous, st.pending, st.tries) == ("a", "b", False, 0)
    state.write_current(u.sys, "c")
    state.write_previous(u.sys, "a")
    state.set_pending(u.sys, True)
    state.write_tries(u.sys, 0)
    st = state.read(u.sys)
    assert (st.current, st.previous, st.pending, st.tries) == ("c", "a", True, 0)
    assert not list(u.sys.glob("*.tmp"))
    (u.sys / "tries").write_text("junk")
    assert state.read(u.sys).tries == 0


def test_install_happy_path(tmp_path):
    u = Unit(tmp_path, current="old", previous="older")
    old_p3 = u.p3.read_bytes()
    msg = u.install(u.verdict("new"))
    assert "new" in msg
    st, ok, kernel = u.bootable()
    assert (st.current, st.previous, st.pending, st.tries) == ("new", "old", True, 0)
    assert ok and kernel == zimage(b"N")
    assert (u.sys / "roots" / "old.boot.img").read_bytes() == old_p3
    for v in ("old", "new"):
        img = u.sys / "roots" / f"{v}.boot.img"
        assert (u.sys / "roots" / f"{v}.boot.img.sha256").read_text().split()[0] == \
            hashlib.sha256(img.read_bytes()).hexdigest()
    assert (u.sys / "roots" / "new.boot.img").read_bytes() == u.p3.read_bytes()
    assert (u.sys / "overlays" / "new" / "upper").is_dir()
    assert not any((u.sys / "overlays" / "new" / "upper").iterdir())
    assert u.reboots == [1]
    assert "INSTALLED new" in (u.sys / "log").read_text()


def test_install_builds_boot_image_from_unit_p3(tmp_path):
    u = Unit(tmp_path)
    before = fs_bootimage.fit_images(u.p3.read_bytes())
    old = u.p3.read_bytes()
    u.install(u.verdict("new"))
    new = u.p3.read_bytes()
    assert len(new) == len(old)
    assert fs_bootimage.verify_boot_image(new) == []
    after = fs_bootimage.fit_images(new)
    for name in ("fdt", "resource"):
        b, a = before[name], after[name]
        assert old[b.data_position:b.data_position + b.data_size] == \
            new[a.data_position:a.data_position + a.data_size], name


STEPS = ["_stage_root", "_save_current_boot", "_make_boot", "_write_p3", "_switch", "_prune",
         "_schedule_reboot"]


@pytest.mark.parametrize("stop", STEPS)
def test_install_is_ordered_and_resumable(tmp_path, monkeypatch, stop):
    u = Unit(tmp_path, current="old", previous="older")
    old_kernel = zimage(b"S")

    def boom(*a, **k):
        raise OSError("power lost")
    with monkeypatch.context() as m:
        m.setattr(install, stop, boom)
        with pytest.raises(OSError):
            u.install(u.verdict("new"))
    st, ok, kernel = u.bootable()
    assert ok, "current's root must exist"
    if st.current == "old":
        assert kernel in (old_kernel, zimage(b"N"))
    else:
        assert st.current == "new" and st.pending and kernel == zimage(b"N")
    if st.current == "old":
        u.install(u.verdict("new"))
        st, ok, kernel = u.bootable()
    assert st.current == "new" and ok and kernel == zimage(b"N")


def test_install_order_is_the_documented_one():
    assert install.STEPS == tuple(STEPS)


def test_install_refuses_wrong_p3(tmp_path):
    u = Unit(tmp_path)
    (u.sysfs / "class" / "block" / "mmcblk0p3" / "uevent").write_text("PARTNAME=uboot\n")
    old = u.p3.read_bytes()
    with pytest.raises(install.InstallError, match="boot"):
        u.install(u.verdict("new"))
    assert u.p3.read_bytes() == old and state.read(u.sys).current == "old"


def test_install_refuses_no_space(tmp_path, monkeypatch):
    u = Unit(tmp_path)
    monkeypatch.setattr(install, "free_bytes", lambda p: 1024)
    with pytest.raises(install.InstallError, match="space"):
        u.install(u.verdict("new"))
    assert state.read(u.sys).current == "old"
    assert not (u.sys / "roots" / "new.sqfs").exists()


def test_install_refuses_current_version(tmp_path):
    u = Unit(tmp_path, current="same")
    root_before = (u.sys / "roots" / "same.sqfs").read_bytes()
    with pytest.raises(install.InstallError, match="running"):
        u.install(u.verdict("same"))
    assert (u.sys / "roots" / "same.sqfs").read_bytes() == root_before


def test_install_refuses_non_freestar_verdict(tmp_path):
    u = Unit(tmp_path)
    with pytest.raises(install.InstallError):
        u.install(gate.Verdict("zwo", "ZWO package"))


def test_reinstall_previous_gets_a_fresh_overlay(tmp_path):
    u = Unit(tmp_path, current="b", previous="a")
    (u.sys / "overlays" / "a" / "upper" / "junk").write_text("x")
    u.install(u.verdict("a"))
    st = state.read(u.sys)
    assert (st.current, st.previous) == ("a", "b")
    assert not any((u.sys / "overlays" / "a" / "upper").iterdir())
    assert not (u.sys / "overlays" / "a.old").exists()


def test_prune_keeps_current_and_previous(tmp_path):
    u = Unit(tmp_path, current="old", previous="older")
    (u.sys / "roots" / "ancient.sqfs").write_bytes(b"x")
    (u.sys / "roots" / "ancient.boot.img").write_bytes(b"x")
    (u.sys / "overlays" / "ancient").mkdir()
    u.install(u.verdict("new"))
    roots = sorted(p.name for p in (u.sys / "roots").iterdir())
    assert roots == ["new.boot.img", "new.boot.img.sha256", "new.sqfs",
                     "old.boot.img", "old.boot.img.sha256", "old.sqfs"]
    assert sorted(p.name for p in (u.sys / "overlays").iterdir()) == ["new", "old"]


def test_rollback_swaps_and_restores_p3(tmp_path):
    u = Unit(tmp_path, current="old", previous="older")
    old_p3 = u.p3.read_bytes()
    u.install(u.verdict("new"))
    u.reboots.clear()
    u.rollback()
    st, ok, kernel = u.bootable()
    assert (st.current, st.previous, st.pending, st.tries) == ("old", "new", False, 0)
    assert u.p3.read_bytes() == old_p3 and ok and u.reboots == [1]
    assert "ROLLBACK new -> old" in (u.sys / "log").read_text()


def test_rollback_refuses_without_previous(tmp_path):
    u = Unit(tmp_path, current="old")
    with pytest.raises(install.InstallError, match="previous"):
        u.rollback()


def test_rollback_refuses_bad_saved_image(tmp_path):
    u = Unit(tmp_path, current="old")
    u.install(u.verdict("new"))
    (u.sys / "roots" / "old.boot.img").write_bytes(b"damaged")
    p3 = u.p3.read_bytes()
    with pytest.raises(install.InstallError, match="boot image"):
        u.rollback()
    assert u.p3.read_bytes() == p3 and state.read(u.sys).current == "new"


def test_bootimage_copy_is_identical():
    a = (REPO / "tools" / "freestar_recovery" / "bootimage.py").read_bytes()
    b = (REPO / "os" / "update" / "freestar_update" / "bootimage.py").read_bytes()
    assert a == b


def test_install_refuses_while_pending(tmp_path):
    # Final review I3: installing over an unconfirmed release would make it
    # previous and prune the last confirmed one.
    u = Unit(tmp_path, current="old", previous="older")
    state.set_pending(u.sys, True)
    with pytest.raises(install.InstallError, match="not confirmed"):
        u.install(u.verdict("new"))
    assert state.read(u.sys).current == "old"
    assert (u.sys / "roots" / "older.sqfs").exists()


def test_rollback_writes_current_before_previous(tmp_path, monkeypatch):
    u = Unit(tmp_path, current="old")
    u.install(u.verdict("new"))
    def boom(*a):
        raise OSError("power lost")
    monkeypatch.setattr(state, "write_previous", boom)
    with pytest.raises(OSError):
        u.rollback()
    assert state.read(u.sys).current == "old"
