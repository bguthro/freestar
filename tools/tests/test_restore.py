import hashlib

import pytest

from freestar_recovery.discover import DeviceProfile, Partition
from freestar_recovery.manifest import BackupManifest, PartitionImage
from freestar_recovery.restore import RestoreError, plan_restore, restore_via_ssh
from freestar_recovery.ssh import RunResult
from test_discover import FakeRunner

ROOT = "/dev/mmcblk0p6"
PI_DATA = b"p" * 1024
UBOOT_DATA = b"u" * 512


def _part(idx, label, size):
    return Partition(idx, f"/dev/mmcblk0p{idx}", label, label, f"uuid{idx}", "ext4", size, idx * 1000)


def _profile(pi_size=4096, uboot_size=4096):
    return DeviceProfile(
        model="m", arch="armv7l", emmc_dev="/dev/mmcblk0", root_dev="/dev/mmcblk0p6",
        root_is_ro=True, first_part_start_sector=16384, sector_size=512,
        partitions=[_part(1, "uboot", uboot_size), _part(5, "pi", pi_size), _part(6, "rootfs", 8192)],
    )


IDX = {"uboot": 1, "pi": 5, "rootfs": 6}
VALID = {"/dev/mmcblk0p1", "/dev/mmcblk0p5", "/dev/mmcblk0p6", "/dev/mmcblk0p7"}
SWAPS_NONE = b"Filename\tType\tSize\tUsed\tPriority\n"


def _img(name, data, size=None, sha=None):
    return PartitionImage(
        name=name, source_dev="/dev/x", filename=f"{name}.img",
        size_bytes=len(data) if size is None else size,
        sha256=sha or hashlib.sha256(data).hexdigest(), partuuid=f"uuid{IDX[name]}", start_sector=IDX[name] * 1000,
    )


def _bundle(tmp_path, **images):
    for name, data in images.items():
        (tmp_path / f"{name}.img").write_bytes(data)
    return tmp_path


def _manifest(*images):
    return BackupManifest("0", "now", "m", "armv7l", 512, None, None, list(images))


def test_restore_refuses_oversize_image(tmp_path):
    data = b"x" * 8192
    b = _bundle(tmp_path, pi=data)
    m = _manifest(_img("pi", data))
    with pytest.raises(RestoreError, match="larger than"):
        plan_restore(m, _profile(pi_size=4096), ["pi"], bundle_dir=b)


def test_restore_allows_exact_fit(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA)
    acts = plan_restore(_manifest(_img("pi", PI_DATA)), _profile(pi_size=len(PI_DATA)), ["pi"], bundle_dir=b)
    assert acts[0].target_dev == "/dev/mmcblk0p5" and acts[0].size_bytes == len(PI_DATA)
    assert acts[0].image_path == b / "pi.img"


def test_restore_refuses_uboot_without_flag(tmp_path):
    b = _bundle(tmp_path, uboot=UBOOT_DATA)
    m = _manifest(_img("uboot", UBOOT_DATA))
    with pytest.raises(RestoreError, match="bootloader"):
        plan_restore(m, _profile(), ["uboot"], bundle_dir=b)
    with pytest.raises(RestoreError):
        plan_restore(m, _profile(), ["uboot"], allow_bootloader=False, bundle_dir=b)
    acts = plan_restore(m, _profile(), ["uboot"], allow_bootloader=True, bundle_dir=b)
    assert acts[0].target_dev == "/dev/mmcblk0p1"


def test_restore_refuses_on_sha_mismatch(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA)
    m = _manifest(_img("pi", PI_DATA))
    (b / "pi.img").write_bytes(b"q" * len(PI_DATA))  # corrupt, same size
    with pytest.raises(RestoreError, match="sha256"):
        plan_restore(m, _profile(), ["pi"], bundle_dir=b)


def test_restore_refuses_missing_image_file(tmp_path):
    with pytest.raises(RestoreError, match="missing"):
        plan_restore(_manifest(_img("pi", PI_DATA)), _profile(), ["pi"], bundle_dir=tmp_path)


def test_restore_refuses_unknown_target(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA)
    with pytest.raises(RestoreError, match="nope"):
        plan_restore(_manifest(_img("pi", PI_DATA)), _profile(), ["nope"], bundle_dir=b)


def test_one_bad_target_blocks_whole_plan(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA, uboot=UBOOT_DATA)
    m = _manifest(_img("pi", PI_DATA), _img("uboot", UBOOT_DATA))
    with pytest.raises(RestoreError):
        plan_restore(m, _profile(), ["pi", "uboot"], bundle_dir=b)


