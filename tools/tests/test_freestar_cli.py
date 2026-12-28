# SPDX-License-Identifier: GPL-3.0-or-later
"""P3 Task 8: the on-scope `freestar` command and the confirmation units."""
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "os" / "update"))

from freestar_update import cli, state  # noqa: E402
from tests.test_install import Unit  # noqa: E402

UNITS = REPO / "os" / "overlay" / "etc" / "systemd" / "system"


def env(u, tmp_path):
    home = tmp_path / "home"
    (home / "freestar").mkdir(parents=True, exist_ok=True)
    return {"FREESTAR_SYSTEM": str(u.sys), "FREESTAR_HOME": str(home),
            "FREESTAR_SYSFS": str(u.sysfs), "FREESTAR_DEV": str(u.p3.parent),
            "FREESTAR_LOCK": str(tmp_path / "update.lock")}, home


def run(argv, e, capsys, reboots):
    rc = cli.main(argv, environ=e, reboot=lambda: reboots.append(1))
    out = capsys.readouterr()
    return rc, out.out + out.err


def test_confirm_clears_counter(tmp_path, capsys):
    u = Unit(tmp_path, current="new", previous="old")
    state.set_pending(u.sys, True)
    state.write_tries(u.sys, 1)
    e, _ = env(u, tmp_path)
    rc, _ = run(["confirm"], e, capsys, [])
    st = state.read(u.sys)
    assert rc == 0 and not st.pending and st.tries == 0
    assert "CONFIRMED new" in (u.sys / "log").read_text()


def test_confirm_every_boot_resets_tries_quietly(tmp_path, capsys):
    # A confirmed release counts tries on every boot too; confirm resets it
    # without a log line each time.
    u = Unit(tmp_path, current="new")
    state.write_tries(u.sys, 1)
    e, _ = env(u, tmp_path)
    assert run(["confirm"], e, capsys, [])[0] == 0
    assert state.read(u.sys).tries == 0
    assert not (u.sys / "log").exists()


def test_rollback_refuses_without_previous(tmp_path, capsys):
    u = Unit(tmp_path, current="new")
    e, _ = env(u, tmp_path)
    reboots = []
    rc, out = run(["rollback"], e, capsys, reboots)
    assert rc == 1 and "previous" in out and reboots == []


def test_rollback_command(tmp_path, capsys):
    u = Unit(tmp_path, current="old")
    u.install(u.verdict("new"))
    e, _ = env(u, tmp_path)
    reboots = []
    rc, out = run(["rollback"], e, capsys, reboots)
    assert rc == 0 and state.read(u.sys).current == "old" and reboots == [1]
    reboots.clear()
    rc, _ = run(["rollback", "--no-reboot"], e, capsys, reboots)
    assert rc == 0 and state.read(u.sys).current == "new" and reboots == []


def test_stock_removes_flag(tmp_path, capsys):
    u = Unit(tmp_path, current="new")
    e, home = env(u, tmp_path)
    (home / "freestar" / "enabled").write_text("")
    (home / "freestar" / "boot-freestar").write_text("")
    reboots = []
    rc, out = run(["stock"], e, capsys, reboots)
    assert rc == 0 and reboots == [1]
    assert not (home / "freestar" / "enabled").exists()
    assert not (home / "freestar" / "boot-freestar").exists()


def test_status_output(tmp_path, capsys):
    u = Unit(tmp_path, current="new", previous="old")
    state.set_pending(u.sys, True)
    state.write_tries(u.sys, 1)
    (u.sys / "log").write_text("".join(f"line {i}\n" for i in range(30)))
    e, home = env(u, tmp_path)
    (home / "freestar" / "enabled").write_text("")
    rc, out = run(["status"], e, capsys, [])
    assert rc == 0
    for s in ("current:  new", "previous: old", "pending:  yes (unconfirmed)", "tries:    1",
              "mode:     enabled"):
        assert s in out, s
    assert "line 29" in out and "line 19" not in out


def test_find_p3_by_partname(tmp_path):
    u = Unit(tmp_path)
    assert cli.find_partition("boot", u.sysfs, u.p3.parent) == u.p3
    assert cli.find_partition("nope", u.sysfs, u.p3.parent) is None


