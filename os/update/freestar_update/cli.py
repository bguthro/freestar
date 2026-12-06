# SPDX-License-Identifier: GPL-3.0-or-later
"""`freestar`, on the scope (P3 Task 8).
  freestar status                 releases, the counter, the boot mode, the log
  freestar confirm                this boot is good (freestar-confirm.service)
  freestar rollback [--no-reboot] back to the previous release, kernel included
  freestar stock                  stop booting Freestar, reboot to stock
  freestar install PKG [--no-reboot]  check a release package (the gate) and install it
  freestar install PKG --check    only classify PKG: one line, "freestar|zwo|invalid <reason>"
  freestar wpa-writeback          (units) Wi-Fi saves back to p5, in stock's form
Paths can be moved for tests: FREESTAR_SYSTEM (/run/freestar/system),
FREESTAR_HOME (/home/pi), FREESTAR_SYSFS (/sys), FREESTAR_DEV (/dev)."""
from __future__ import annotations

import argparse
import contextlib
import fcntl
import os
import signal
import subprocess
import sys
from pathlib import Path
from typing import Callable, Mapping

from . import install, state


@contextlib.contextmanager
def critical(lock: Path):
    """While p3 or the state files are written: hold the update lock (the
    unconfirmed-boot timer waits for it) and ignore hangups and stops, so an
    SSH drop cannot leave p3 half written."""
    sigs = (signal.SIGHUP, signal.SIGINT, signal.SIGTERM)
    old = {s: signal.signal(s, signal.SIG_IGN) for s in sigs}
    lock.parent.mkdir(parents=True, exist_ok=True)
    with open(lock, "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        try:
            yield
        finally:
            fcntl.flock(f, fcntl.LOCK_UN)
            for s, h in old.items():
                signal.signal(s, h)


def find_partition(name: str, sysfs: Path, dev: Path) -> Path | None:
    for u in sorted((Path(sysfs) / "class" / "block").glob("*/uevent")):
        lines = u.read_text().splitlines()
        if f"PARTNAME={name}" in lines:
            d = next((x.split("=", 1)[1] for x in lines if x.startswith("DEVNAME=")), None)
            return Path(dev) / (d or u.parent.name)
    return None


def _reboot() -> None:
    """In 10 s, so the caller (often over SSH) sees the result first."""
    subprocess.run(["systemd-run", "--on-active=10", "--timer-property=AccuracySec=1s",
                    "systemctl", "reboot"], check=False)


def main(argv: list[str], environ: Mapping[str, str] = os.environ,
         reboot: Callable[[], None] = _reboot) -> int:
    ap = argparse.ArgumentParser(prog="freestar")
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("status")
    sub.add_parser("confirm")
    r = sub.add_parser("rollback")
    r.add_argument("--no-reboot", action="store_true")
    sub.add_parser("stock")
    i = sub.add_parser("install")
    i.add_argument("package")
    i.add_argument("--no-reboot", action="store_true")
    i.add_argument("--check", action="store_true")  # the updater daemon's question
    w = sub.add_parser("wpa-writeback")  # freestar-wpa-writeback.service, wpa-conf.sh
    w.add_argument("paths", nargs="*")
    a = ap.parse_args(argv)
    sysdir = Path(environ.get("FREESTAR_SYSTEM", "/run/freestar/system"))
    flags = Path(environ.get("FREESTAR_HOME", "/home/pi")) / "freestar"
    sysfs = Path(environ.get("FREESTAR_SYSFS", "/sys"))
    dev = Path(environ.get("FREESTAR_DEV", "/dev"))
    lock = Path(environ.get("FREESTAR_LOCK", "/run/freestar-update.lock"))
    try:
        if a.cmd == "status":
            return status(sysdir, flags)
        if a.cmd == "confirm":
            return confirm(sysdir)
        if a.cmd == "rollback":
            p3 = find_partition("boot", sysfs, dev)
            if p3 is None:
                raise install.InstallError("no partition named boot")
            with critical(lock):
                print(install.rollback(sysdir, p3, sysfs,
                                       (lambda: None) if a.no_reboot else reboot))
            return 0
        if a.cmd == "install" and a.check:
            return check_package(Path(a.package), sysdir,
                                 Path(environ.get("FREESTAR_PUBKEY", PUBKEY)))
        if a.cmd == "install":
            with critical(lock):
                return install_package(Path(a.package), sysdir, sysfs, dev,
                                       Path(environ.get("FREESTAR_PUBKEY", PUBKEY)),
                                       (lambda: None) if a.no_reboot else reboot)
        if a.cmd == "wpa-writeback":
            from . import wpa
            return wpa.main(a.paths)
        if a.cmd == "stock":
            for f in ("enabled", "boot-freestar"):
                (flags / f).unlink(missing_ok=True)
            os.sync()
            print("Freestar is off: the scope boots stock from now on. "
                  "To turn it back on: touch /home/pi/freestar/enabled")
            reboot()
            return 0
    except (install.InstallError, OSError) as e:
        print(f"freestar {a.cmd}: {e}", file=sys.stderr)
        return 1
    return 2


PUBKEY = "/usr/share/freestar/release-key.pub"


def install_package(pkg: Path, sysdir: Path, sysfs: Path, dev: Path, pub: Path,
                    reboot: Callable[[], None]) -> int:
    """The gate, then the installer. The work dir is on p6, never /tmp."""
    import shutil
    from . import gate
    work = Path(sysdir) / "staging"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    try:
        v = gate.check(pkg, pub.read_bytes(), work)
        if v.kind != "freestar":
            install.log(sysdir, f"REFUSED {pkg.name}: {v.reason}")
            print(f"freestar install: refused: {v.reason}", file=sys.stderr)
            return 1
        p3 = find_partition("boot", sysfs, dev)
        if p3 is None:
            raise install.InstallError("no partition named boot")
        print(install.install(v, sysdir, p3, sysfs, reboot))
        return 0
    finally:
        shutil.rmtree(work, ignore_errors=True)
        work.mkdir(exist_ok=True)


def check_package(pkg: Path, sysdir: Path, pub: Path) -> int:
    """The gate's verdict as one line; writes nothing that outlives the call and
    takes no lock (the updater daemon asks before it installs)."""
    import shutil
    import tempfile
    from . import gate
    parent = Path(sysdir)
    parent.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="check-", dir=parent))
    try:
        v = gate.check(pkg, pub.read_bytes(), work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    print(f"{v.kind} {' '.join(v.reason.split())}")
    return 0 if v.kind == "freestar" else 1


def confirm(sysdir: Path) -> int:
    st = state.read(sysdir)
    if st.pending:
        state.set_pending(sysdir, False)
        install.log(sysdir, f"CONFIRMED {st.current}")
    if st.tries != 0 or not (Path(sysdir) / "tries").exists():
        state.write_tries(sysdir, 0)
    return 0


def status(sysdir: Path, flags: Path) -> int:
    st = state.read(sysdir)
    mode = ("enabled" if (flags / "enabled").exists() else
            "one-shot (next boot only)" if (flags / "boot-freestar").exists() else
            "stock (Freestar not enabled)")
    print(f"current:  {st.current}\nprevious: {st.previous}\n"
          f"pending:  {'yes (unconfirmed)' if st.pending else 'no'}\n"
          f"tries:    {st.tries}\nmode:     {mode}")
    log = Path(sysdir) / "log"
    if log.exists():
        print("log:")
        for line in log.read_text().splitlines()[-10:]:
            print(f"  {line}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
