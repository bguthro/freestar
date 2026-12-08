# SPDX-License-Identifier: GPL-3.0-or-later
"""How the image-filer daemon gets into the image and starts (design 8, plan Task 6)."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
UNIT = OS / "overlay" / "etc" / "systemd" / "system" / "freestar-image-filer.service"
CRATE = REPO / "daemons" / "image-filer"


def active(t):
    return "\n".join(l for l in t.splitlines() if not l.lstrip().startswith("#"))


def test_unit_starts_before_the_stock_world_and_holds_the_port_first():
    t = UNIT.read_text()
    assert re.search(r"^Before=.*freestar-stock-world\.service", t, re.M)
    after = re.search(r"^After=(.*)$", t, re.M).group(1)
    for need in ("boot-Image.mount", "home-pi.mount", "local-fs.target"):
        assert need in after, need
    assert "Type=notify" in t and "NotifyAccess=main" in t
    assert "Restart=always" in t and "RestartSec=2" in t and "StartLimitIntervalSec=0" in t
    exec_ = [l for l in t.splitlines() if l.startswith("ExecStart=")][0]
    assert exec_ == "ExecStart=/usr/lib/freestar/freestar-image-filer --image-root /boot/Image"
    assert "WantedBy=multi-user.target" in t


def test_unit_is_unprivileged_with_one_writable_path_and_the_journal_group():
    t = active(UNIT.read_text())
    for line in ("User=pi", "NoNewPrivileges=yes", "ProtectSystem=full", "ReadWritePaths=/boot/Image",
                 "SupplementaryGroups=systemd-journal"):
        assert re.search(rf"^{re.escape(line)}$", t, re.M), line
    assert t.count("ReadWritePaths") == 1
    for forbidden in ("AmbientCapabilities", "CapabilityBoundingSet", "ExecStartPre", "PrivateTmp"):
        assert forbidden not in t, forbidden


def test_unit_is_enabled_in_the_image():
    b = (OS / "build.sh").read_text()
    assert "freestar-image-filer.service" in b.split("systemctl enable")[1].split("'")[0]


def test_build_installs_the_binary_0755():
    b = (OS / "build.sh").read_text()
    assert re.search(r"install -m 0755 /build/rust-image-filer/armv7-unknown-linux-gnueabihf/release/freestar-image-filer\s*\\?\s*\"\$1\"/usr/lib/freestar/freestar-image-filer", b)


def test_binary_is_cross_built_offline_and_locked():
    b = (OS / "build.sh").read_text()
    i = b.index("cd /daemons/image-filer")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--offline", "--target armv7-unknown-linux-gnueabihf"):
        assert flag in cargo, flag
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()


def test_the_crate_builds_from_vendored_sources_only():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert 'replace-with = "vendored-sources"' in cfg
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "Cargo.lock").is_file()
    for crate, files in (("jpeg-encoder", ("LICENSE-IJG", "LICENSE-MIT", "LICENSE-APACHE")),
                         ("miniz_oxide", ("LICENSE-MIT.md", "LICENSE-ZLIB.md", "LICENSE-APACHE.md"))):
        for f in files:
            assert (CRATE / "vendor" / crate / f).is_file(), (crate, f)


def test_the_daemon_tells_systemd_when_the_port_is_bound_and_never_shares_it():
    m = (CRATE / "src" / "main.rs").read_text()
    assert "freestar_sdnotify::ready();" in m and "fn notify_ready" not in m
    assert m.index("freestar_sdnotify::ready();") > m.index("bind(&listen)")
    code = "\n".join(l for l in (CRATE / "src" / "server.rs").read_text().splitlines() if not l.lstrip().startswith("//"))
    assert "SO_REUSE" not in code and "set_reuse" not in code


def test_the_server_names_nothing_outside_the_image_store():
    # the store is the only place file names are turned into paths
    for f in ("methods.rs", "server.rs"):
        code = "\n".join(l for l in (CRATE / "src" / f).read_text().split("#[cfg(test)]")[0].splitlines() if not l.lstrip().startswith("//"))
        assert "/home/pi" not in code, f
        assert "wpa_supplicant" not in code and "hostapd" not in code, f


def test_readmes_document_the_daemon():
    r = (CRATE / "README.md").read_text()
    assert "TCP 4801" in r
    assert "Independent JPEG Group" in r
    assert "not optimal" in r.lower() and "can be better" in r
    assert '"thumbnails": "never"' in r
    assert "get_batch_stack_thumbnail" in r and "get_img_page_thumbnail" in r
    o = (OS / "README.md").read_text()
    assert "freestar-image-filer" in o and "4801" in o
    d = (REPO / "daemons" / "README.md").read_text()
    assert "image-filer" in d and "4801" in d
