# SPDX-License-Identifier: GPL-3.0-or-later
"""How freestar-system is built, installed and started, and how the front is joined to it
(docs/superpowers/specs/2026-12-10-system-methods-design.md, stage 1, Task 7)."""
import json
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "system"
OS = REPO / "os"
UNITS = OS / "overlay" / "etc" / "systemd" / "system"
UNIT = UNITS / "freestar-system.service"
FRONT_UNIT = UNITS / "freestar-front.service"


def active(t):
    return "\n".join(l for l in t.splitlines() if not l.lstrip().startswith("#"))


def code(path):
    text = path.read_text().split("#[cfg(test)]")[0]
    return "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))


def test_the_crate_fetches_from_the_registry_and_is_locked():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert "vendored-sources" not in cfg and not (CRATE / "vendor").exists()
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "Cargo.lock").is_file()
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()


def test_release_profile_aborts_on_panic_and_the_crate_is_gpl():
    t = (CRATE / "Cargo.toml").read_text()
    assert 'panic = "abort"' in t and 'license = "GPL-3.0-or-later"' in t
    assert 'freestar-sdnotify = { path = "../sdnotify" }' in t


def test_the_daemon_defaults_match_the_unit_and_the_image():
    m = code(CRATE / "src" / "main.rs")
    assert 'PathBuf::from("/usr/share/freestar/system-classification.json")' in m
    assert 'PathBuf::from("/home/pi/freestar/system.json")' in m
    assert '"127.0.0.1:4706"' in m
    # the front reads the same installed classification
    f = (REPO / "daemons" / "front" / "src" / "config.rs").read_text()
    assert 'CLASSIFICATION: &str = "/usr/share/freestar/system-classification.json"' in f
    assert json.loads((CRATE / "classification.json").read_text())["version"] == 1


def test_unit_is_notify_unprivileged_and_restarts():
    t = active(UNIT.read_text())
    for line in ("Type=notify", "NotifyAccess=main", "User=pi", "NoNewPrivileges=yes", "ProtectSystem=full",
                 "Restart=always", "RestartSec=2", "StartLimitIntervalSec=0",
                 "ExecStart=/usr/lib/freestar/freestar-system $FREESTAR_SYSTEM_ARGS"):
        assert re.search(rf"^{re.escape(line)}$", t, re.M), line
    assert re.search(r"^After=.*freestar-stock-world\.service", t, re.M)
    assert "home-pi.mount" in re.search(r"^After=(.*)$", t, re.M).group(1)
    assert re.search(r"^WantedBy=multi-user\.target$", t, re.M)
    assert re.search(r"^LogRateLimitIntervalSec=\d+s$", t, re.M) and re.search(r"^LogRateLimitBurst=\d+$", t, re.M)
    for forbidden in ("AmbientCapabilities", "CapabilityBoundingSet", "User=root", "ExecStartPre", "Requires=",
                      "BindsTo=", "ReadWritePaths"):
        assert forbidden not in t, forbidden


def test_ready_waits_for_the_stock_imager_so_the_start_never_times_out():
    t = UNIT.read_text()
    assert re.search(r"^TimeoutStartSec=infinity$", active(t), re.M)
    # and the unit says why
    assert "READY" in t and "seed" in t


def test_the_unit_keeps_the_real_tmp_for_the_reboot_marker():
    # need_reboot reads /tmp/zwo/mini_boot_updated, which the stock imager writes in the real /tmp
    t = UNIT.read_text()
    assert "PrivateTmp" not in active(t)
    assert "/tmp/zwo/mini_boot_updated" in t


def test_the_front_wants_the_system_daemon_but_never_waits_for_or_requires_it():
    t = active(FRONT_UNIT.read_text())
    assert re.search(r"^Wants=.*freestar-system\.service", t, re.M)
    assert "After=freestar-system" not in t and not re.search(r"^After=.*freestar-system", t, re.M)
    assert "Requires=" not in t and "BindsTo=" not in t
    # its existing ordering stays
    assert re.search(r"^After=.*freestar-stock-world\.service", t, re.M)
    assert re.search(r"^ConditionPathExists=/home/pi/freestar/front\.json$", t, re.M)
    # and the unit explains why there is no ordering
    raw = FRONT_UNIT.read_text()
    assert "freestar-system" in raw and "falls back to" in raw


def test_the_binary_and_classification_are_built_locked_installed_and_the_unit_enabled():
    b = (OS / "build.sh").read_text()
    i = b.index("cd /daemons/system")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--target armv7-unknown-linux-gnueabihf",
                 "--target-dir /build/rust-system"):
        assert flag in cargo, flag
    assert "--offline" not in cargo
    assert re.search(r"install -m 0755 /build/rust-system/armv7-unknown-linux-gnueabihf/release/freestar-system\s*\\?\s*\"\$1\"/usr/lib/freestar/freestar-system", b)
    assert re.search(r"install -D -m 0644 /daemons/system/classification\.json\s*\\?\s*\"\$1\"/usr/share/freestar/system-classification\.json", b)
    enabled = b.split("systemctl enable")[1].split("'")[0]
    assert "freestar-system.service" in enabled
    # power stays with stock: there is no root helper
    assert "freestar-system-helper" not in b
    assert not list(UNITS.glob("freestar-system-helper*"))


def test_no_log_line_formats_a_request_or_reply_body():
    for f in (CRATE / "src").rglob("*.rs"):
        if f.name.endswith("_tests.rs") or f.name == "test_support.rs":
            continue
        c = code(f)
        for call in re.finditer(r"(eprintln!|warn_once)\s*\((.*?)\)\s*;", c, re.S):
            args = call.group(2)
            for var in ("line", "text", "body", "reply", "req", "request", "params", "v", "value", "event", "buf"):
                assert not re.search(rf"\{{{var}\b|[,(]\s*&?{var}\b", args), (f.name, args)


def test_the_readme_lists_the_system_daemon_and_its_rollback():
    d = (REPO / "daemons" / "README.md").read_text()
    assert "system/README.md" in d and "4706" in d
    assert "freestar-system.service" in d and "systemctl stop freestar-system" in d
    # rollback across boots is to_stock; mask cannot work (the unit file is in /etc/systemd/system, checked on the unit)
    assert '"to_stock": ["group:info", "group:time", "group:settings"]' in d
    assert "systemctl mask freestar-system" not in d


def test_the_metrics_opt_in_survives_a_release():
    """A drop-in under /etc is replaced with every release, so the flags come from an optional file under /home/pi, which updates leave alone."""
    t = active(UNIT.read_text())
    assert "EnvironmentFile=-/home/pi/freestar/system.env" in t, "the leading dash makes the file optional"
    assert re.search(r"^ExecStart=/usr/lib/freestar/freestar-system \$FREESTAR_SYSTEM_ARGS$", t, re.M)