def unit(name):
    out = {}
    for line in (UNITS / name).read_text().splitlines():
        if "=" in line and not line.startswith("#"):
            k, v = line.split("=", 1)
            out.setdefault(k, []).append(v)
    return out


def test_confirm_unit_requires_world_and_network():
    u = unit("freestar-confirm.service")
    for dep in ("freestar-stock-world.service", "network-online.target"):
        assert any(dep in v for v in u["Requires"]) and any(dep in v for v in u["After"])
    assert u["ExecStartPre"] == ["/usr/lib/freestar/has-ipv4.sh", "/usr/lib/freestar/daemons-stable.sh"]
    assert u["ExecStart"] == ["/usr/bin/freestar confirm"]
    assert "ConditionPathExists" not in u  # runs every boot: tries counts every boot
    assert u["WantedBy"] == ["multi-user.target"]


def test_confirm_timeout_reboots_only_when_pending():
    t = unit("freestar-confirm-timeout.timer")
    assert t["OnBootSec"] == ["10min"] and t["WantedBy"] == ["timers.target"]
    s = unit("freestar-confirm-timeout.service")
    assert s["ConditionPathExists"] == ["/run/freestar/system/pending"]
    assert s["ExecStart"] == ["/usr/lib/freestar/confirm-timeout.sh"]
    sh = (REPO / "os" / "overlay" / "usr" / "lib" / "freestar" / "confirm-timeout.sh").read_text()
    assert "UNCONFIRMED timeout" in sh and "systemctl reboot" in sh
    assert "[ -e /run/freestar/system/pending ]" in sh


def test_has_ipv4_checks_wlan0_and_uap0():
    sh = (REPO / "os" / "overlay" / "usr" / "lib" / "freestar" / "has-ipv4.sh").read_text()
    assert "wlan0" in sh and "uap0" in sh and "inet " in sh


def test_freestar_wrapper():
    w = (REPO / "os" / "overlay" / "usr" / "bin" / "freestar").read_text()
    assert "/usr/lib/freestar/python" in w and "freestar_update.cli" in w


def test_install_command_gates_then_installs(tmp_path, capsys, monkeypatch):
    # `freestar install PKG`: the gate, then the installer, over SSH (the OTA
    # route waits on the update-path research, Task 7).
    from tests.test_gate import PRIV, PUB
    from tests.test_install import zimage
    from freestar_update import package
    u = Unit(tmp_path, current="old")
    z, r = tmp_path / "z", tmp_path / "r"
    z.write_bytes(zimage(b"N"))
    r.write_bytes(b"root new")
    pkg = package.build(tmp_path / "o", "20261205-0000001", z, r, PRIV, mtime=1)
    pub = tmp_path / "pub"
    pub.write_bytes(PUB)
    e, _ = env(u, tmp_path)
    e["FREESTAR_PUBKEY"] = str(pub)
    reboots = []
    rc, out = run(["install", str(pkg)], e, capsys, reboots)
    assert rc == 0, out
    st = state.read(u.sys)
    assert st.current == "20261205-0000001" and st.pending and reboots == [1]
    assert not any((u.sys / "staging").iterdir())


def test_install_no_reboot_switches_state_and_stays_up(tmp_path, capsys):
    # --no-reboot, like rollback's: the owner may need to act on the new
    # release's layer before its first boot (the on-unit validation writes a
    # drop-in there that withholds confirmation).
    from tests.test_gate import PRIV, PUB
    from tests.test_install import zimage
    from freestar_update import package
    u = Unit(tmp_path, current="old")
    z, r = tmp_path / "z", tmp_path / "r"
    z.write_bytes(zimage(b"N"))
    r.write_bytes(b"root new")
    pkg = package.build(tmp_path / "o", "20261205-0000002", z, r, PRIV, mtime=1)
    pub = tmp_path / "pub"
    pub.write_bytes(PUB)
    e, _ = env(u, tmp_path)
    e["FREESTAR_PUBKEY"] = str(pub)
    reboots = []
    rc, out = run(["install", str(pkg), "--no-reboot"], e, capsys, reboots)
    assert rc == 0, out
    st = state.read(u.sys)
    assert st.current == "20261205-0000002" and st.previous == "old" and st.pending
    assert reboots == []
    assert (u.sys / "overlays" / "20261205-0000002" / "upper").is_dir()


