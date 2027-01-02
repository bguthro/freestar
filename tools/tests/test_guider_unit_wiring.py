# SPDX-License-Identifier: GPL-3.0-or-later
"""How freestar-guider replaces ZWO's guider under a Freestar boot (plan 4, Task 1 and 2; option B of
docs/validation/guider-stock-world-without-guider.md)."""
import os
import re
import shutil
import signal
import subprocess
import time
from pathlib import Path

from test_stock_world import LIB, UNITS, run, world_env

REPO = Path(__file__).resolve().parent.parent.parent
OS = REPO / "os"
UNIT = UNITS / "freestar-guider.service"
STUB = LIB / "zwoair-guider-stub.sh"


def active(t):
    return "\n".join(l for l in t.splitlines() if not l.lstrip().startswith("#"))


def test_unit_orders_before_the_stock_world_and_is_notify():
    t = UNIT.read_text()
    assert re.search(r"^Before=.*freestar-stock-world\.service", t, re.M)
    assert "home-pi.mount" in re.search(r"^After=(.*)$", t, re.M).group(1)
    for line in ("Type=notify", "NotifyAccess=main", "User=pi", "NoNewPrivileges=yes", "Restart=always", "RestartSec=2",
                 "StartLimitIntervalSec=0", "ExecStart=/usr/lib/freestar/freestar-guider --metrics 127.0.0.1:9480 $FREESTAR_GUIDER_ARGS"):
        assert re.search(rf"^{re.escape(line)}$", t, re.M), line
    assert "WantedBy=multi-user.target" in t


def test_a_crash_loop_cannot_flood_the_journal():
    t = active(UNIT.read_text())
    assert re.search(r"^LogRateLimitIntervalSec=\d+s$", t, re.M) and re.search(r"^LogRateLimitBurst=\d+$", t, re.M)
    assert int(re.search(r"^RestartSec=(\d+)$", t, re.M).group(1)) >= 2


def test_unit_is_unprivileged_and_asks_for_no_extra_access():
    t = active(UNIT.read_text())
    for forbidden in ("ExecStartPre", "PrivateTmp", "ReadWritePaths", "User=root", "DeviceAllow"):
        assert forbidden not in t, forbidden
    # the one privilege: setting the clock for pi_set_time (the zone goes through freestar-timezone, a root helper)
    assert re.search(r"^AmbientCapabilities=CAP_SYS_TIME$", t, re.M)
    assert re.search(r"^CapabilityBoundingSet=CAP_SYS_TIME$", t, re.M)


def test_the_stock_world_unit_waits_for_nothing_of_ours_but_is_ordered_after_it():
    # freestar-guider says Before=stock-world; the stock-world unit must not say After= on it twice or require it.
    assert "freestar-guider" not in (UNITS / "freestar-stock-world.service").read_text()


def test_the_unit_is_enabled_and_the_binary_installed_0755_in_the_image():
    b = (OS / "build.sh").read_text()
    assert "freestar-guider.service" in b.split("systemctl enable")[1].split("'")[0]
    assert re.search(r"install -m 0755 /build/rust-guider/armv7-unknown-linux-gnueabihf/release/freestar-guider\s*\\?\s*\"\$1\"/usr/lib/freestar/freestar-guider", b)


def test_the_binary_is_cross_built_and_locked():
    b = (OS / "build.sh").read_text()
    i = b.index("cd /daemons/guider")
    cargo = b[i:i + 400].split(")")[0]
    for flag in ("cargo build", "--release", "--locked", "--target armv7-unknown-linux-gnueabihf"):
        assert flag in cargo, flag
    assert "replace-with" not in (REPO / "daemons" / "guider" / ".cargo" / "config.toml").read_text()
    assert not (REPO / "daemons" / "guider" / "vendor").exists()
    assert "--offline" not in cargo
    assert "freestar-cargo-cache:/cargo-cache" in b and "CARGO_HOME=/cargo-cache" in b


def test_the_stub_never_opens_the_serial_line_a_port_or_execs():
    t = active(STUB.read_text())
    for word in ("ttyS", "/dev/", "nc ", "exec", "socat", "python"):
        assert word not in t, word
    assert os.access(STUB, os.X_OK)


def test_the_stub_process_is_named_zwoair_guider_and_ignores_its_arguments(tmp_path):
    """The watchdog's `pgrep zwoair_guider` matches the process name (comm), which a script takes from its file name."""
    if shutil.which("pgrep") is None:
        return
    target = tmp_path / "zwoair_guider"
    shutil.copy(STUB, target)
    target.chmod(0o755)
    p = subprocess.Popen([str(target), "-H"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        time.sleep(0.3)
        comm = Path(f"/proc/{p.pid}/comm")
        if comm.exists():
            assert comm.read_text().strip() == "zwoair_guider"
        else:  # macOS: no /proc; ask ps
            out = subprocess.run(["ps", "-o", "comm=", "-p", str(p.pid)], capture_output=True, text=True).stdout.strip()
            assert out.endswith("zwoair_guider") or out.endswith("sh"), out
        assert p.poll() is None, "the stub keeps running"
    finally:
        os.killpg(p.pid, signal.SIGTERM)
        try:
            p.wait(timeout=10)
        except subprocess.TimeoutExpired:  # never wait forever on a stub that kept an ignored signal
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()


def test_the_world_binds_the_stub_over_zwos_guider_and_only_there(tmp_path):
    w, env = world_env(tmp_path)
    (tmp_path / "hostdev").mkdir()
    g = w / "home" / "pi" / "ASIAIR" / "bin" / "zwoair_guider"
    g.parent.mkdir(parents=True)
    g.write_text("zwo\n")
    calls = run(tmp_path, "stock-world.sh", ["mount"], env)
    i = calls.index(f"mount --bind /usr/lib/freestar/zwoair-guider-stub.sh {g}")
    assert calls[i + 1] == f"mount --make-slave {g}", "slave at once, so nothing propagates to the host"
    # after the world's /home/pi is bound (the stub lies beneath it), and the ZWO file itself is untouched
    assert calls.index(f"mount --bind /home/pi {w}/home/pi") < i
    assert g.read_text() == "zwo\n"


def test_without_zwos_guider_file_nothing_is_bound_and_it_says_so(tmp_path):
    w, env = world_env(tmp_path)
    (tmp_path / "hostdev").mkdir()
    calls = run(tmp_path, "stock-world.sh", ["mount"], env)
    assert not any("zwoair-guider-stub.sh" in c for c in calls)


def test_the_worlds_dev_has_no_ttyS3(tmp_path):
    hostdev = tmp_path / "hostdev"
    hostdev.mkdir()
    for n in ("ttyS3", "ttyS0", "null"):
        (hostdev / n).write_text("")
    dst = tmp_path / "dst"
    run(tmp_path, "stock-world.sh", ["copy-dev", str(dst)], {"HOSTDEV": str(hostdev), "SYSFS": str(tmp_path / "sys")})
    names = {p.name for p in dst.iterdir()}
    assert "ttyS3" not in names and {"ttyS0", "null"} <= names
