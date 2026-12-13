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


def test_the_debian_root_is_built_once_per_set_of_inputs():
    assert "-v freestar-base-root:/base-cache" in BUILD
    assert re.search(r"^build_base\(\) \{", BUILD, re.M)
    # the cache key covers what the base is made from: the function itself, the package list, the pins, lib.sh and the tool versions
    key = BUILD[BUILD.index("base_key=") : BUILD.index("base=/base-cache")]
    for part in ("declare -f build_base", "$pkgs", "$SNAPSHOT", "/os/lib.sh", "dpkg-query"):
        assert part in key, part
    assert 'if [ ! -f "$base" ]' in BUILD


def test_only_the_slow_stable_steps_are_in_the_base():
    base = BUILD[BUILD.index("build_base() {") : BUILD.index("base_key=")]
    for step in ('--include="$pkgs"', "reserve_gids", "useradd -u 1000", "align_gids"):
        assert step in base, step
    for step in ("/os/overlay", "install_modules", "freestar-version", "/build/rust", "systemctl enable"):
        assert step not in base, step


def test_the_release_pass_starts_from_the_base_and_installs_no_packages():
    rest = BUILD[BUILD.index("mark base") :]
    assert "--variant=custom" in rest and 'tar-in $base /' in rest
    assert "--include" not in rest
    assert "/os/overlay" in rest and "install_modules" in rest