def test_install_command_refuses_a_bad_package(tmp_path, capsys):
    from tests.test_gate import PUB, release
    u = Unit(tmp_path, current="old")
    pkg = release(tmp_path / "p", model="Seestar S30")
    pub = tmp_path / "pub"
    pub.write_bytes(PUB)
    e, _ = env(u, tmp_path)
    e["FREESTAR_PUBKEY"] = str(pub)
    reboots = []
    rc, out = run(["install", str(pkg)], e, capsys, reboots)
    assert rc == 1 and "S30" in out and reboots == []
    assert state.read(u.sys).current == "old"


def test_install_and_rollback_hold_the_lock_and_ignore_hangup(tmp_path, capsys, monkeypatch):
    # Final review I2: an SSH drop or the unconfirmed-boot timer must not
    # kill a p3 write half way.
    import fcntl
    import signal
    from freestar_update import install
    u = Unit(tmp_path, current="old")
    u.install(u.verdict("new"))
    e, _ = env(u, tmp_path)
    lock = tmp_path / "update.lock"
    e["FREESTAR_LOCK"] = str(lock)
    seen = {}
    real = install.rollback

    def spy(*a, **k):
        seen["hup"] = signal.getsignal(signal.SIGHUP)
        seen["term"] = signal.getsignal(signal.SIGTERM)
        with open(lock) as f:
            try:
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                seen["locked"] = False
            except BlockingIOError:
                seen["locked"] = True
        return real(*a, **k)
    monkeypatch.setattr(install, "rollback", spy)
    before = signal.getsignal(signal.SIGHUP)
    rc, _ = run(["rollback", "--no-reboot"], e, capsys, [])
    assert rc == 0
    assert seen == {"hup": signal.SIG_IGN, "term": signal.SIG_IGN, "locked": True}
    assert signal.getsignal(signal.SIGHUP) == before  # restored


def test_confirm_timeout_waits_for_the_lock():
    sh = (REPO / "os" / "overlay" / "usr" / "lib" / "freestar" / "confirm-timeout.sh").read_text()
    assert "flock /run/freestar-update.lock" in sh


# --- install --check (updater daemon, Task 1) -----------------------------------
# The Rust updater daemon asks the gate for a verdict without installing.

def _check_env(u, tmp_path):
    from tests.test_gate import PUB
    pub = tmp_path / "pub"
    pub.write_bytes(PUB)
    e, _ = env(u, tmp_path)
    e["FREESTAR_PUBKEY"] = str(pub)
    return e


def _tree(d):
    return sorted((str(p.relative_to(d)), p.read_bytes() if p.is_file() else None)
                  for p in d.rglob("*"))


def test_install_check_accepts_a_release(tmp_path, capsys):
    from tests.test_gate import release
    u = Unit(tmp_path, current="old")
    pkg = release(tmp_path / "p")
    reboots = []
    rc, out = run(["install", str(pkg), "--check"], _check_env(u, tmp_path), capsys, reboots)
    assert rc == 0, out
    assert out.startswith("freestar ") and out.count("\n") == 1
    assert reboots == []


def test_install_check_names_a_zwo_package_and_exits_1(tmp_path, capsys):
    import os
    from tests.test_gate import craft
    u = Unit(tmp_path, current="old")
    pkg = craft(tmp_path / "zwo.sign", [("update_package.sh", b"#!/bin/sh\n"), ("asiair.deb", b"deb")],
                trailer=os.urandom(128))
    rc, out = run(["install", str(pkg), "--check"], _check_env(u, tmp_path), capsys, [])
    assert rc == 1 and out.count("\n") == 1
    assert out.startswith("zwo ")


def test_install_check_touches_no_state(tmp_path, capsys):
    from tests.test_gate import release
    u = Unit(tmp_path, current="old")
    pkg = release(tmp_path / "p")
    before = _tree(u.sys)
    run(["install", str(pkg), "--check"], _check_env(u, tmp_path), capsys, [])
    assert _tree(u.sys) == before
    assert state.read(u.sys).current == "old"


def test_install_check_invalid_package(tmp_path, capsys):
    u = Unit(tmp_path, current="old")
    junk = tmp_path / "junk"
    junk.write_bytes(b"not a package")
    rc, out = run(["install", str(junk), "--check"], _check_env(u, tmp_path), capsys, [])
    assert rc == 1 and out.startswith("invalid ") and out.count("\n") == 1
