# SPDX-License-Identifier: GPL-3.0-or-later
"""os/: the Freestar root image build (P2, Task 3)."""
import os
import re
import subprocess
from pathlib import Path

OS = Path(__file__).resolve().parent.parent.parent / "os"
GATE = 400 * 1024 * 1024  # 419430400: spec §7.1, the root image must fit the update budget


def conf():
    return dict(re.findall(r"^(\w+)=(\S+)$", (OS / "build.conf").read_text(), re.M))


def test_build_conf_pins_snapshot():
    c = conf()
    assert re.fullmatch(r"\d{8}T\d{6}Z", c["SNAPSHOT"])
    assert c["SUITE"] == "trixie"
    assert c["ARCH"] == "armhf"


def packages():
    return {l.split("#")[0].strip() for l in (OS / "packages.txt").read_text().splitlines()} - {""}


def test_packages_cover_the_host():
    need = set("systemd systemd-sysv udev openssh-server sudo wpasupplicant hostapd "
               "iptables avahi-daemon kmod iproute2 apt busybox-static".split())
    # docs/research/stock-host-contract.md, "Stand-ins": dnsmasq, dhcpcd, iw, Samba.
    need |= {"dnsmasq", "dhcpcd", "iw", "samba"}
    assert need <= packages()


def _gate(tmp_path, size):
    f = tmp_path / "root.sqfs"
    with open(f, "wb") as fh:
        fh.truncate(size)
    return subprocess.run(["sh", "-c", '. "$1"; size_gate "$2"', "sh", str(OS / "lib.sh"), str(f)],
                          capture_output=True, text=True)


def test_root_size_gate(tmp_path):
    assert _gate(tmp_path, GATE).returncode == 0
    r = _gate(tmp_path, GATE + 1)
    assert r.returncode != 0 and "400 MiB" in r.stderr


def test_overlay_has_user_pi():
    t = (OS / "build.sh").read_text()
    # uid/gid 1000 and stock's groups (stock-host-contract.md §6); home is p5, not created.
    assert re.search(r"useradd .*-u 1000 .*-U", t) or re.search(r"useradd .*-U .*-u 1000", t)
    assert "-M -d /home/pi" in t
    for g in "adm dialout cdrom sudo audio video plugdev users input netdev spi i2c gpio".split():
        assert re.search(rf"\b{g}\b", t), g
    sudo = OS / "overlay" / "etc" / "sudoers.d" / "010_pi-nopasswd"
    assert sudo.read_text().strip() == "pi ALL=(ALL) NOPASSWD: ALL"


def test_module_tree_swaps_in_open_drivers():
    t = (OS / "build.sh").read_text() + (OS / "lib.sh").read_text()
    # In-tree modules that must not autoload ahead of the unit's own bcmdhd
    # or our open drivers.
    for m in ("bcmdhd.ko", "imx462.ko", "video_rkcif.ko"):
        assert m in t
    assert "updates" in t and "install_modules" in t
    assert "depmod" in t


def test_build_pins_hostname():
    # Two builds differed only in /etc/hostname (the container's name) on
    # 2026-12-04; stock-identity.sh replaces "localhost" with stock's at boot.
    assert 'echo localhost > "$1"/etc/hostname' in (OS / "build.sh").read_text()


