# SPDX-License-Identifier: GPL-3.0-or-later
"""How the updater daemon gets into the image and starts (design §5.1, §7)."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
UNIT = OS / "overlay" / "etc" / "systemd" / "system" / "freestar-updater.service"
CRATE = REPO / "daemons" / "updater"


def test_unit_starts_before_the_stock_world_and_holds_the_ports_first():
    t = UNIT.read_text()
    assert re.search(r"^Before=.*freestar-stock-world\.service", t, re.M)
    assert "After=" in t and "home-pi.mount" in t
    # Type=notify: "Before" then means the ports are bound (READY=1 after both binds), not
    # merely that the process started. It must come back whatever happens, and never give up.
    assert "Type=notify" in t and "NotifyAccess=main" in t
    assert "Restart=always" in t and "StartLimitIntervalSec=0" in t
    exec_ = [l for l in t.splitlines() if l.startswith("ExecStart=")][0]
    assert "/usr/lib/freestar/freestar-updater" in exec_
    assert "--staging /run/freestar/system/upload" in exec_
    assert "--freestar /usr/bin/freestar" in exec_
    assert "WantedBy=multi-user.target" in t


def test_unit_does_not_wait_for_the_network():
    # It binds 0.0.0.0, so it holds the ports before any interface is up.
    t = UNIT.read_text()
    assert "network-online" not in t


def test_unit_is_enabled_in_the_image():
    b = (OS / "build.sh").read_text()
    assert "freestar-updater.service" in b.split("systemctl enable")[1].split("'")[0]


def test_build_installs_the_binary():
    b = (OS / "build.sh").read_text()
    assert "/usr/lib/freestar/freestar-updater" in b
    assert "armv7-unknown-linux-gnueabihf" in b


def test_binary_is_cross_built_offline_and_locked():
    b = (OS / "build.sh").read_text()
    cargo = [l for l in b.splitlines() if "cargo build" in l][0]
    for flag in ("--release", "--locked", "--offline", "--target armv7-unknown-linux-gnueabihf"):
        assert flag in cargo, flag
    d = (OS / "Dockerfile").read_text()
    assert "gcc-arm-linux-gnueabihf" in d
    assert "1.94.1" in d and "armv7-unknown-linux-gnueabihf" in d
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()


def test_the_crate_builds_from_vendored_sources_only():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert 'replace-with = "vendored-sources"' in cfg
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "vendor").is_dir() and (CRATE / "Cargo.lock").is_file()


def test_the_build_mounts_the_crate_read_only():
    b = (OS / "build.sh").read_text()
    assert ':/daemons:ro' in b


def test_readme_documents_the_daemon():
    r = (OS / "README.md").read_text()
    assert "freestar-updater" in r and "4350" in r and "4361" in r
    assert "binds" in r.lower() or "first" in r.lower()


def test_stopping_the_unit_never_kills_an_install_in_progress():
    # `freestar install` ignores SIGTERM to protect the p3 write; a control-group kill would
    # follow it with SIGKILL. Only the daemon itself is signalled on stop or restart.
    assert "KillMode=process" in UNIT.read_text()


def test_the_daemon_tells_systemd_when_the_ports_are_bound():
    m = (CRATE / "src" / "main.rs").read_text()
    assert "freestar_sdnotify::ready();" in m and "fn notify_ready" not in m
    assert m.index("freestar_sdnotify::ready();") > m.index("serve(")


def test_the_readme_does_not_claim_a_refused_package_is_never_written():
    r = (OS / "README.md").read_text()
    assert "nothing is written" not in r
    assert "nothing is installed" in r


def test_the_package_check_gets_room_for_a_real_release_on_the_scope():
    # OBSERVED 2026-12-07: `freestar install --check` of a 117 MB release takes 62.5 s on the S50
    # (59 s of it CPU). A 60 s limit failed real uploads; the limit needs several times that.
    m = (CRATE / "src" / "main.rs").read_text()
    secs = int(re.search(r"check_timeout:\s*Duration::from_secs\((\d+)\)", m).group(1))
    assert secs >= 180
    c = (REPO / "os" / "update" / "freestar_update" / "upload_cli.py").read_text()
    assert float(re.search(r'"--timeout".*?default=([\d.]+)', c, re.S).group(1)) >= 240
