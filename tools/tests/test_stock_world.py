# SPDX-License-Identifier: GPL-3.0-or-later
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
        if f == "mountpoint":  # p8 is mounted; nothing else is
            body += 'case "$*" in *" /boot/Image") exit 0;; esac\nexit 1\n'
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
        # Slave at once, before anything is mounted beneath it.
        i = calls.index(f"mount --bind {src} {w}{src}")
        assert calls[i + 1] == f"mount --make-slave {w}{src}", calls[i:i + 2]
    assert calls[calls.index(f"mount -t overlay -o lowerdir=/run/freestar/stock-p6,upperdir={t}/upper,"
                             f"workdir={t}/work overlay {w}") + 1] == f"mount --make-private {w}"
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
    drop = ["mmcblk0", "mmcblk0p1", "mmcblk0p3", "mmcblk0p6", "mmcblk0boot0",
            "mmcblk0boot1", "mmcblk0rpmb", "loop0", "loop7", "loop-control", "mem", "kmem",
            "port", "mtd0", "nvmem0", "disk/by-partlabel/uboot", "block/179:1", "char/241:0"]
    for n in keep + drop:
        (host / n).parent.mkdir(parents=True, exist_ok=True)
        (host / n).write_text(n)
    host_p8 = host / "mmcblk0p8"
    host_p8.write_text("p8")
    # The one block device the world gets: the partition named "seestar"
    # (p8, the owner's images), found by name. The imager exports it over
    # USB-C with g_mass_storage file=/dev/mmcblk0p8, as on stock.
    sysfs = tmp_path / "sysfs"
    for dev, name in (("mmcblk0p1", "uboot"), ("mmcblk0p3", "boot"), ("mmcblk0p5", "pi"),
                      ("mmcblk0p6", "rootfs"), ("mmcblk0p8", "seestar")):
        (sysfs / "class" / "block" / dev).mkdir(parents=True)
        (sysfs / "class" / "block" / dev / "uevent").write_text(
            f"MAJOR=179\nDEVNAME={dev}\nDEVTYPE=partition\nPARTNAME={name}\n")
    dst = tmp_path / "devout"
    run(tmp_path, "stock-world.sh", ["copy-dev", str(dst)], {"HOSTDEV": str(host), "SYSFS": str(sysfs)})
    for n in keep:
        assert (dst / n).exists(), n
    for n in drop:
        assert not (dst / n).exists(), n
    assert (dst / "mmcblk0p8").read_text() == "p8"
    blocks = [p.name for p in dst.iterdir() if p.name.startswith("mmcblk")]
    assert blocks == ["mmcblk0p8"], blocks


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
        "modprobe -d /stockp6 phy-rockchip-mipi-rx",
        "modprobe -d /stockp6 v4l2-fwnode",
        "insmod /ours/imx462.ko",
        "modprobe -d /stockp6 videobuf2-dma-contig",
        "modprobe -d /stockp6 v4l2-fwnode",
        "insmod /ours/video_rkcif.ko",
        "modprobe -d /stockp6 video_rkisp",
        "modprobe -d /stockp6 video_rkispp",
        "sleep 3",
        # Stock's: our ak09915 has never run on the unit, and the camera path
        # is only stock binaries plus the two validated open drivers.
        "modprobe -d /stockp6 inv-mpu6050-i2c",
        "modprobe -d /stockp6 ak09915",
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
    # A oneshot whose start fails never runs ExecStop: unmount anyway.
    assert "ExecStopPost=/usr/lib/freestar/stock-world.sh stop" in sw
    b = (OVERLAY.parent / "build.sh").read_text()
    assert "freestar-camera.service" in b and "freestar-stock-world.service" in b


