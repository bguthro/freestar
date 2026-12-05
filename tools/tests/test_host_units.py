# SPDX-License-Identifier: GPL-3.0-or-later
"""The Freestar host's boot-to-SSH units and scripts (P2, Task 4).
Facts come from docs/research/stock-host-contract.md."""
import os
import re
import subprocess
from pathlib import Path

OVERLAY = Path(__file__).resolve().parent.parent.parent / "os" / "overlay"
LIB = OVERLAY / "usr" / "lib" / "freestar"
UNITS = OVERLAY / "etc" / "systemd" / "system"
BCMDHD = "/lib/modules/4.19.111/kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd_wifi6/bcmdhd.ko"
CAMERA = ("imx462", "video_rkcif", "video_rkisp", "video_rkispp", "eaf", "pwm_gpio",
          "pwrled_gpio", "galcore", "ak09915")
WRITERS = ("cp", "mv", "rm", "ln", "touch", "mkdir", "install", "tee", "dd", "chmod", "chown")


def overlay_files():
    return [p for p in OVERLAY.rglob("*") if p.is_file()]


def test_host_mounts_never_write_stock_p6():
    for p in overlay_files():
        t = p.read_text(errors="replace")
        # p6 is reached only through the initramfs's views, never as a device.
        assert "mmcblk0p6" not in t and "partlabel/rootfs" not in t, p
        for line in t.splitlines():
            if "stock-p6" not in line or line.lstrip().startswith("#"):
                continue
            assert not re.search(r">\s*\S*stock-p6", line), (p, line)
            words = line.split()
            for i, w in enumerate(words):
                if w in WRITERS:
                    args = [a for a in words[i + 1:] if not a.startswith("-")]
                    if args:
                        assert "stock-p6" not in args[-1], (p, line)
            assert "remount,rw" not in line and "o rw" not in line, (p, line)


