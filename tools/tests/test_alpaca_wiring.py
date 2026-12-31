"""freestar-alpaca (daemons/alpaca) in the image: built, installed, started only by the camera hand-over, and unprivileged."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
UNIT = REPO / "os/overlay/etc/systemd/system/freestar-alpaca.service"
BUILD = (REPO / "os/build.sh").read_text()
HANDOVER = (REPO / "os/overlay/usr/lib/freestar/handover.sh").read_text()


def test_the_build_compiles_and_installs_the_daemon():
    i = BUILD.index("cd /daemons/alpaca")
    for want in ("--release", "--locked", "--target armv7-unknown-linux-gnueabihf", "--target-dir /build/rust-alpaca"):
        assert want in BUILD[i:i + 400], want
    assert re.search(r"install -m 0755 /build/rust-alpaca/armv7-unknown-linux-gnueabihf/release/freestar-alpaca\s*\\?\s*"
                     r"\"\$1\"/usr/lib/freestar/freestar-alpaca\s", BUILD)
    assert " rust-alpaca" in BUILD.split("for d in rust ")[1].split("\n")[0]


def test_the_unit_is_the_hand_overs_and_runs_as_pi():
    t = UNIT.read_text()
    assert re.search(r"^ExecStart=/usr/lib/freestar/freestar-alpaca$", t, re.M)
    assert re.search(r"^Type=notify$", t, re.M)
    # anyone on the network can reach it, so it is not root; its socket has a directory of its own
    for want in ("User=pi", "NoNewPrivileges=yes", "ProtectSystem=full", "RuntimeDirectory=freestar-alpaca"):
        assert re.search(f"^{want}$", t, re.M), want
    assert "[Install]" not in t, "only the hand-over starts it"
    assert re.search(r"^ConditionPathExists=/home/pi/freestar/camera-handover$", t, re.M), "stock serves Alpaca otherwise"
    assert "freestar-alpaca" not in BUILD.split("systemctl enable")[1].split("'")[0]


def test_the_hand_over_starts_and_stops_it():
    for name in ("OWNERS", "DAEMONS"):
        assert "freestar-alpaca.service" in re.search(f'^{name}="(.*)"$', HANDOVER, re.M).group(1), name


def test_the_front_looks_for_the_socket_where_the_daemon_makes_it():
    socket = '"/run/freestar-alpaca/alpaca.sock"'
    assert socket in (REPO / "daemons/front/src/config.rs").read_text()
    assert socket in (REPO / "daemons/alpaca/src/main.rs").read_text()


def test_the_crate_cross_compiles_like_the_others():
    for name in (".cargo/config.toml", "rust-toolchain.toml"):
        assert (REPO / "daemons/alpaca" / name).read_text() == (REPO / "daemons/camera" / name).read_text(), name