def test_new_devices_reach_the_stock_world():
    # Review I3: udev runs RUN+= programs in its own mount namespace, where
    # $W/dev is not a mountpoint, so the copy must run from a host unit. The
    # NPU's /dev/galcore appears only after the world starts (S60NPU_init).
    r = (OVERLAY / "etc" / "udev" / "rules.d" / "61-freestar-stock-dev.rules").read_text()
    rule = next(l for l in r.splitlines() if l.startswith("ACTION"))
    assert 'ACTION=="add"' in rule and 'SUBSYSTEM!="block"' in rule
    assert "/usr/bin/systemctl --no-block start freestar-stock-dev.service" in rule
    assert "stock-world.sh" not in rule
    u = (UNITS / "freestar-stock-dev.service").read_text()
    assert "ExecStart=/usr/lib/freestar/stock-world.sh refresh-dev" in u
    assert "Type=oneshot" in u


def test_samba_shares_images_like_stock():
    # asiair.sh starts the host's smbd/nmbd; stock shares p8 as a guest share.
    t = (OVERLAY / "etc" / "samba" / "smb.conf").read_text()
    share = t.split("[EMMC Images]")[1]
    for line in ("path = /boot/Image", "guest ok = yes", "read only = no", "force user = pi",
                 "browseable = yes", "create mask = 0600", "directory mask = 0700"):
        assert line in share, line
    assert "map to guest = bad user" in t


PROPAGATION = r'''
set -e
mount --make-rshared /
mount -t tmpfs tmpfs /run && mount --make-shared /run
mkdir -p /run/freestar/system /home/pi /boot/Image /run/credentials
mount -t tmpfs tmpfs /boot/Image  # p8, as on the unit: the world needs it mounted
echo keep > /run/freestar/system/marker
mkdir -p /run/freestar/stock-p6
for d in proc sys run tmp dev home/pi boot/Image freestar usr/bin bin; do mkdir -p /run/freestar/stock-p6/$d; done
before=$(findmnt -rn -o TARGET | grep -v '^/run/freestar/stock-' | sort)
OTP=/sys/kernel/uevent_seqnum sh /os/overlay/usr/lib/freestar/stock-world.sh mount
# A host mount made after the world started must not be hidden or broken.
mount -t tmpfs tmpfs /run/credentials
test -f /run/freestar/system/marker || { echo "HOST /run/freestar HIDDEN"; exit 3; }
test -d /run/freestar/stock-p6/sys || { echo "HOST stock-p6 HIDDEN"; exit 3; }
test "$(cat /sys/kernel/uevent_seqnum)" != "" || { echo "HOST sysfs masked"; exit 3; }
sh /os/overlay/usr/lib/freestar/stock-world.sh stop
umount /run/credentials
after=$(findmnt -rn -o TARGET | grep -v '^/run/freestar/stock-' | sort)
test "$before" = "$after" || { echo "HOST MOUNTS CHANGED"; diff <(echo "$before") <(echo "$after"); exit 4; }
test -f /run/freestar/system/marker || { echo "HOST /run/freestar HIDDEN after stop"; exit 5; }
echo OK
'''


def test_stock_world_never_propagates_to_the_host():
    # 2026-12-04, on the unit: /run is shared (systemd), so the world's /run
    # bind joined its peer group and the 4k tmpfs mounted at
    # $W/run/freestar covered the host's /run/freestar.
    import shutil
    import pytest
    if not shutil.which("docker") or subprocess.run(["docker", "info"], capture_output=True).returncode:
        pytest.skip("needs Docker")
    r = subprocess.run(["docker", "run", "--rm", "--privileged", "-v", f"{OVERLAY.parent}:/os:ro",
                        "debian:trixie", "bash", "-c", PROPAGATION],
                       capture_output=True, text=True, timeout=300)
    assert r.returncode == 0 and r.stdout.strip().endswith("OK"), r.stdout + r.stderr


