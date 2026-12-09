# SPDX-License-Identifier: GPL-3.0-or-later
"""Crate-level wiring of the guider daemon (plan 2). Image and unit wiring is plan 4."""
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "guider"


def code(path):
    text = path.read_text().split("#[cfg(test)]")[0]
    return "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))


def test_the_crate_builds_from_vendored_sources_only_and_is_locked():
    cfg = (CRATE / ".cargo" / "config.toml").read_text()
    assert 'replace-with = "vendored-sources"' in cfg and 'directory = "vendor"' in cfg
    assert 'linker = "arm-linux-gnueabihf-gcc"' in cfg
    assert (CRATE / "Cargo.lock").is_file()
    assert "1.94.1" in (CRATE / "rust-toolchain.toml").read_text()
    for crate in ("serde_json", "serde", "itoa", "memchr"):
        assert (CRATE / "vendor" / crate / "Cargo.toml").is_file(), crate
    for not_needed in ("jpeg-encoder", "miniz_oxide"):
        assert not (CRATE / "vendor" / not_needed).exists(), not_needed


def test_release_profile_aborts_on_panic_and_the_crate_is_gpl():
    t = (CRATE / "Cargo.toml").read_text()
    assert 'panic = "abort"' in t and 'license = "GPL-3.0-or-later"' in t
    assert 'freestar-sdnotify = { path = "../sdnotify" }' in t


def test_ready_is_sent_after_every_listener_is_bound_and_nothing_shares_a_port():
    m = (CRATE / "src" / "main.rs").read_text()
    assert "freestar_sdnotify::ready();" in m
    assert m.index("freestar_sdnotify::ready();") > m.index("bind_retry(&raw)")
    for f in ("server.rs", "bridge.rs", "main.rs"):
        c = code(CRATE / "src" / f)
        assert "SO_REUSE" not in c and "set_reuse" not in c, f


def test_the_serial_line_is_set_to_115200_raw_at_every_open_and_only_on_demand():
    """The kernel leaves /dev/ttyS3 at 9600 baud cooked, and nothing sets it when ZWO's guider is not running
    (on the unit, 2026-12-08, every mount read timed out). Only mount.rs touches termios."""
    for f in (CRATE / "src").glob("*.rs"):
        if f.name in ("mount.rs", "mount_tests.rs"):
            continue
        c = code(f)
        for forbidden in ("tcsetattr", "cfmakeraw", "cfsetispeed", "cfsetospeed"):
            assert forbidden not in c, (f.name, forbidden)
    mount = code(CRATE / "src" / "mount.rs")
    assert "B115200: u32 = 0o10002" in mount and "cfmakeraw(&mut t)" in mount and "tcsetattr(fd, TCSANOW, &t)" in mount
    m = code(CRATE / "src" / "main.rs")
    opened = m.index("OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(&device)")
    assert opened < m.index("configure_line(&f)") < m.index("DeviceSerial(f)"), "configured after the open and before use"
    assert "with_opener" in m  # opened by the first request, not at start
    # the serial device must not become the daemon's controlling terminal (a session leader would get hangups from it)
    assert "const O_NOCTTY: i32 = 0o400" in m
    # a raw 8N1 line also clears two-stop-bits and hardware flow control, which cfmakeraw leaves alone
    assert "CSTOPB | CRTSCTS" in mount
    # time_t is a C long (32 bits on the unit's armv7): reading it as i64 reads garbage in the upper half
    assert "fn time(t: *mut std::os::raw::c_long)" in m and "*mut i64" not in m


def test_nothing_in_the_daemon_polls_the_mount_at_rest_only_while_a_motion_runs():
    # the stock guider is silent at rest (docs/validation/guider-reference.md); it polls only while it is moving:
    # the goto/park watcher (:GU#), the move-by-angle worker (:GDr#, observed with strace) and the fine-move wait for stop
    server = code(CRATE / "src" / "server.rs").replace("Duration::from_millis(10)", "")
    assert "thread::sleep" not in server
    methods = code(CRATE / "src" / "methods.rs")
    assert methods.count("thread::sleep") == 3 and methods.count("std::thread::sleep(poll)") == 2
    assert "std::thread::sleep(self.poll)" in methods and "fn move_by_angle" in methods and "fn watch" in methods


def test_signed_admission_is_documented_as_fail_closed_and_open_as_unauthenticated():
    r = (CRATE / "README.md").read_text()
    assert "any client on the network can write to the mount" in r
    assert "fails closed" in r
    d = (REPO / "daemons" / "README.md").read_text()
    assert "guider" in d and "4400" in d


def test_no_zwo_file_or_capture_is_committed_in_the_crate():
    names = [p.name for p in CRATE.rglob("*") if p.is_file() and "vendor" not in p.parts and "target" not in p.parts and "spec" not in p.parts]
    for n in names:
        assert not n.endswith((".pcap", ".strace", ".sal")), n


def test_the_daemon_runs_the_stock_start_up_in_the_background_and_keeps_the_site_out_of_the_repo():
    m = code(CRATE / "src" / "main.rs")
    assert "spawn_startup(mount.clone(), guider.clone(), cfg.site)" in m
    assert "localtime_r" in m  # the zone comes from the system, as the stock guider's does
    s = code(CRATE / "src" / "startup.rs")
    for cmd in (":GV#", ":GP#", ":GVT#", ":SH0#", ":SG", ":SC", ":SL"):
        assert cmd in s, cmd
    for name in ("startup.rs", "startup_tests.rs", "main.rs", "config.rs", "config_tests.rs"):
        text = (CRATE / "src" / name).read_text()
        assert "42.5" not in text and "71.58" not in text and "42*30" not in text, name  # the owner's site is private
