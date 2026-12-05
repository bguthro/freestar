# SPDX-License-Identifier: GPL-3.0-or-later
"""p6:/freestar state: current, previous, pending, tries (plan, Shared names).
Every write is a temp file, fsync, rename, then a directory fsync."""
from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class State:
    current: str | None
    previous: str | None
    pending: bool
    tries: int


def _line(p: Path) -> str | None:
    try:
        v = p.read_text().strip()
    except FileNotFoundError:
        return None
    return v or None


def read(sysdir: Path) -> State:
    s = Path(sysdir)
    t = _line(s / "tries")
    return State(_line(s / "current"), _line(s / "previous"), (s / "pending").exists(),
                 int(t) if t and t.isdigit() else 0)


def fsync_dir(d: Path) -> None:
    fd = os.open(d, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def put(path: Path, data: bytes) -> None:
    """Replace path atomically and durably."""
    path = Path(path)
    tmp = path.with_name(f".{path.name}.tmp")
    with open(tmp, "wb") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)
    fsync_dir(path.parent)


def write_current(sysdir: Path, v: str) -> None:
    put(Path(sysdir) / "current", f"{v}\n".encode())


def write_previous(sysdir: Path, v: str) -> None:
    put(Path(sysdir) / "previous", f"{v}\n".encode())


def write_tries(sysdir: Path, n: int) -> None:
    put(Path(sysdir) / "tries", f"{n}\n".encode())


def set_pending(sysdir: Path, on: bool) -> None:
    p = Path(sysdir) / "pending"
    if on:
        put(p, b"")
    else:
        p.unlink(missing_ok=True)
        fsync_dir(p.parent)
