# SPDX-License-Identifier: GPL-3.0-or-later
"""Wiring of the prebuilt-image build (docs/superpowers/specs/2026-12-24-ci-images-design.md)."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]


def script():
    return (REPO / "tools" / "ci" / "build-images.sh").read_text()


def test_build_script_runs_the_readme_steps_in_order():
    text = script()
    at = 0
    for step in ("prepare-source.sh", "/cfg/build.sh", "/cfg/build-exfat.sh", "/cfg/build-zwo-drivers.sh",
                 "fetch-bcmdhd.sh", "/cfg/build-bcmdhd.sh", "os/build.sh", "os/initramfs/build.sh", "INITRAMFS_CPIO="):
        at = text.find(step, at)
        assert at >= 0, f"{step} is missing or out of order"


def test_build_script_refuses_a_dirty_or_software_encoder_build():
    text = script()
    assert "-dirty" in text and "NOT IN THE BUILD IMAGE" in text and "SHA256SUMS" in text


def test_build_script_leaves_the_release_build_trees_alone():
    text = script()
    assert "out/p2" not in text.replace("out/ci/p2", "")
    assert "seestar-kernel-obj-gcc6" not in text


def workflow():
    return (REPO / ".github" / "workflows" / "images.yml").read_text()


def job(name):
    """The text of one job: from its two-space key to the next one."""
    body = workflow().split(f"\n  {name}:\n", 1)[1]
    return re.split(r"\n  \w[\w-]*:\n", body)[0]


def test_images_are_built_only_by_hand_or_by_the_label():
    text = workflow()
    assert "workflow_dispatch:" in text and "types: [opened, synchronize, reopened, labeled]" in text
    assert "pull_request_target" not in text and "secrets." not in text
    assert "github.event.label.name == 'build'" in job("build")
    assert "fetch-depth: 0" in job("build") and "tools/ci/build-images.sh" in job("build")


def test_only_the_publish_job_can_write_and_only_from_main_by_hand():
    assert workflow().count("contents: write") == 1
    assert "\npermissions:\n  contents: read\n" in workflow()
    publish = job("publish")
    assert "contents: write" in publish and "--prerelease" in publish
    assert "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'" in publish
    assert "actions/checkout" not in publish


def test_nothing_copied_from_the_host_keeps_its_owner():
    """A native Linux host shows the checkout as the building user; in the image sudo would reject its own files."""
    build, lib = (REPO / "os" / "build.sh").read_text(), (REPO / "os" / "lib.sh").read_text()
    copies = re.findall(r"cp -a[^\n&|;]*", build + lib)
    assert len(copies) == 2 and all("--no-preserve=ownership" in c for c in copies), copies
    assert build.index("not owned by root") < build.index("\nmksquashfs ")


def test_the_gpl_sources_are_published_beside_the_binaries():
    text = script()
    for name in ("kernel-source-", "bcmdhd-source-", "exfat-source-"):
        assert name in text
    assert "sha256sum root-*.sqfs zImage-* > SHA256SUMS" in text  # a tryer checks only what they download


def test_readme_update_goes_back_to_stock_first():
    section = (REPO / "README.md").read_text().split("### Try a prebuilt build", 1)[1].split("\n## ", 1)[0]
    assert "sudo freestar stock" in section


def test_nothing_is_published_unless_the_checks_pass():
    check = job("check")
    assert "make check" in check
    assert "libx264-dev" in check  # the camera crate links it on Linux
    make = (REPO / "Makefile").read_text()
    assert "uv run --extra dev pytest" in make  # a fresh clone has no pytest without the extra
    recipe = make.split("\ncheck:\n", 1)[1].split("\n\n", 1)[0]
    # some Python tests build a daemon offline, so cargo has to have fetched its crates first
    assert recipe.index("cargo test") < recipe.index("$(MAKE) test")
    for command in ("cargo test", "cargo clippy --locked --all-targets -- -D warnings", "daemons/*/Cargo.toml", "|| exit 1"):
        assert command in recipe, command
    assert "needs: [build, check]" in job("publish")


def test_the_check_uses_the_rust_the_image_is_built_with():
    pinned = re.search(r"--default-toolchain (\S+)", (REPO / "os" / "Dockerfile").read_text()).group(1)
    assert f"rustup toolchain install {pinned} " in job("check")


def test_every_pull_request_runs_the_checks():
    check = job("check")
    # every pull request and every push to one, not waiting for the label; adding a label does not run them again
    assert "if: github.event.action != 'labeled'\n" in check
