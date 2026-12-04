# SPDX-License-Identifier: GPL-2.0
"""The stock world (ZWO's daemons in stock p6, chrooted, sharing the host's
namespaces) and the late camera stack (P2, Task 6). Facts from
docs/research/stock-host-contract.md."""
import os
import subprocess
from pathlib import Path

OVERLAY = Path(__file__).resolve().parent.parent.parent / "os" / "overlay"
LIB = OVERLAY / "usr" / "lib" / "freestar"
UNITS = OVERLAY / "etc" / "systemd" / "system"

LOG_FAKES = ("mount", "umount", "chroot", "modprobe", "insmod", "sleep", "mountpoint")


def fakes(tmp_path, extra=None):
    bin_ = tmp_path / "bin"
    bin_.mkdir(exist_ok=True)
    calls = tmp_path / "calls"
    for f in LOG_FAKES:
        body = f'echo "{f} $*" >> "{calls}"\n'
        if f == "mountpoint":
            body += "exit 1\n"
        (bin_ / f).write_text("#!/bin/sh\n" + body)
        os.chmod(bin_ / f, 0o755)
    for name, body in (extra or {}).items():
        (bin_ / name).write_text("#!/bin/sh\n" + body)
        os.chmod(bin_ / name, 0o755)
    return bin_, calls


