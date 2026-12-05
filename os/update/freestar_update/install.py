# SPDX-License-Identifier: GPL-3.0-or-later
"""The host installer (spec §7.2 step 3) and rollback.

install() runs STEPS in order. Every step is atomic or repeatable, and the
state files switch only after the new boot image is on p3 and read back, so a
power loss anywhere leaves a scope that boots (plan, Review focus 1); the one
gap is a torn p3 write, whose floor is the Maskrom restore.

The boot image is built here, from the unit's own p3 (its DTB and resource),
with only the kernel replaced: a release carries no ZWO bytes.
"""
from __future__ import annotations

import hashlib
import os
import shutil
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from . import bootimage, state
from .gate import Verdict

STEPS = ("_stage_root", "_save_current_boot", "_make_boot", "_write_p3", "_switch", "_prune",
         "_schedule_reboot")
HEADROOM = 50 * 1024 * 1024
LOG_LINES = 200


class InstallError(Exception):
    pass


@dataclass
class Ctx:
    verdict: Verdict
    sys: Path
    p3: Path
    sysfs: Path
    reboot: Callable[[], None]
    version: str
    current: str | None
    new_image: bytes | None = None


def log(sysdir: Path, msg: str) -> None:
    p = Path(sysdir) / "log"
    old = p.read_text().splitlines() if p.exists() else []
    line = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()) + " " + msg
    state.put(p, ("\n".join((old + [line])[-LOG_LINES:]) + "\n").encode())


def free_bytes(path: Path) -> int:
    return shutil.disk_usage(path).free