def run_script(tmp_path, name, env_extra):
    bin_ = tmp_path / "bin"
    bin_.mkdir(exist_ok=True)
    calls = tmp_path / "calls"
    for f in ("insmod", "modprobe"):
        (bin_ / f).write_text(f'#!/bin/sh\necho "{f} $*" >> "{calls}"\n')
        os.chmod(bin_ / f, 0o755)
    env = dict(os.environ, PATH=f"{bin_}:{os.environ['PATH']}", **env_extra)
    r = subprocess.run(["sh", str(LIB / name)], env=env, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return calls.read_text().splitlines() if calls.exists() else []


def stock_tree(tmp_path):
    st = tmp_path / "stock"
    (st / "etc" / "ssh").mkdir(parents=True)
    for k in ("ed25519", "rsa", "ecdsa"):
        (st / "etc" / "ssh" / f"ssh_host_{k}_key").write_text(f"priv {k}\n")
        os.chmod(st / "etc" / "ssh" / f"ssh_host_{k}_key", 0o600)
        (st / "etc" / "ssh" / f"ssh_host_{k}_key.pub").write_text(f"pub {k}\n")
    (st / "etc" / "hostname").write_text("SeeStar\n")
    (st / "etc" / "timezone").write_text("America/New_York\n")
    os.symlink("/usr/share/zoneinfo/America/New_York", st / "etc" / "localtime")
    return st


def test_stock_identity_copies_keys_and_hostname(tmp_path):
    st = stock_tree(tmp_path)
    dest = tmp_path / "dest"
    (dest / "etc" / "ssh").mkdir(parents=True)
    (dest / "etc" / "hostname").write_text("localhost\n")
    run_script(tmp_path, "stock-identity.sh", {"STOCK": str(st), "DEST": str(dest)})
    key = dest / "etc" / "ssh" / "ssh_host_ed25519_key"
    assert key.read_text() == "priv ed25519\n"
    assert oct(key.stat().st_mode & 0o777) == "0o600"
    assert (dest / "etc" / "hostname").read_text() == "SeeStar\n"
    assert "SeeStar" in (dest / "etc" / "hosts").read_text()
    assert (dest / "etc" / "timezone").read_text() == "America/New_York\n"
    assert os.readlink(dest / "etc" / "localtime") == "/usr/share/zoneinfo/America/New_York"
    # Only when missing: a key Freestar already has is kept.
    key.write_text("ours\n")
    run_script(tmp_path, "stock-identity.sh", {"STOCK": str(st), "DEST": str(dest)})
    assert key.read_text() == "ours\n"


def test_early_modules_loads_wifi_from_stock(tmp_path):
    calls = run_script(tmp_path, "early-modules.sh", {"STOCK": "/stockp6"})
    assert f"insmod /stockp6{BCMDHD}" in calls
    assert "modprobe exfat" in calls
    for m in CAMERA:
        assert not any(m in c for c in calls), m


def test_camera_modules_do_not_autoload():
    t = (OVERLAY / "etc" / "modprobe.d" / "freestar-camera.conf").read_text()
    # The ISP modules too: stock loads them from rc.local, never by alias, and
    # once the kernel tree is indexed ours could autoload before the network.
    # Likewise the MIPI PHY (camera path) and the IMU: once the kernel tree is
    # indexed, our builds of them would autoload, and only stock's have run.
    for m in ("imx462", "video_rkcif", "ak09915", "video_rkisp", "video_rkispp",
              "phy_rockchip_mipi_rx", "inv_mpu6050_i2c"):
        assert re.search(rf"^blacklist {m}$", t, re.M), m


def unit(name):
    return (UNITS / name).read_text()


def test_mount_units_match_stock():
    pi = unit("home-pi.mount")
    assert "What=/dev/disk/by-partlabel/pi" in pi and "Type=ext4" in pi
    assert "Options=defaults,nofail,noatime,rw" in pi
    img = unit("boot-Image.mount")
    assert "What=/dev/disk/by-partlabel/seestar" in img and "Type=exfat" in img
    assert "Options=nofail,uid=1000,gid=1000,iocharset=utf8,rw" in img


def test_wifi_station_runs_from_the_host():
    w = unit("freestar-wifi.service")
    # A copy: Debian 13's wpa_supplicant rewrote stock's file on a save
    # (OBSERVED 2026-12-05, "mesh_fwding=1"), and stock then failed to join.
    assert "-iwlan0" in w and "-c/run/freestar/wpa_supplicant.conf" in w
    assert "ExecStartPre=/usr/lib/freestar/wpa-conf.sh" in w
    assert "After=freestar-early-modules.service" in w
    assert "sys-subsystem-net-devices-wlan0.device" in w
    hostapd = (OVERLAY / "etc" / "default" / "hostapd").read_text()
    assert 'DAEMON_CONF="/run/freestar/hostapd.conf"' in hostapd  # from /home/pi/wlan0.conf
    assert "/tmp/zwo/log/hostapd.log" in hostapd
    tmpf = (OVERLAY / "etc" / "tmpfiles.d" / "freestar.conf").read_text()
    assert re.search(r"^d /tmp/zwo/log 0777", tmpf, re.M)


def test_units_are_enabled_by_the_build():
    t = (OVERLAY.parent / "build.sh").read_text()
    for u in ("home-pi.mount", "boot-Image.mount", "freestar-stock-identity.service",
              "freestar-early-modules.service", "freestar-wifi.service"):
        assert u in t, u
    # stock's keys are used instead: the build removes Debian's
    assert 'strip_nondeterminism "$1"' in t
    assert '"$1"/etc/ssh/ssh_host_*' in (OVERLAY.parent / "lib.sh").read_text()


def test_hostapd_waits_for_zwo():
    # Stock runs hostapd only after asiair.sh creates uap0 and restarts it;
    # Debian would enable it at boot, before uap0 exists.
    t = (OVERLAY.parent / "build.sh").read_text()
    assert "systemctl unmask hostapd.service" in t
    assert "systemctl disable hostapd.service" in t


def test_wpa_conf_copy_is_private_and_fresh(tmp_path):
    # P3: the copy is made on every start (after any write-back, see
    # test_wpa.py); stock's file is never the one the host daemon runs on.
    src = tmp_path / "wpa_supplicant.conf"
    src.write_text('update_config=1\nnetwork={\n\tssid="home"\n}\n')
    dst = tmp_path / "run" / "wpa_supplicant.conf"
    env = dict(os.environ, SRC=str(src), DST=str(dst), WRITEBACK="true",
               PREV=str(tmp_path / "prev"))
    r = subprocess.run(["sh", str(LIB / "wpa-conf.sh")], env=env, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert dst.read_text() == src.read_text()
    assert oct(dst.stat().st_mode & 0o777) == "0o600"
    src.write_text('update_config=1\nnetwork={\n\tssid="edited on p5"\n}\n')
    subprocess.run(["sh", str(LIB / "wpa-conf.sh")], env=env, check=True)
    assert dst.read_text() == src.read_text()


def test_wpa_conf_keeps_the_copy_if_write_back_fails(tmp_path):
    src = tmp_path / "wpa_supplicant.conf"
    src.write_text("update_config=1\n")
    dst = tmp_path / "wpa.conf"
    dst.write_text("saved this boot\n")
    env = dict(os.environ, SRC=str(src), DST=str(dst), WRITEBACK="false",
               PREV=str(tmp_path / "prev"))
    r = subprocess.run(["sh", str(LIB / "wpa-conf.sh")], env=env, capture_output=True, text=True)
    assert r.returncode == 0 and "write-back" in r.stderr
    assert dst.read_text() == "saved this boot\n" and src.read_text() == "update_config=1\n"


def test_p5_wifi_writer_is_only_the_write_back():
    # The only host units that write /home/pi/wpa_supplicant.conf are the
    # write-back (stock's form, previous kept) and the copy's ExecStartPre.
    writers = sorted(p.name for p in UNITS.rglob("*") if p.is_file()
                     and ("wpa-writeback" in p.read_text() or "wpa-conf.sh" in p.read_text()))
    assert writers == ["freestar-wifi.service", "freestar-wpa-writeback.service"]


def test_no_host_daemon_runs_on_a_p5_file():
    # Host daemons are newer than stock's: anything they write to p5 must be
    # readable by stock. So they only ever get copies of p5 configuration.
    for p in UNITS.rglob("*"):
        if p.is_file():
            for line in p.read_text().splitlines():
                if line.startswith(("ExecStart=", "ExecStartPre=", "ExecReload=")):
                    assert "/home/pi/" not in line, (p, line)
    for f in (OVERLAY / "etc" / "default").glob("*"):
        assert "/home/pi/" not in "".join(l for l in f.read_text().splitlines(True)
                                          if not l.startswith("#")), f