def test_restore_via_ssh_builds_dd(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA)
    acts = plan_restore(_manifest(_img("pi", PI_DATA)), _profile(), ["pi"], bundle_dir=b)
    mount_out = b"/dev/mmcblk0p6 on / type ext4 (ro)\n/dev/mmcblk0p5 on /home/pi type ext4 (rw)\n"
    r = FakeRunner({"cat /proc/swaps": RunResult(0, SWAPS_NONE, b""), 
        "umount": RunResult(0, b"", b""),
        "dd of=": RunResult(0, b"", b""),
        "sync": RunResult(0, b"", b""),
        "mount": RunResult(0, mount_out, b""),
    })
    restore_via_ssh(r, acts, ROOT, valid_devs=VALID)
    cmds = [" ".join(c) for c in r.calls]
    dd = [c for c in cmds if "dd of=/dev/mmcblk0p5 bs=1M" in c]
    assert len(dd) == 1
    i_dd = cmds.index(dd[0])
    assert r.stdin_files[i_dd] == b / "pi.img"
    # target unmounted before the write
    assert any("umount /dev/mmcblk0p5" in c for c in cmds[:i_dd])
    # raw block write does not require remounting / rw
    assert not any("remount" in c for c in cmds)


def test_restore_via_ssh_refuses_live_root(tmp_path):
    data = b"r" * 512
    b = _bundle(tmp_path, rootfs=data)
    acts = plan_restore(_manifest(_img("rootfs", data)), _profile(), ["rootfs"], bundle_dir=b)
    r = FakeRunner({"cat /proc/swaps": RunResult(0, SWAPS_NONE, b""), "mount": RunResult(0, b"/dev/mmcblk0p6 on / type ext4 (ro)\n", b"")})
    with pytest.raises(RestoreError, match="live root"):
        restore_via_ssh(r, acts, ROOT, valid_devs=VALID)
    assert not any("dd" in c for c in r.calls)


def test_restore_via_ssh_dd_failure_raises(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA)
    acts = plan_restore(_manifest(_img("pi", PI_DATA)), _profile(), ["pi"], bundle_dir=b)
    r = FakeRunner({"cat /proc/swaps": RunResult(0, SWAPS_NONE, b""), "dd of=": RunResult(1, b"", b"boom"), "mount": RunResult(0, b"", b"")})
    with pytest.raises(RestoreError, match="boom"):
        restore_via_ssh(r, acts, ROOT, valid_devs=VALID)


def test_restore_refuses_inconsistent_manifest_size(tmp_path):
    big = b"x" * 8192
    b = _bundle(tmp_path, pi=big)
    m = _manifest(_img("pi", big, size=100))  # lies about size, sha correct
    with pytest.raises(RestoreError, match="inconsistent"):
        plan_restore(m, _profile(pi_size=4096), ["pi"], bundle_dir=b)


def test_restore_via_ssh_refuses_dev_root_mount(tmp_path):
    data = b"r" * 512
    b = _bundle(tmp_path, rootfs=data)
    acts = plan_restore(_manifest(_img("rootfs", data)), _profile(), ["rootfs"], bundle_dir=b)
    r = FakeRunner({"cat /proc/swaps": RunResult(0, SWAPS_NONE, b""), "mount": RunResult(0, b"/dev/root on / type ext4 (ro)\n", b"")})
    with pytest.raises(RestoreError, match="live root"):
        restore_via_ssh(r, acts, ROOT, valid_devs=VALID)
    assert not any("dd" in c for c in r.calls)


def test_restore_via_ssh_reguards_handbuilt_uboot(tmp_path):
    from freestar_recovery.restore import RestoreAction

    a = RestoreAction("uboot", tmp_path / "uboot.img", "/dev/mmcblk0p1", 512)
    r = FakeRunner({"cat /proc/swaps": RunResult(0, SWAPS_NONE, b""), "mount": RunResult(0, b"", b"")})
    with pytest.raises(RestoreError, match="bootloader"):
        restore_via_ssh(r, [a], ROOT, bootloader_dev="/dev/mmcblk0p1", valid_devs=VALID)
    a2 = RestoreAction("x", tmp_path / "x.img", "/dev/mmcblk0p1", 512)
    with pytest.raises(RestoreError, match="bootloader"):
        restore_via_ssh(r, [a2], ROOT, bootloader_dev="/dev/mmcblk0p1", valid_devs=VALID)
    assert not any("dd" in c for c in r.calls)


