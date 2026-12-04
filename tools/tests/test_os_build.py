# SPDX-License-Identifier: GPL-2.0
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
    t = (OS / "build.sh").read_text()
    # In-tree modules that must not autoload ahead of the unit's own bcmdhd
    # or our open drivers.
    for m in ("bcmdhd.ko", "imx462.ko", "video_rkcif.ko"):
        assert m in t
    assert "/lib/modules/4.19.111/updates" in t
    assert "depmod" in t


def test_build_pins_hostname():
    # Two builds differed only in /etc/hostname (the container's name) on
    # 2026-12-04; stock-identity.sh replaces "localhost" with stock's at boot.
    assert 'echo localhost > "$1"/etc/hostname' in (OS / "build.sh").read_text()
