# SPDX-License-Identifier: GPL-3.0-or-later
"""os/build.sh keeps cargo's output between builds and prints how long each stage took."""
import re
from pathlib import Path

BUILD = (Path(__file__).resolve().parent.parent.parent / "os" / "build.sh").read_text()
TARGET_DIRS = re.findall(r"--target-dir (/build/rust[a-z-]*)\)", BUILD)


def test_cargo_output_lives_in_a_persistent_volume():
    assert "-v freestar-rust-target:/rust-target" in BUILD
    assert len(TARGET_DIRS) == 10
    # /build is wiped at the start of every run, so each target dir is a link into the volume
    assert re.search(r"ln -s /rust-target/\$d /build/\$d", BUILD)
    for d in TARGET_DIRS:
        assert d.removeprefix("/build/") in re.search(r"for d in ([^;]+); do", BUILD).group(1).split(), d


def test_the_links_exist_before_the_first_cargo_build():
    assert BUILD.index("ln -s /rust-target/$d") < BUILD.index("cargo build")


def test_every_stage_prints_its_time():
    assert "mark()" in BUILD
    for stage in ("rust-updater", "rust-system", "rust-imaging", "mmdebstrap", "mksquashfs"):
        assert re.search(rf"^mark {stage}$", BUILD, re.M), stage
