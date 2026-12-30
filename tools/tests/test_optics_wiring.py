"""freestar-opticsd (daemons/optics) in the image: built, installed, started only by the camera hand-over."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
UNIT = REPO / "os/overlay/etc/systemd/system/freestar-opticsd.service"
BUILD = (REPO / "os/build.sh").read_text()


def test_the_build_compiles_and_installs_the_daemon():
    i = BUILD.index("cd /daemons/optics")
    for want in ("--release", "--locked", "--target armv7-unknown-linux-gnueabihf", "--target-dir /build/rust-optics"):
        assert want in BUILD[i:i + 400], want
    assert re.search(r"install -m 0755 /build/rust-optics/armv7-unknown-linux-gnueabihf/release/freestar-opticsd\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-opticsd\s", BUILD)
    assert " rust-optics" in BUILD.split("for d in rust ")[1].split("\n")[0]
    assert "freestar-focus" not in BUILD


def test_the_unit_is_the_hand_overs_and_is_ready_only_once_it_listens():
    t = UNIT.read_text()
    assert re.search(r"^ExecStart=/usr/lib/freestar/freestar-opticsd$", t, re.M)
    assert re.search(r"^Type=notify$", t, re.M)
    assert re.search(r"^Group=pi$", t, re.M), "the front, as pi, opens its socket"
    assert re.search(r"^Before=.*freestar-stackd\.service.*freestar-viewd\.service", t, re.M)
    # a move in progress finishes before the daemon goes: a motor is never left driven
    assert re.search(r"^TimeoutStopSec=30$", t, re.M)
    assert "[Install]" not in t, "only the hand-over starts it"
    assert re.search(r"^ConditionPathExists=/home/pi/freestar/camera-handover$", t, re.M), "stock has the focuser otherwise"
    assert "freestar-opticsd" not in BUILD.split("systemctl enable")[1].split("'")[0]


def test_the_crate_cross_compiles_like_the_others():
    # without the linker the armhf build fails at the link, and without the pin it builds with whatever rustc the image has
    for name in (".cargo/config.toml", "rust-toolchain.toml"):
        assert (REPO / "daemons/optics" / name).read_text() == (REPO / "daemons/camera" / name).read_text(), name
