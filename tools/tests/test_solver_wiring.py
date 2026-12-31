# SPDX-License-Identifier: GPL-3.0-or-later
"""How freestar-solve is built and installed in the image, with its licenses
(docs/superpowers/plans/2026-12-11-solver.md, Task 7)."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "solver"
OS = REPO / "os"
UNITS = OS / "overlay" / "etc" / "systemd" / "system"
DOC = '"$1"/usr/share/doc/freestar-solver/'


def build_sh():
    return (OS / "build.sh").read_text()


def test_the_solver_is_cross_built_locked():
    b = build_sh()
    i = b.index("cd /daemons/solver")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--target armv7-unknown-linux-gnueabihf",
                 "--target-dir /build/rust-solver"):
        assert flag in cargo, flag
    assert "--offline" not in cargo


def test_the_binary_is_installed_0755_in_usr_lib_freestar():
    assert re.search(r"install -m 0755 /build/rust-solver/armv7-unknown-linux-gnueabihf/release/freestar-solve\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-solve\s", build_sh())


def test_the_license_files_are_installed_0644_from_the_repo():
    b = build_sh()
    for src, name in (("/daemons/solver/licenses/olive-solve-LICENSE.md", "LICENSE.md"),
                      ("/daemons/solver/licenses/olive-solve-NOTICE", "NOTICE"),
                      ("/daemons/solver/data/OPENNGC-LICENSE.md", "OPENNGC-LICENSE.md"),
                      ("/daemons/solver/data/HYG-LICENSE.md", "HYG-LICENSE.md")):
        assert re.search(rf"install -D -m 0644 {re.escape(src)}\s*\\?\s*{re.escape(DOC + name)}\s", b), name
    # never from the cargo cache
    assert ".cargo/git" not in b and "checkouts/olive-solve" not in b


def test_the_license_copies_are_in_the_repo():
    lic = (CRATE / "licenses" / "olive-solve-LICENSE.md").read_text()
    assert "Apache License" in lic
    assert (CRATE / "licenses" / "olive-solve-NOTICE").read_text().strip()
    assert "CC BY-SA 4.0" in (CRATE / "data" / "OPENNGC-LICENSE.md").read_text() or \
        "Attribution-ShareAlike 4.0" in (CRATE / "data" / "OPENNGC-LICENSE.md").read_text()


def test_the_solver_is_a_command_and_a_loopback_service_and_tiles_are_not_in_the_image():
    unit = (UNITS / "freestar-solved.service").read_text()
    assert "ExecStart=/usr/lib/freestar/freestar-solved" in unit
    assert "ConditionPathExists=/boot/Image/freestar/solver/tiles.json" in unit  # no tiles, no service
    assert "User=pi" in unit and "NoNewPrivileges=yes" in unit and "ProtectSystem=strict" in unit
    assert "RestartPreventExitStatus=2" in unit  # a bad config must not loop
    enabled = " ".join(part.split("'")[0] for part in build_sh().split("systemctl enable")[1:])  # every enable block
    assert "freestar-solved.service" in enabled
    assert "release/freestar-solved" in build_sh()
    assert "/boot/Image/freestar/solver" not in build_sh()
    assert not list((OS / "overlay").rglob("*.npz"))


def test_the_readmes_list_the_solver_and_its_tile_directory():
    d = (REPO / "daemons" / "README.md").read_text()
    assert "solver/README.md" in d and "freestar-solve" in d
    assert "/boot/Image/freestar/solver" in d
    r = (CRATE / "README.md").read_text()
    for needle in ("/usr/lib/freestar/freestar-solve", "/boot/Image/freestar/solver/", "tools/solver/README.md",
                   "/usr/share/doc/freestar-solver/", "SITELAT", "bad_fits", "no_tile", "Apache-2.0"):
        assert needle in r, needle


def test_the_image_carries_rsync_for_copying_frames_off_the_unit():
    pkgs = {l.split("#")[0].strip() for l in (REPO / "os" / "packages.txt").read_text().splitlines()} - {""}
    assert "rsync" in pkgs
