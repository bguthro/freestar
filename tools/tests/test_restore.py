import hashlib

import pytest

from seestar_recovery.discover import DeviceProfile, Partition
from seestar_recovery.manifest import BackupManifest, PartitionImage
from seestar_recovery.restore import RestoreError, plan_restore, restore_via_ssh
from seestar_recovery.ssh import RunResult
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


def _img(name, data, size=None, sha=None):
    return PartitionImage(
        name=name, source_dev="/dev/x", filename=f"{name}.img",
        size_bytes=len(data) if size is None else size,
        sha256=sha or hashlib.sha256(data).hexdigest(), partuuid="u", start_sector=0,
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
    r = FakeRunner({
        "umount": RunResult(0, b"", b""),
        "dd of=": RunResult(0, b"", b""),
        "sync": RunResult(0, b"", b""),
        "mount": RunResult(0, mount_out, b""),
    })
    restore_via_ssh(r, acts, ROOT)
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
    r = FakeRunner({"mount": RunResult(0, b"/dev/mmcblk0p6 on / type ext4 (ro)\n", b"")})
    with pytest.raises(RestoreError, match="live root"):
        restore_via_ssh(r, acts, ROOT)
    assert not any("dd" in c for c in r.calls)


def test_restore_via_ssh_dd_failure_raises(tmp_path):
    b = _bundle(tmp_path, pi=PI_DATA)
    acts = plan_restore(_manifest(_img("pi", PI_DATA)), _profile(), ["pi"], bundle_dir=b)
    r = FakeRunner({"dd of=": RunResult(1, b"", b"boom"), "mount": RunResult(0, b"", b"")})
    with pytest.raises(RestoreError, match="boom"):
        restore_via_ssh(r, acts, ROOT)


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
    r = FakeRunner({"mount": RunResult(0, b"/dev/root on / type ext4 (ro)\n", b"")})
    with pytest.raises(RestoreError, match="live root"):
        restore_via_ssh(r, acts, ROOT)
    assert not any("dd" in c for c in r.calls)


def test_restore_via_ssh_reguards_handbuilt_uboot(tmp_path):
    from seestar_recovery.restore import RestoreAction

    a = RestoreAction("uboot", tmp_path / "uboot.img", "/dev/mmcblk0p1", 512)
    r = FakeRunner({"mount": RunResult(0, b"", b"")})
    with pytest.raises(RestoreError, match="bootloader"):
        restore_via_ssh(r, [a], ROOT, bootloader_dev="/dev/mmcblk0p1")
    a2 = RestoreAction("x", tmp_path / "x.img", "/dev/mmcblk0p1", 512)
    with pytest.raises(RestoreError, match="bootloader"):
        restore_via_ssh(r, [a2], ROOT, bootloader_dev="/dev/mmcblk0p1")
    assert not any("dd" in c for c in r.calls)