# --- final-review fixes -------------------------------------------------------
def _plan_pi(tmp_path, manifest=None, profile=None, **kw):
    b = _bundle(tmp_path, pi=PI_DATA)
    return plan_restore(manifest or _manifest(_img("pi", PI_DATA)),
                        profile or _profile(), ["pi"], bundle_dir=b, **kw)


def test_plan_refuses_foreign_model_and_arch(tmp_path):
    m = BackupManifest("0", "now", "other-model", "armv7l", 512, None, None, [_img("pi", PI_DATA)])
    with pytest.raises(RestoreError, match="different device"):
        _plan_pi(tmp_path, manifest=m)
    assert _plan_pi(tmp_path, manifest=m, allow_foreign=True)
    m2 = BackupManifest("0", "now", "m", "aarch64", 512, None, None, [_img("pi", PI_DATA)])
    with pytest.raises(RestoreError, match="different device"):
        _plan_pi(tmp_path, manifest=m2)


def test_plan_refuses_partuuid_mismatch(tmp_path):
    img = _img("pi", PI_DATA)
    img.partuuid = "someone-else"
    m = _manifest(img)
    with pytest.raises(RestoreError, match="partuuid mismatch"):
        _plan_pi(tmp_path, manifest=m)
    assert _plan_pi(tmp_path, manifest=m, allow_foreign=True)


def test_plan_refuses_start_sector_mismatch(tmp_path):
    img = _img("pi", PI_DATA)
    img.start_sector = 999
    m = _manifest(img)
    with pytest.raises(RestoreError, match="start_sector mismatch"):
        _plan_pi(tmp_path, manifest=m)
    assert _plan_pi(tmp_path, manifest=m, allow_foreign=True)


def test_plan_fails_closed_without_bootloader_partition(tmp_path):
    prof = _profile()
    prof.partitions = [p for p in prof.partitions if p.partlabel != "uboot"]
    with pytest.raises(RestoreError, match="no recognizable bootloader partition"):
        _plan_pi(tmp_path, profile=prof)
    assert _plan_pi(tmp_path, profile=prof, allow_bootloader=True)


def test_restore_via_ssh_refuses_whole_disk_and_unknown_dev(tmp_path):
    from freestar_recovery.restore import RestoreAction

    r = FakeRunner({"cat /proc/swaps": RunResult(0, SWAPS_NONE, b""),
                    "mount": RunResult(0, b"", b"")})
    for dev in ("/dev/mmcblk0", "/dev/sda1"):
        a = RestoreAction("pi", tmp_path / "pi.img", dev, 512)
        with pytest.raises(RestoreError, match="not a known partition"):
            restore_via_ssh(r, [a], ROOT, valid_devs=VALID)
    a = RestoreAction("pi", tmp_path / "pi.img", "/dev/mmcblk0p5", 512)
    with pytest.raises(RestoreError, match="not a known partition"):
        restore_via_ssh(r, [a], ROOT)  # fail closed without valid_devs
    assert not any("dd" in " ".join(c) for c in r.calls)


def test_restore_via_ssh_refuses_active_swap(tmp_path):
    from freestar_recovery.restore import RestoreAction

    swaps = SWAPS_NONE + b"/dev/mmcblk0p7 partition 1024 0 -2\n"
    r = FakeRunner({"cat /proc/swaps": RunResult(0, swaps, b""),
                    "mount": RunResult(0, b"", b"")})
    a_ok = RestoreAction("pi", tmp_path / "pi.img", "/dev/mmcblk0p5", 512)
    a = RestoreAction("swap", tmp_path / "swap.img", "/dev/mmcblk0p7", 512)
    with pytest.raises(RestoreError, match="active swap"):
        restore_via_ssh(r, [a_ok, a], ROOT, valid_devs=VALID)
    assert not any("dd" in " ".join(c) or "umount" in " ".join(c) for c in r.calls)


# --- M0.5 Task 5: offline (GPT-derived) planning --------------------------------
import struct as _struct  # noqa: E402
import uuid as _uuid  # noqa: E402
from pathlib import Path  # noqa: E402

from freestar_recovery.rkdeveloptool import profile_from_gpt  # noqa: E402

_FIXTURES = Path(__file__).parent / "fixtures"
_GPT = (_FIXTURES / "gpt_s50.img").read_bytes()
_PI_UUID = None


def _tiny_gpt(entries):
    """Minimal valid GPT (34 sectors, sparse-ish: 17 KiB) with (name, first, last)."""
    g = bytearray(34 * 512)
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


