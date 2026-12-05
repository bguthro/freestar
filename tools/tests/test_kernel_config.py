# SPDX-License-Identifier: GPL-3.0-or-later
"""The S50 kernel config carries what a Freestar root needs (P2, Task 2)."""
import re
from pathlib import Path

KDIR = Path(__file__).resolve().parent.parent / "kernel"
CONFIG = KDIR / "seestar-s50.config"
BUILD = KDIR / "build.sh"

# systemd 257.13 (Debian 13's 257.13-1~deb13u1), README "REQUIREMENTS:
# Kernel Config Options". It needs kernel >= 3.15; 4.19 sets the
# 'old-kernel' taint (< 5.4) but is supported.
SYSTEMD_REQUIRED = ["DEVTMPFS", "CGROUPS", "INOTIFY_USER", "SIGNALFD", "TIMERFD",
                    "EPOLL", "UNIX", "SYSFS", "PROC_FS", "FHANDLE"]
# The Freestar root: a squashfs (zstd) file on p6, loop-mounted under an
# overlay, from an initramfs embedded in the zImage.
FREESTAR_REQUIRED = ["BLK_DEV_LOOP", "SQUASHFS", "SQUASHFS_ZSTD", "OVERLAY_FS",
                     "BLK_DEV_INITRD", "DEVTMPFS"]


def opts():
    out = {}
    for line in CONFIG.read_text().splitlines():
        if m := re.match(r"CONFIG_(\w+)=(.*)$", line):
            out[m[1]] = m[2]
        elif m := re.match(r"# CONFIG_(\w+) is not set$", line):
            out[m[1]] = "n"
    return out


def test_kernel_config_for_freestar():
    o = opts()
    for name in SYSTEMD_REQUIRED + FREESTAR_REQUIRED:
        assert o.get(name) == "y", name
    assert o.get("SYSFS_DEPRECATED", "n") == "n"
    assert o.get("UEVENT_HELPER_PATH") == '""'
    assert o.get("FW_LOADER_USER_HELPER", "n") == "n"
    # The config itself never names an initramfs: build.sh does, per build.
    assert o.get("INITRAMFS_SOURCE") == '""'


def test_build_sh_initramfs_hook():
    t = BUILD.read_text()
    # Only when INITRAMFS_CPIO is given:
    assert re.search(r'if \[ -n "\$\{INITRAMFS_CPIO:-\}" \]', t)
    assert "--set-str INITRAMFS_SOURCE" in t
    # Modules are installed for the root image.
    assert "modules_install" in t and 'INSTALL_MOD_PATH="$out/modules"' in t
