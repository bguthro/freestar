# SPDX-License-Identifier: GPL-3.0-or-later
"""How freestar-stack is built and installed in the image (docs/superpowers/plans/2026-12-11-imaging-stage4.md, Task 7).
It is a command run by hand on saved frames, not a service: nothing enables it or starts it at boot."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"


def build_sh():
    return (OS / "build.sh").read_text()


def test_the_imaging_crate_is_cross_built_locked():
    b = build_sh()
    i = b.index("cd /daemons/imaging")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--target armv7-unknown-linux-gnueabihf",
                 "--target-dir /build/rust-imaging"):
        assert flag in cargo, flag
    assert "--offline" not in cargo


def test_freestar_stack_is_installed_0755_in_usr_lib_freestar():
    assert re.search(r"install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-stack\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-stack\s", build_sh())


def test_the_stacker_is_not_a_service():
    for line in build_sh().splitlines():
        if "systemctl enable" in line or "systemctl --root" in line:
            assert "freestar-stack" not in line, line
    units = OS / "overlay" / "etc" / "systemd" / "system"
    assert not list(units.glob("freestar-stack.*"))


def test_the_crate_has_a_lockfile_and_a_target_ignore():
    crate = REPO / "daemons" / "imaging"
    assert (crate / "Cargo.lock").is_file()
    assert "target/" in (crate / ".gitignore").read_text()


def test_stackd_is_installed_and_its_unit_is_never_enabled():
    build = (OS / "build.sh").read_text()
    assert re.search(r"install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-stackd\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-stackd\s", build)
    assert "[Install]" not in (OS / "overlay" / "etc" / "systemd" / "system" / "freestar-stackd.service").read_text()


def test_freestar_focus_is_installed_as_a_command_with_no_unit():
    build = (OS / "build.sh").read_text()
    assert re.search(r"install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-focus\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-focus\s", build)
    assert not list((OS / "overlay" / "etc" / "systemd" / "system").glob("freestar-focus*"))


def test_freestar_mosaic_is_installed_as_a_command_with_no_unit():
    build = (OS / "build.sh").read_text()
    assert re.search(r"install -m 0755 /build/rust-imaging/armv7-unknown-linux-gnueabihf/release/freestar-mosaic\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-mosaic\s", build)
    assert not list((OS / "overlay" / "etc" / "systemd" / "system").glob("freestar-mosaic*"))