def test_world_systemctl_reaches_the_host(tmp_path):
    # Stock's systemctl (241) ignores requests in a chroot (OBSERVED
    # 2026-12-05: "Running in chroot, ignoring request"), so asiair.sh's
    # restarts of hostapd and dnsmasq were dropped. The override has to
    # survive sudo (sudo -u pi asiair.sh, then its own sudo systemctl).
    w, env = world_env(tmp_path)
    calls = run(tmp_path, "stock-world.sh", ["run"], env)
    for c in (c for c in calls if c.startswith("chroot")):
        assert "SYSTEMD_IGNORE_CHROOT=1" in c, c
    (tmp_path / "hostdev").mkdir()
    run(tmp_path, "stock-world.sh", ["mount"], env)
    keep = w / "etc" / "sudoers.d" / "freestar-stock-world"
    assert keep.read_text() == 'Defaults env_keep += "SYSTEMD_IGNORE_CHROOT"\n'
    assert oct(keep.stat().st_mode & 0o777) == "0o440"


def test_hostapd_conf_from_stock(tmp_path):
    # Debian 13's hostapd rejects stock's lowercase country_code (OBSERVED
    # 2026-12-05: "Invalid country_code 'us'"); ZWO's file is never changed.
    src = tmp_path / "wlan0.conf"
    src.write_text("interface=uap0\ncountry_code=us\nssid=S50_test\nwpa_passphrase=secret\n")
    dst = tmp_path / "run" / "hostapd.conf"
    r = subprocess.run(["sh", str(LIB / "hostapd-conf.sh")], capture_output=True, text=True,
                       env=dict(os.environ, SRC=str(src), DST=str(dst)))
    assert r.returncode == 0, r.stderr
    assert dst.read_text() == "interface=uap0\ncountry_code=US\nssid=S50_test\nwpa_passphrase=secret\n"
    assert oct(dst.stat().st_mode & 0o777) == "0o600"
    assert src.read_text().count("country_code=us") == 1
    d = (UNITS / "hostapd.service.d" / "freestar.conf").read_text()
    assert "ConditionFileNotEmpty=\nConditionFileNotEmpty=/home/pi/wlan0.conf" in d
    assert "ExecStartPre=/usr/lib/freestar/hostapd-conf.sh" in d
    default = (OVERLAY / "etc" / "default" / "hostapd").read_text()
    assert 'DAEMON_CONF="/run/freestar/hostapd.conf"' in default


# --- P3 Task 12: P2 review leftovers ----------------------------------------

def test_stock_world_needs_p8_mounted(tmp_path):
    # Without p8 at /boot/Image the world's images would land on p6.
    w, env = world_env(tmp_path)
    (tmp_path / "hostdev").mkdir()
    bin_, calls = fakes(tmp_path, {"mountpoint": 'echo "mountpoint $*" >> "$CALLS"\nexit 1\n'})
    e = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", CALLS=str(calls), **env)
    for cmd in ("mount", "start"):
        r = subprocess.run(["sh", str(LIB / "stock-world.sh"), cmd], env=e, capture_output=True,
                           text=True)
        assert r.returncode != 0 and "/boot/Image" in r.stderr, cmd
    assert not any(c.startswith("mount ") for c in calls.read_text().splitlines())
    u = (UNITS / "freestar-stock-world.service").read_text()
    assert "Requires=home-pi.mount boot-Image.mount" in u


def test_stock_dev_skips_every_block_device_but_p8(tmp_path):
    # By kind, not only by name: any block device the host has (here an
    # unexpected "sda" and "zram0") stays out; p8 alone goes in.
    host = tmp_path / "hostdev"
    host.mkdir()
    sysfs = tmp_path / "sysfs"
    for dev, name in (("mmcblk0p8", "seestar"), ("sda", None), ("zram0", None)):
        (host / dev).write_text(dev)
        d = sysfs / "class" / "block" / dev
        d.mkdir(parents=True)
        (d / "uevent").write_text(f"DEVNAME={dev}\n" + (f"PARTNAME={name}\n" if name else ""))
    (host / "video0").write_text("v")
    dst = tmp_path / "out"
    run(tmp_path, "stock-world.sh", ["copy-dev", str(dst)], {"HOSTDEV": str(host), "SYSFS": str(sysfs)})
    assert sorted(p.name for p in dst.iterdir()) == ["mmcblk0p8", "video0"]