def _gpt_img(name, data, start, size=None, partuuid=None):
    return PartitionImage(
        name=name, source_dev="/dev/x", filename=f"{name}.img",
        size_bytes=len(data) if size is None else size,
        sha256=hashlib.sha256(data).hexdigest(),
        partuuid=partuuid if partuuid is not None else "backup-uuid", start_sector=start,
    )


def _pi(prof):
    return {p.partlabel: p for p in prof.partitions}["pi"]


def test_plan_offline_oversize_uses_live_gpt_size(tmp_path):
    prof = profile_from_gpt(_tiny_gpt([("uboot", 0x4000, 0x4007), ("pi", 0x6000, 0x6007)]))
    live = _pi(prof).size_bytes
    assert live == 4096
    pu = _pi(prof).partuuid
    data = b"x" * 8192  # larger than the live partition
    b = _bundle(tmp_path, pi=data)
    m = _manifest(_gpt_img("pi", data, 0x6000, size=100, partuuid=pu))
    with pytest.raises(RestoreError, match="inconsistent|larger than"):
        plan_restore(m, prof, ["pi"], bundle_dir=b, allow_foreign=True)
    m2 = _manifest(_gpt_img("pi", data, 0x6000, partuuid=pu))
    with pytest.raises(RestoreError, match=r"\(4096 bytes\)"):
        plan_restore(m2, prof, ["pi"], bundle_dir=b, allow_foreign=True)


def test_plan_offline_identity_degrades(tmp_path):
    prof = profile_from_gpt(_GPT)
    assert prof.model == "" and prof.arch == "" and all(p.partuuid for p in prof.partitions)
    pi = _pi(prof)
    data = b"p" * 1024
    b = _bundle(tmp_path, pi=data)
    good = _manifest(_gpt_img("pi", data, pi.start_sector, partuuid=pi.partuuid))
    acts = plan_restore(good, prof, ["pi"], bundle_dir=b, allow_foreign=True)
    assert acts[0].target_dev == f"/dev/mmcblk0p{pi.index}" and acts[0].size_bytes == 1024
    # model/arch degraded: manifest model/arch differ yet accepted; needs acknowledgement
    with pytest.raises(RestoreError, match="allow_foreign|acknowledg"):
        plan_restore(good, prof, ["pi"], bundle_dir=b, allow_foreign=False)
    # start_sector still enforced
    bad = _manifest(_gpt_img("pi", data, 999, partuuid=pi.partuuid))
    with pytest.raises(RestoreError, match="start_sector mismatch"):
        plan_restore(bad, prof, ["pi"], bundle_dir=b, allow_foreign=True)


def test_plan_offline_partuuid_is_checked(tmp_path):
    prof = profile_from_gpt(_GPT)
    pi = _pi(prof)
    data = b"p" * 1024
    b = _bundle(tmp_path, pi=data)
    bad = _manifest(_gpt_img("pi", data, pi.start_sector, partuuid="some-other-device"))
    with pytest.raises(RestoreError, match="partuuid mismatch"):
        plan_restore(bad, prof, ["pi"], bundle_dir=b, allow_foreign=True)
    # empty backup partuuid also refused (no silent skip)
    empty = _manifest(_gpt_img("pi", data, pi.start_sector, partuuid=""))
    with pytest.raises(RestoreError, match="partuuid mismatch"):
        plan_restore(empty, prof, ["pi"], bundle_dir=b, allow_foreign=True)


def test_plan_ssh_profile_empty_partuuid_unchanged(tmp_path):
    # full SSH-style profile (model/arch set), one partition with empty partuuid;
    # backup image also empty -> M0 behavior: matches, not refused by identity logic
    prof = _profile()
    for p in prof.partitions:
        if p.partlabel == "pi":
            p.partuuid = ""
    img = _img("pi", PI_DATA)
    img.partuuid = ""
    assert _plan_pi(tmp_path, manifest=_manifest(img), profile=prof)
    # and a non-empty backup partuuid vs empty device partuuid still refuses
    with pytest.raises(RestoreError, match="partuuid mismatch"):
        _plan_pi(tmp_path, manifest=_manifest(_img("pi", PI_DATA)), profile=prof)


def test_plan_blank_manifest_identity_refused_on_ssh_profile(tmp_path):
    m = BackupManifest("0", "now", "", "", 512, None, None, [_img("pi", PI_DATA)])
    with pytest.raises(RestoreError, match="different device"):
        _plan_pi(tmp_path, manifest=m)