def _sha(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def _file_sha(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def check_p3(p3: Path, sysfs: Path) -> None:
    u = Path(sysfs) / "class" / "block" / Path(p3).name / "uevent"
    try:
        ok = "PARTNAME=boot" in u.read_text().splitlines()
    except OSError:
        ok = False
    if not ok:
        raise InstallError(f"{p3} is not the boot partition (PARTNAME=boot); refusing to write it")


def saved_image(sysdir: Path, v: str) -> bytes | None:
    """roots/<v>.boot.img if it matches its .sha256, else None."""
    img = Path(sysdir) / "roots" / f"{v}.boot.img"
    try:
        want = (img.parent / f"{img.name}.sha256").read_text().split()[0]
        data = img.read_bytes()
    except (OSError, IndexError):
        return None
    return data if _sha(data) == want else None


def save_image(sysdir: Path, v: str, data: bytes) -> None:
    img = Path(sysdir) / "roots" / f"{v}.boot.img"
    state.put(img, data)
    state.put(img.parent / f"{img.name}.sha256", f"{_sha(data)}  {img.name}\n".encode())
    if saved_image(sysdir, v) != data:
        raise InstallError(f"saved boot image for {v} does not read back")


def write_p3(p3: Path, sysfs: Path, data: bytes) -> None:
    check_p3(p3, sysfs)
    with open(p3, "r+b") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    with open(p3, "rb") as f:
        back = f.read(len(data))
    if _sha(back) != _sha(data):
        raise InstallError("p3 did not read back as written")


def _read_p3(p3: Path) -> bytes:
    with open(p3, "rb") as f:
        return f.read()


# --- the steps, in order ----------------------------------------------------

def _stage_root(c: Ctx) -> None:
    src = c.verdict.extracted["root.sqfs"]
    roots = c.sys / "roots"
    tmp = roots / f".{c.version}.sqfs.tmp"
    os.replace(src, tmp)
    if _file_sha(tmp) != c.verdict.manifest.files["root.sqfs"]:
        tmp.unlink()
        raise InstallError("root image changed after the gate checked it")
    os.replace(tmp, roots / f"{c.version}.sqfs")
    state.fsync_dir(roots)


def _save_current_boot(c: Ctx) -> None:
    if c.current and saved_image(c.sys, c.current) is None:
        save_image(c.sys, c.current, _read_p3(c.p3))


def _make_boot(c: Ctx) -> None:
    base = (saved_image(c.sys, c.current) if c.current else None) or _read_p3(c.p3)
    zimage = c.verdict.extracted["zImage"].read_bytes()
    if _sha(zimage) != c.verdict.manifest.files["zImage"]:
        raise InstallError("kernel changed after the gate checked it")
    try:
        c.new_image = bootimage.replace_image(base, "kernel", zimage, total_size=len(base))
    except ValueError as e:
        raise InstallError(f"cannot build a boot image from this unit's p3: {e}") from None
    save_image(c.sys, c.version, c.new_image)


def _write_p3(c: Ctx) -> None:
    write_p3(c.p3, c.sysfs, c.new_image)


def _switch(c: Ctx) -> None:
    ov = c.sys / "overlays" / c.version
    old = c.sys / "overlays" / f"{c.version}.old"
    if ov.exists():
        shutil.rmtree(old, ignore_errors=True)
        os.replace(ov, old)
    (ov / "upper").mkdir(parents=True)
    (ov / "work").mkdir()
    if c.current:
        state.write_previous(c.sys, c.current)
    state.set_pending(c.sys, True)
    state.write_tries(c.sys, 0)
    state.write_current(c.sys, c.version)


def _prune(c: Ctx) -> None:
    st = state.read(c.sys)
    keep = {st.current, st.previous} - {None}
    for p in (c.sys / "roots").iterdir():
        v = p.name
        for suf in (".boot.img.sha256", ".boot.img", ".sqfs"):
            if v.endswith(suf):
                if v[: -len(suf)] not in keep:
                    p.unlink()
                break
    od = c.sys / "overlays"
    if od.is_dir():
        for p in od.iterdir():
            if p.name not in keep:
                shutil.rmtree(p, ignore_errors=True)


def _schedule_reboot(c: Ctx) -> None:
    log(c.sys, f"INSTALLED {c.version} (previous {c.current}); rebooting")
    c.reboot()


def install(verdict: Verdict, sysdir: Path, p3: Path, sysfs: Path,
            reboot: Callable[[], None]) -> str:
    if verdict.kind != "freestar" or verdict.manifest is None:
        raise InstallError(f"not a Freestar release: {verdict.reason}")
    sysdir = Path(sysdir)
    st = state.read(sysdir)
    v = verdict.manifest.version
    if v == st.current:
        raise InstallError(f"{v} is the running release; nothing to do")
    if st.pending:
        raise InstallError(f"{st.current} is not confirmed yet; installing over it would drop "
                           f"the last confirmed release ({st.previous}). Boot it until it "
                           "confirms, or roll back first")
    check_p3(p3, sysfs)
    need = 2 * os.path.getsize(p3) if Path(p3).is_file() else 2 * 64 * 1024 * 1024
    if free_bytes(sysdir) < need + HEADROOM:
        raise InstallError(f"not enough space on p6 (need {need + HEADROOM} bytes free)")
    c = Ctx(verdict, sysdir, Path(p3), Path(sysfs), reboot, v, st.current)
    log(sysdir, f"INSTALL {v} over {st.current}")
    for name in STEPS:
        globals()[name](c)
    return f"installed {v}; rebooting into it"


def rollback(sysdir: Path, p3: Path, sysfs: Path, reboot: Callable[[], None]) -> str:
    sysdir = Path(sysdir)
    st = state.read(sysdir)
    if not st.previous:
        raise InstallError("no previous release to roll back to")
    if not (sysdir / "roots" / f"{st.previous}.sqfs").exists():
        raise InstallError(f"the previous release's root (roots/{st.previous}.sqfs) is missing")
    img = saved_image(sysdir, st.previous)
    if img is None:
        raise InstallError(f"no good saved boot image for {st.previous}")
    check_p3(p3, sysfs)
    if st.current and saved_image(sysdir, st.current) is None:
        save_image(sysdir, st.current, _read_p3(p3))  # so it can be rolled forward
    write_p3(p3, sysfs, img)
    (sysdir / "overlays" / st.previous / "upper").mkdir(parents=True, exist_ok=True)
    (sysdir / "overlays" / st.previous / "work").mkdir(exist_ok=True)
    # current first: a crash between the two never names the failed release twice
    state.write_current(sysdir, st.previous)
    if st.current:
        state.write_previous(sysdir, st.current)
    state.set_pending(sysdir, False)
    (sysdir / "tries").unlink(missing_ok=True)
    log(sysdir, f"ROLLBACK {st.current} -> {st.previous}")
    reboot()
    return f"rolled back to {st.previous}; rebooting"
