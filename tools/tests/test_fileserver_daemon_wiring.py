# SPDX-License-Identifier: GPL-3.0-or-later
"""How the file server daemon gets into the image and starts (design 7)."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
UNIT = OS / "overlay" / "etc" / "systemd" / "system" / "freestar-fileserver.service"
CRATE = REPO / "daemons" / "fileserver"


def test_unit_starts_before_the_stock_world_and_holds_port_80_first():
    t = UNIT.read_text()
    assert re.search(r"^Before=.*freestar-stock-world\.service", t, re.M)
    after = re.search(r"^After=(.*)$", t, re.M).group(1)
    assert "boot-Image.mount" in after and "home-pi.mount" in after
    # Type=notify: "Before" then means port 80 is bound (READY=1 after the bind), not merely started.
    assert "Type=notify" in t and "NotifyAccess=main" in t
    assert "Restart=always" in t and "StartLimitIntervalSec=0" in t
    exec_ = [l for l in t.splitlines() if l.startswith("ExecStart=")][0]
    assert "/usr/lib/freestar/freestar-fileserver" in exec_
    assert "--image-root /boot/Image" in exec_ and "--tmp-root /tmp" in exec_
    assert "WantedBy=multi-user.target" in t


def test_unit_runs_unprivileged_with_only_the_port_80_capability():
    t = UNIT.read_text()
    assert re.search(r"^User=pi$", t, re.M)
    assert re.search(r"^AmbientCapabilities=CAP_NET_BIND_SERVICE$", t, re.M)
    assert re.search(r"^CapabilityBoundingSet=CAP_NET_BIND_SERVICE$", t, re.M)
    assert re.search(r"^NoNewPrivileges=yes$", t, re.M)
    # /usr, /boot (so /boot/Image) and /etc read-only to the daemon
    assert re.search(r"^ProtectSystem=full$", t, re.M)


def test_unit_uses_the_real_tmp_and_needs_no_root_step():
    # The upload directory is /tmp/zwo/Image, which is the stock world's too (stock-world.sh
    # binds the host's /tmp into the world): no private /tmp, and nothing to prepare as root.
    t = "\n".join(l for l in UNIT.read_text().splitlines() if not l.lstrip().startswith("#"))
    assert "PrivateTmp" not in t
    assert "ExecStartPre" not in t and "ReadWritePaths" not in t
    assert "network-online" not in t


def test_unit_is_enabled_in_the_image():
    b = (OS / "build.sh").read_text()
    assert "freestar-fileserver.service" in b.split("systemctl enable")[1].split("'")[0]


def test_build_installs_the_binary():
    b = (OS / "build.sh").read_text()
    assert re.search(r"install -m 0755 /build/rust-fileserver/armv7-unknown-linux-gnueabihf/release/freestar-fileserver\s*\\?\s*\"\$1\"/usr/lib/freestar/freestar-fileserver", b)


def test_binary_is_cross_built_offline_and_locked():
    b = (OS / "build.sh").read_text()
    i = b.index("cd /daemons/fileserver")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--offline", "--target armv7-unknown-linux-gnueabihf"):
        assert flag in cargo, flag
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()


def test_the_crate_builds_from_vendored_sources_only():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert 'replace-with = "vendored-sources"' in cfg
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "vendor" / "httparse").is_dir() and (CRATE / "Cargo.lock").is_file()
    # httparse is the only outside dependency; the other package is our own sdnotify crate, by path (no source)
    lock = (CRATE / "Cargo.lock").read_text()
    assert lock.count("[[package]]") == 3, lock
    assert lock.count('source = "registry+') == 1, lock


def test_readmes_document_the_daemon():
    assert "freestar-fileserver" in (OS / "README.md").read_text()
    assert "80" in (OS / "README.md").read_text()
    d = (REPO / "daemons" / "README.md").read_text()
    assert "fileserver" in d and "zwoair_file_server" in d
    r = (CRATE / "README.md").read_text()
    assert "TCP 80" in r and "deviation" in r.lower()


def test_the_daemon_tells_systemd_when_port_80_is_bound():
    m = (CRATE / "src" / "main.rs").read_text()
    assert "freestar_sdnotify::ready();" in m and "fn notify_ready" not in m
    assert m.index("freestar_sdnotify::ready();") > m.index("serve(")
