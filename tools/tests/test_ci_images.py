# SPDX-License-Identifier: GPL-3.0-or-later
"""Wiring of the prebuilt-image build (docs/superpowers/specs/2026-12-24-ci-images-design.md)."""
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
