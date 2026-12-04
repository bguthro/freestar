import hashlib

from freestar_recovery.discover import DeviceProfile, Partition
from freestar_recovery.manifest import (
    BackupManifest,
    PartitionImage,
    system_partition_names,
    verify_images,
)


def _img(name="rootfs", filename="rootfs.img", sha="0" * 64):
    return PartitionImage(name, "/dev/mmcblk0p6", filename, 1024, sha, "abcd-06", 2048)


def test_manifest_roundtrip():
    m = BackupManifest(
        tool_version="0.1", created_at="2026-11-13T00:00:00Z", model="Seestar S50",
        arch="aarch64", sector_size=512,
        preamble=_img("preamble", "preamble.img"), backup_gpt=None,
        partitions=[_img(), _img("boot", "boot.img")],
        device_files=["/etc/hostname"],
    )
    m2 = BackupManifest.from_json(m.to_json())
    assert m2 == m
    assert isinstance(m2.partitions[0], PartitionImage)
    assert isinstance(m2.preamble, PartitionImage)
    assert m2.backup_gpt is None


def _profile():
    names = ["uboot", "misc", "boot", "recovery", "pi", "rootfs", "swap", "Seestar"]
    parts = []
    for i, n in enumerate(names, 1):
        data = n == "Seestar"
        parts.append(Partition(i, f"/dev/mmcblk0p{i}", "" if i <= 4 else n, n, f"u{i}",
                               "exfat" if data else "ext4", 1 << 20, i * 2048))
    return DeviceProfile("Seestar S50", "aarch64", "/dev/mmcblk0", "/dev/mmcblk0p6",
                         True, 2048, 512, parts)


def test_system_set_excludes_data_and_swap():
    assert system_partition_names(_profile()) == [
        "uboot", "misc", "boot", "recovery", "pi", "rootfs"]  # no data, no swap


def test_verify_detects_corruption(tmp_path):
    f = tmp_path / "rootfs.img"
    data = b"x" * 4096
    f.write_bytes(data)
    m = BackupManifest("0.1", "t", "m", "a", 512, None, None,
                       [_img(sha=hashlib.sha256(data).hexdigest())], [])
    assert verify_images(m, tmp_path) == []
    f.write_bytes(data[:100])
    problems = verify_images(m, tmp_path)
    assert len(problems) == 1 and "rootfs.img" in problems[0]
    f.unlink()
    assert len(verify_images(m, tmp_path)) == 1


def test_manifest_acquisition_roundtrip_and_default():
    m = BackupManifest("0.1", "t", "m", "a", 512, None, None, [_img()], [],
                       acquisition="usb-loader")
    assert BackupManifest.from_json(m.to_json()).acquisition == "usb-loader"
    legacy = BackupManifest("0.1", "t", "m", "a", 512, None, None, [], [])
    import json
    d = json.loads(legacy.to_json())
    del d["acquisition"]
    assert "acquisition" not in d
    assert BackupManifest.from_json(json.dumps(d)).acquisition == "ssh"
    assert legacy.acquisition == "ssh"


def test_system_set_excludes_data_and_swap_without_fstype():
    # Loader mode has no blkid fstype/label; data and swap are excluded by
    # partlabel alone (case-insensitive), identically to the SSH path.
    names = ["uboot", "misc", "boot", "recovery", "pi", "rootfs", "swap", "seestar"]
    parts = [Partition(i, "", "", n, f"u{i}", "", 1 << 20, i * 2048)
             for i, n in enumerate(names, 1)]
    loader = DeviceProfile("Seestar S50", "aarch64", "", "", True, 2048, 512, parts)
    assert system_partition_names(loader) == names[:-2]  # drops swap + seestar
    assert len(system_partition_names(loader)) == 6
    assert system_partition_names(_profile()) == names[:-2]