def test_install_modules_lands_under_krel(tmp_path):
    # 2026-12-04: cp into a missing lib/modules put the tree at
    # /usr/lib/modules/kernel, so depmod indexed only updates/ and ak09915's
    # dependency (industrialio-triggered-buffer) could not be found.
    kout = tmp_path / "kout"
    src = kout / "modules" / "lib" / "modules" / "4.19.111"
    for ko in ("kernel/drivers/iio/buffer/industrialio-triggered-buffer.ko",
               "kernel/drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd/bcmdhd.ko",
               "kernel/drivers/media/i2c/imx462.ko",
               "kernel/drivers/media/platform/rockchip/cif/video_rkcif.ko",
               "kernel/drivers/media/platform/rockchip/isp/video_rkisp.ko"):
        (src / ko).parent.mkdir(parents=True, exist_ok=True)
        (src / ko).write_text(ko)
    (src / "modules.builtin").write_text("")
    os.symlink("/obj", src / "build")
    os.symlink("/src", src / "source")
    (kout / "extra").mkdir()
    for ko in ("ak09915.ko", "imx462.ko"):
        (kout / "extra" / ko).write_text("ours")
    (kout / "insmod-only").mkdir()
    (kout / "insmod-only" / "bcmdhd.ko").write_text("ours")  # test_bcmdhd.py
    root = tmp_path / "root"
    (root / "usr" / "lib").mkdir(parents=True)
    os.symlink("usr/lib", root / "lib")  # merged-usr, as Debian 13
    r = subprocess.run(["sh", "-c", '. "$1"; install_modules "$2" "$3" 4.19.111',
                        "sh", str(OS / "lib.sh"), str(kout), str(root)],
                       capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    m = root / "usr" / "lib" / "modules" / "4.19.111"
    assert (m / "kernel/drivers/iio/buffer/industrialio-triggered-buffer.ko").is_file()
    assert (m / "kernel/drivers/media/platform/rockchip/isp/video_rkisp.ko").is_file()
    assert (m / "modules.builtin").is_file()
    assert not (root / "usr" / "lib" / "modules" / "kernel").exists()
    for gone in ("net/wireless/rockchip_wlan/rkwifi/bcmdhd/bcmdhd.ko", "media/i2c/imx462.ko",
                 "media/platform/rockchip/cif/video_rkcif.ko"):
        assert not (m / "kernel/drivers" / gone).exists(), gone
    assert (m / "updates" / "ak09915.ko").read_text() == "ours"
    assert not (m / "build").exists() and not (m / "source").exists()
    # And the build uses it, then checks depmod saw the kernel tree.
    b = (OS / "build.sh").read_text()
    assert "install_modules" in b
    assert "industrialio-triggered-buffer.ko" in b


STOCK_GIDS = {"input": 105, "netdev": 109, "gpio": 997, "i2c": 998, "spi": 999}  # contract §6


def _align(tmp_path, group_text):
    root = tmp_path / "root"
    (root / "etc").mkdir(parents=True)
    (root / "etc" / "group").write_text(group_text)
    r = subprocess.run(["sh", "-c", '. "$1"; NO_CHGRP=1 align_gids "$2"', "sh",
                        str(OS / "lib.sh"), str(root)], capture_output=True, text=True)
    return r, (root / "etc" / "group").read_text()


def test_align_gids_to_stock(tmp_path):
    # OBSERVED 2026-12-05: host netdev was 102, stock's 109, so pi inside the
    # stock world was refused wpa_supplicant's socket (the app's station
    # state came back empty).
    r, g = _align(tmp_path, "root:x:0:\nnetdev:x:102:pi\ninput:x:995:\ngpio:x:987:pi\n"
                            "i2c:x:988:pi\nspi:x:989:pi\npi:x:1000:\n")
    assert r.returncode == 0, r.stderr
    got = {l.split(":")[0]: int(l.split(":")[2]) for l in g.splitlines()}
    for name, gid in STOCK_GIDS.items():
        assert got[name] == gid, name
    assert got["root"] == 0 and got["pi"] == 1000
    assert "netdev:x:109:pi\n" in g


def test_align_gids_refuses_a_collision(tmp_path):
    r, _ = _align(tmp_path, "input:x:105:\nnetdev:x:102:pi\nsystemd-journal:x:109:\n")
    assert r.returncode != 0 and "109" in r.stderr
    assert "align_gids" in (OS / "build.sh").read_text()


def test_reserve_gids_before_systemd(tmp_path):
    # On the unit's first image, systemd's dynamic groups took 997-999 (stock's
    # gpio, i2c, spi), so the groups are made with stock's gids before
    # systemd is installed (mmdebstrap's essential hook).
    root = tmp_path / "root"
    (root / "etc").mkdir(parents=True)
    (root / "etc" / "group").write_text("root:x:0:\nusers:x:100:\n")
    (root / "etc" / "gshadow").write_text("root:*::\nusers:*::\n")
    run = lambda: subprocess.run(["sh", "-c", '. "$1"; reserve_gids "$2"', "sh",
                                  str(OS / "lib.sh"), str(root)], capture_output=True, text=True)
    r = run()
    assert r.returncode == 0, r.stderr
    r = run()  # idempotent
    assert r.returncode == 0, r.stderr
    g = (root / "etc" / "group").read_text()
    for name, gid in STOCK_GIDS.items():
        assert g.count(f"{name}:x:{gid}:\n") == 1, name
    gs = (root / "etc" / "gshadow").read_text()
    for name in STOCK_GIDS:
        assert gs.count(f"{name}:!::\n") == 1, name
    assert 'essential-hook' in (OS / "build.sh").read_text() and "reserve_gids" in (OS / "build.sh").read_text()
