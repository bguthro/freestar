# SPDX-License-Identifier: GPL-3.0-or-later
"""How the discovery daemon gets into the image and starts (design 8, plan Task 4)."""
import json
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
UNIT = OS / "overlay" / "etc" / "systemd" / "system" / "freestar-discovery.service"
CRATE = REPO / "daemons" / "discovery"


def active(t):
    return "\n".join(l for l in t.splitlines() if not l.lstrip().startswith("#"))


def test_unit_starts_before_the_stock_world_and_holds_the_port_first():
    t = UNIT.read_text()
    assert re.search(r"^Before=.*freestar-stock-world\.service", t, re.M)
    after = re.search(r"^After=(.*)$", t, re.M).group(1)
    assert "home-pi.mount" in after and "local-fs.target" in after
    assert "Type=notify" in t and "NotifyAccess=main" in t
    assert "Restart=always" in t and "StartLimitIntervalSec=0" in t
    exec_ = [l for l in t.splitlines() if l.startswith("ExecStart=")][0]
    assert exec_ == "ExecStart=/usr/lib/freestar/freestar-discovery"
    assert "WantedBy=multi-user.target" in t


def test_unit_runs_unprivileged_with_no_capability_and_no_root_step():
    t = active(UNIT.read_text())
    assert re.search(r"^User=pi$", t, re.M)
    assert re.search(r"^NoNewPrivileges=yes$", t, re.M)
    assert re.search(r"^ProtectSystem=full$", t, re.M)
    for forbidden in ("AmbientCapabilities", "CapabilityBoundingSet", "PrivateTmp", "ExecStartPre", "ReadWritePaths"):
        assert forbidden not in t, forbidden


def test_unit_is_enabled_in_the_image():
    b = (OS / "build.sh").read_text()
    assert "freestar-discovery.service" in b.split("systemctl enable")[1].split("'")[0]


def test_build_installs_the_binary():
    b = (OS / "build.sh").read_text()
    assert re.search(r"install -m 0755 /build/rust-discovery/armv7-unknown-linux-gnueabihf/release/freestar-discovery\s*\\?\s*\"\$1\"/usr/lib/freestar/freestar-discovery", b)


def test_binary_is_cross_built_offline_and_locked():
    b = (OS / "build.sh").read_text()
    i = b.index("cd /daemons/discovery")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--offline", "--target armv7-unknown-linux-gnueabihf"):
        assert flag in cargo, flag
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()


def test_the_crate_builds_from_vendored_sources_only():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert 'replace-with = "vendored-sources"' in cfg
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "vendor" / "serde_json").is_dir() and (CRATE / "vendor" / "md-5").is_dir()
    assert (CRATE / "Cargo.lock").is_file()


def test_models_table_has_the_agreed_rows_in_order():
    rows = json.loads((OS / "overlay" / "usr" / "lib" / "freestar" / "models.json").read_text())
    got = [(r["match"], r.get("exact", False), r["fields"]["product_model"], r["fields"]["can_star_mode_sel_cam"]) for r in rows]
    assert got == [
        ("S50P Board", False, "Seestar S50P", True),
        ("S30P Board", False, "Seestar S30P", True),
        ("S30 Board", False, "Seestar S30", False),
        ("ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)", True, "Seestar S50", False),
    ]
    assert "S50v2" not in json.dumps(rows)


def test_the_daemon_does_not_hard_code_a_model():
    # Model identity is data (models.json): no model names or board strings in the program.
    for f in (CRATE / "src").glob("*.rs"):
        code = "\n".join(l for l in f.read_text().split("#[cfg(test)]")[0].splitlines() if not l.lstrip().startswith("//"))
        for bad in ("Seestar S", "S50", "S30", "SeeStar"):
            assert bad not in code.replace("setting2", ""), (f.name, bad)


def test_the_daemon_tells_systemd_when_the_port_is_bound():
    m = (CRATE / "src" / "main.rs").read_text()
    assert "freestar_sdnotify::ready();" in m and "fn notify_ready" not in m
    assert m.index("freestar_sdnotify::ready();") > m.index("bind(listen)")


def test_the_port_is_never_shared():
    s = (CRATE / "src" / "server.rs").read_text()
    assert "reuse" not in s.lower().replace("// a plain bind: no `so_reuseaddr`", "")
    assert "SO_REUSE" not in "\n".join(l for l in s.splitlines() if not l.lstrip().startswith("//"))


def test_readmes_document_the_daemon():
    assert "freestar-discovery" in (OS / "README.md").read_text()
    assert "4720" in (OS / "README.md").read_text()
    d = (REPO / "daemons" / "README.md").read_text()
    assert "discovery" in d and "4720" in d
    r = (CRATE / "README.md").read_text()
    assert "UDP 4720" in r and "scan_iscope" in r
