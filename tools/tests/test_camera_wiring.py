# SPDX-License-Identifier: GPL-3.0-or-later
"""How freestar-capture is built and installed in the image (docs/superpowers/plans/2026-12-11-camera.md, Task 6).
It is a command run by hand with the stock world stopped, not a service: nothing enables it or starts it at boot."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"


def build_sh():
    return (OS / "build.sh").read_text()


def test_the_camera_crate_is_cross_built_locked():
    b = build_sh()
    i = b.index("cd /daemons/camera")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--target armv7-unknown-linux-gnueabihf",
                 "--target-dir /build/rust-camera"):
        assert flag in cargo, flag
    assert "--offline" not in cargo


def test_freestar_capture_is_installed_0755_in_usr_lib_freestar():
    assert re.search(r"install -m 0755 /build/rust-camera/armv7-unknown-linux-gnueabihf/release/freestar-capture\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-capture\s", build_sh())


def test_the_camera_is_not_a_service():
    for line in build_sh().splitlines():
        if "systemctl enable" in line or "systemctl --root" in line:
            assert "capture" not in line and "camera" not in line.replace("freestar-camera.service", ""), line
    units = OS / "overlay" / "etc" / "systemd" / "system"
    assert not list(units.glob("freestar-capture*"))


def test_camerad_is_installed_and_its_unit_is_never_enabled():
    assert re.search(r"install -m 0755 /build/rust-camera/armv7-unknown-linux-gnueabihf/release/freestar-camerad\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-camerad\s", build_sh())
    # A unit ships (test_imaging_units.py) but has no install section: the stock imager holds the camera at boot.
    assert "[Install]" not in (OS / "overlay" / "etc" / "systemd" / "system" / "freestar-camerad.service").read_text()


def test_viewd_is_installed_and_its_unit_is_never_enabled():
    assert re.search(r"install -m 0755 /build/rust-camera/armv7-unknown-linux-gnueabihf/release/freestar-viewd\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-viewd\s", build_sh())
    # The unit (test_handover_wiring.py) is started only by the camera hand-over, so it has no install section.
    assert "[Install]" not in (OS / "overlay" / "etc" / "systemd" / "system" / "freestar-viewd.service").read_text()
