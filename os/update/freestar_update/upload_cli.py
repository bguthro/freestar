# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-upload: send a package to a scope's updater (TCP 4350 JSON + 4361 raw).

Written from the public seestar-spec updater chapter, not from any ZWO or third-party
client. Exit 0 once the updater reports `restart server`; 1 if it reports a failure
(a refused package, a bad MD5, a timeout); 2 if it cannot be reached or stops answering."""
from __future__ import annotations

import argparse
import hashlib
import json
import socket
import sys
import threading
import time
from pathlib import Path

HEARTBEAT = 3.0  # the app sends test_connection about this often; the daemon drops a silent link at 15 s
CHUNK = 64 * 1024


class Unreachable(Exception):
    pass


class Link:
    """A 4350 control connection: CRLF lines of JSON, kept across reads."""

    def __init__(self, host: str, port: int, timeout: float):
        try:
            self.sock = socket.create_connection((host, port), timeout=timeout)
        except OSError as e:
            raise Unreachable(f"cannot connect to {host}:{port}: {e}") from e
        self.buf = b""

    def line(self, wait: float):
        """The next JSON line, or None if none arrived within `wait` seconds."""
        self.sock.settimeout(wait)
        while b"\n" not in self.buf:
            try:
                chunk = self.sock.recv(65536)
            except socket.timeout:
                return None
            except OSError as e:
                raise Unreachable(f"control connection failed: {e}") from e
            if not chunk:
                raise Unreachable("the updater closed the control connection")
            self.buf += chunk
        raw, self.buf = self.buf.split(b"\n", 1)
        try:
            return json.loads(raw)
        except ValueError:
            return {"_unparsed": raw.decode("utf-8", "replace")}

    def send(self, obj) -> None:
        try:
            self.sock.sendall((json.dumps(obj) + "\r\n").encode())
        except OSError as e:
            raise Unreachable(f"control connection failed: {e}") from e


def md5_of(path: Path) -> str:
    h = hashlib.md5()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def describe(ev: dict) -> str:
    name, state = ev.get("Event"), ev.get("state")
    if name == "Update" and state == "fail":
        return f"Update fail {ev.get('error', '')} (code {ev.get('code', '?')})"
    if name == "Update":
        return f"Update {state} {ev.get('desc', '')}".rstrip()
    return f"{name} {state}"


def upload(host: str, pkg: Path, port: int, upload_port: int, timeout: float, out=sys.stdout) -> int:
    size, md5 = pkg.stat().st_size, md5_of(pkg)
    ctl = Link(host, port, timeout)
    greeting = ctl.line(timeout)
    if not greeting or greeting.get("Event") != "Version":
        raise Unreachable(f"no updater greeting from {host}:{port}")
    print(f"connected: {greeting.get('name', '?')}", file=out)
    try:
        data = socket.create_connection((host, upload_port), timeout=timeout)
    except OSError as e:
        raise Unreachable(f"cannot connect to {host}:{upload_port}: {e}") from e
    ctl.send({"id": 100, "method": "begin_recv", "params": [
        {"file_name": "air", "run_update": True, "file_len": size, "md5": md5}]})
    reply = ctl.line(timeout)
    while reply is not None and reply.get("id") != 100:
        reply = ctl.line(timeout)
    if reply is None:
        raise Unreachable("no answer to begin_recv")
    if reply.get("result") != 0:
        print(f"begin_recv refused: {reply.get('error', reply)} (code {reply.get('code')})", file=out)
        return 1
    print(f"sending {size} bytes (md5 {md5})", file=out, flush=True)

    def push() -> None:
        try:
            with pkg.open("rb") as f:
                for block in iter(lambda: f.read(CHUNK), b""):
                    data.sendall(block)
        except OSError:  # the daemon may close early (a refusal); its events say why
            pass

    threading.Thread(target=push, daemon=True).start()
    last_beat = last_heard = time.monotonic()
    hb = 1000
    installing = False
    try:
        while True:
            ev = ctl.line(1.0)
            now = time.monotonic()
            if ev is None:
                if now - last_heard > timeout:
                    raise Unreachable(f"nothing from the updater for {timeout:g} s")
            else:
                last_heard = now
                if "Event" in ev:
                    print(describe(ev), file=out, flush=True)
                    installing = installing or ev["Event"] == "Update"
                    if ev["Event"] == "Update" and ev.get("state") == "fail":
                        return 1
                    if ev["Event"] == "Update" and ev.get("desc") == "restart server":
                        return 0
            if now - last_beat >= HEARTBEAT:
                hb += 1
                ctl.send({"id": hb, "method": "test_connection"})
                last_beat = now
    except Unreachable as e:
        if not installing:
            raise
        # the install does not need the link: starting a second one over it is the harm (D114)
        raise Unreachable(f"{e}. The install may still be running on the unit: wait a few minutes, then check `freestar status` "
                          "before installing again") from e


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="freestar-upload", description=__doc__.splitlines()[0])
    ap.add_argument("host")
    ap.add_argument("package")
    ap.add_argument("--port", type=int, default=4350)
    ap.add_argument("--upload-port", type=int, default=4361)
    ap.add_argument("--timeout", type=float, default=240.0,
                    help="seconds to wait for the updater to answer (default 240)")
    a = ap.parse_args(argv)
    pkg = Path(a.package)
    if not pkg.is_file():
        print(f"error: {pkg} is not a file", file=sys.stderr)
        return 2
    try:
        return upload(a.host, pkg, a.port, a.upload_port, a.timeout)
    except Unreachable as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("interrupted", file=sys.stderr)
        return 2
