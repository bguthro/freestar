"""The scenery stream's encoder is libx264: in the image, and in the container that cross-builds the camera crate."""
from pathlib import Path

OS = Path(__file__).resolve().parents[2] / "os"


def test_packages_and_build_image_carry_libx264():
    assert "libx264-164" in (OS / "packages.txt").read_text().split()
    dockerfile = (OS / "Dockerfile").read_text()
    assert "dpkg --add-architecture armhf" in dockerfile and "libx264-dev:armhf" in dockerfile