def test_ak09915_try_open(tmp_path):
    sysfs = tmp_path / "sys"
    for p in ("module/video_rkcif/parameters/clr_unready_dev",
              "module/video_rkisp/parameters/clr_unready_dev",
              "devices/platform/rkcif_mipi_lvds/compact_test"):
        (sysfs / p).parent.mkdir(parents=True, exist_ok=True)
        (sysfs / p).write_text("0\n")
    tryopen = tmp_path / "try-open"
    modinfo = {"modinfo": 'case "$*" in *ak09915*) echo industrialio;; *) echo;; esac\n'}
    env = {"STOCK": "/stockp6", "SYSFS": str(sysfs), "OURS": "/ours", "TRYOPEN": str(tryopen)}
    calls = run(tmp_path, "camera-modules.sh", [], env, modinfo)
    assert calls[-1] == "modprobe -d /stockp6 ak09915"
    tryopen.write_text("bcmdhd\nak09915\n")
    (tmp_path / "calls").unlink()
    calls = run(tmp_path, "camera-modules.sh", [], env, modinfo)
    assert calls[-2:] == ["modprobe -d /stockp6 industrialio", "insmod /ours/ak09915.ko"]


def test_stock_world_blocks_zwo_upgrades(tmp_path):
    """2026-12-06: ZWO's updater run under Freestar kept its p5 writes and lost
    its p6 writes (tmpfs upper), leaving the unit half-upgraded. Its first
    step unpacks into /tmp/zwo/update, so that directory is an empty read-only
    tmpfs inside the world: the upgrade fails at the start and changes
    nothing. The host's own /tmp/zwo/update is untouched (slave bind)."""
    w, env = world_env(tmp_path)
    (tmp_path / "hostdev").mkdir()
    calls = run(tmp_path, "stock-world.sh", ["mount"], env)
    block = f"mount -t tmpfs -o ro,mode=0755,size=4k tmpfs {w}/tmp/zwo/update"
    assert block in calls, calls
    # After /tmp is bound and made slave, never before: else the mask would sit
    # under the bind and the world would see the host's directory.
    assert calls.index(block) > calls.index(f"mount --make-slave {w}/tmp")
    assert (w / "tmp" / "zwo" / "update").is_dir()
    # Said out loud, so a failed upgrade has a reason in the journal.
    env2 = dict(env, W=str(tmp_path / "world2"), T=str(tmp_path / "t2"))  # fresh: the first run left 0440 files
    r = subprocess.run(["sh", str(LIB / "stock-world.sh"), "mount"],
                       env=dict(os.environ, PATH=f"{tmp_path / 'bin'}:{os.environ['PATH']}", **env2),
                       capture_output=True, text=True)
    assert "ZWO upgrades are blocked" in r.stdout + r.stderr


def test_the_upgrade_block_is_documented():
    t = (OVERLAY.parent / "README.md").read_text()
    assert "/tmp/zwo/update" in t and "upgrade" in t.lower()


def test_the_focuser_is_kept_from_stock_under_the_hand_over(tmp_path):
    """freestar-optics owns it then: two programs able to move it would lose its position. The wheel's device also runs the LEDs."""
    host = tmp_path / "hostdev"
    host.mkdir()
    for n in ("eaf-misc", "pwm-gpio-misc"):
        (host / n).write_text(n)
    flag = tmp_path / "camera-handover"
    for name, want in (("off", ["eaf-misc", "pwm-gpio-misc"]), ("on", ["pwm-gpio-misc"])):
        if name == "on":
            flag.write_text("")
        dst = tmp_path / name
        run(tmp_path, "stock-world.sh", ["copy-dev", str(dst)], {"HOSTDEV": str(host), "SYSFS": str(tmp_path / "sysfs"), "HANDOVER_FLAG": str(flag)})
        assert sorted(p.name for p in dst.iterdir()) == want, name