def run(tmp_path, script, args, env_extra, extra_fakes=None):
    bin_, calls = fakes(tmp_path, extra_fakes)
    env = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", **env_extra)
    r = subprocess.run(["sh", str(LIB / script), *args], env=env, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return calls.read_text().splitlines() if calls.exists() else []


def world_env(tmp_path):
    w = tmp_path / "world"
    return w, {"STOCK": "/run/freestar/stock-p6", "W": str(w), "T": str(tmp_path / "t"),
               "HOSTDEV": str(tmp_path / "hostdev"), "NOEXEC": "1"}


def test_stock_world_mount_plan(tmp_path):
    w, env = world_env(tmp_path)
    (tmp_path / "hostdev").mkdir()
    calls = run(tmp_path, "stock-world.sh", ["mount"], env)
    t = tmp_path / "t"
    assert f"mount -t tmpfs -o mode=0755 tmpfs {t}" in calls
    assert (f"mount -t overlay -o lowerdir=/run/freestar/stock-p6,upperdir={t}/upper,"
            f"workdir={t}/work overlay {w}") in calls
    binds = {c.split()[-2]: c.split()[-1] for c in calls if c.startswith("mount --bind")}
    for src in ("/proc", "/sys", "/run", "/tmp", "/home/pi", "/boot/Image", "/dev/pts", "/dev/shm"):
        assert binds.get(src) == f"{w}{src}", (src, binds)
    # Never recursive: /run's and /sys's submounts (the rw /run/freestar/system) stay out.
    assert not any("--rbind" in c for c in calls)
    # Hidden inside the world: Freestar's own files on p6, and its /run/freestar.
    assert f"mount -t tmpfs -o mode=0755,size=4k tmpfs {w}/freestar" in calls
    assert f"mount -t tmpfs -o mode=0755,size=4k tmpfs {w}/run/freestar" in calls
    # The OTP (stock-host-contract.md §7).
    assert f"mount --bind /dev/null {w}/sys/bus/nvmem/devices/rockchip-otp0/nvmem" in calls
    # The filtered /dev is a tmpfs, never the host's devtmpfs.
    assert f"mount -t tmpfs -o mode=0755,size=1m tmpfs {w}/dev" in calls
    assert not any(c.startswith("mount --bind /dev ") for c in calls)


def test_stock_dev_excludes_block_and_otp(tmp_path):
    host = tmp_path / "hostdev"
    keep = ["video0", "media0", "ttyFIQ0", "null", "zero", "urandom", "galcore", "eaf-misc",
            "pwm-gpio-misc", "pwrled-misc", "i2c-0", "mpp_service", "rga", "dri/card0",
            "snd/controlC0", "bus/usb/001/001", "v4l-subdev0", "net/tun", "rfkill"]
    drop = ["mmcblk0", "mmcblk0p1", "mmcblk0p3", "mmcblk0p6", "mmcblk0p8", "mmcblk0boot0",
            "mmcblk0boot1", "mmcblk0rpmb", "loop0", "loop7", "loop-control", "mem", "kmem",
            "port", "mtd0", "nvmem0", "disk/by-partlabel/uboot", "block/179:1", "char/241:0"]
    for n in keep + drop:
        (host / n).parent.mkdir(parents=True, exist_ok=True)
        (host / n).write_text(n)
    dst = tmp_path / "devout"
    run(tmp_path, "stock-world.sh", ["copy-dev", str(dst)], {"HOSTDEV": str(host)})
    for n in keep:
        assert (dst / n).exists(), n
    for n in drop:
        assert not (dst / n).exists(), n


def test_stock_world_starts_daemon_path_not_rc_local(tmp_path):
    w, env = world_env(tmp_path)
    calls = run(tmp_path, "stock-world.sh", ["run"], env)
    ch = [c for c in calls if c.startswith("chroot")]
    assert ch, calls
    assert all(c.startswith(f"chroot {w} ") for c in ch)
    assert any("sudo -u pi /home/pi/ASIAIR/asiair.sh" in c for c in ch)
    assert any("sudo -u pi /etc/zwo/test_asiair_file.sh" in c for c in ch)
    assert not any("rc.local" in c for c in calls)
    code = [l for l in (LIB / "stock-world.sh").read_text().splitlines()
            if not l.lstrip().startswith("#")]
    assert not any("rc.local" in l for l in code)


def test_camera_modules_order(tmp_path):
    sysfs = tmp_path / "sys"
    for p in ("module/video_rkcif/parameters/clr_unready_dev",
              "module/video_rkisp/parameters/clr_unready_dev",
              "devices/platform/rkcif_mipi_lvds/compact_test"):
        (sysfs / p).parent.mkdir(parents=True, exist_ok=True)
        (sysfs / p).write_text("0\n")
    calls = run(tmp_path, "camera-modules.sh", [],
                {"STOCK": "/stockp6", "SYSFS": str(sysfs), "OURS": "/ours"},
                {"modinfo": 'case "$*" in *imx462*) echo v4l2-fwnode;; *video_rkcif*) echo videobuf2-dma-contig,v4l2-fwnode;; *) echo;; esac\n'})
    seq = [c for c in calls if c.startswith(("modprobe", "insmod", "sleep"))]
    assert seq == [
        "modprobe -d /stockp6 v4l2-fwnode",
        "insmod /ours/imx462.ko",
        "modprobe -d /stockp6 videobuf2-dma-contig",
        "modprobe -d /stockp6 v4l2-fwnode",
        "insmod /ours/video_rkcif.ko",
        "modprobe -d /stockp6 video_rkisp",
        "modprobe -d /stockp6 video_rkispp",
        "sleep 3",
        "modprobe ak09915",
    ], seq
    assert (sysfs / "module/video_rkcif/parameters/clr_unready_dev").read_text() == "1\n"
    assert (sysfs / "module/video_rkisp/parameters/clr_unready_dev").read_text() == "1\n"
    assert (sysfs / "devices/platform/rkcif_mipi_lvds/compact_test").read_text() == "1 1 1 0\n"


def test_units_order():
    cam = (UNITS / "freestar-camera.service").read_text()
    assert "After=network-online.target ssh.service" in cam
    sw = (UNITS / "freestar-stock-world.service").read_text()
    assert "After=freestar-camera.service" in sw and "Requires=home-pi.mount" in sw
    assert "ExecStart=/usr/lib/freestar/stock-world.sh start" in sw
    assert "ExecStop=/usr/lib/freestar/stock-world.sh stop" in sw
    b = (OVERLAY.parent / "build.sh").read_text()
    assert "freestar-camera.service" in b and "freestar-stock-world.service" in b


def test_new_devices_reach_the_stock_world():
    r = (OVERLAY / "etc" / "udev" / "rules.d" / "61-freestar-stock-dev.rules").read_text()
    assert 'ACTION=="add"' in r and "stock-world.sh refresh-dev" in r


def test_samba_shares_images_like_stock():
    # asiair.sh starts the host's smbd/nmbd; stock shares p8 as a guest share.
    t = (OVERLAY / "etc" / "samba" / "smb.conf").read_text()
    share = t.split("[EMMC Images]")[1]
    for line in ("path = /boot/Image", "guest ok = yes", "read only = no", "force user = pi",
                 "browseable = yes", "create mask = 0600", "directory mask = 0700"):
        assert line in share, line
    assert "map to guest = bad user" in t
