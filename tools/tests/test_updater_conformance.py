# SPDX-License-Identifier: GPL-3.0-or-later
"""The updater daemon's real wire output against the seestar-spec catalog.

Runs the built daemon on loopback with a fake `freestar` and a fake
`systemctl` (it never reboots the machine it runs on), collects every line it
sends and validates each against the vendored CC0 schemas in
daemons/updater/spec/ (the copy is never edited: a mismatch is fixed in our
builders, or reported to the spec's maintainers)."""
import hashlib
import json
import os
import shutil
import socket
import subprocess
import time
from pathlib import Path

import pytest
import yaml
from jsonschema import Draft202012Validator
from referencing import Registry, Resource
from referencing.jsonschema import DRAFT202012

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "updater"
SPEC = CRATE / "spec" / "catalog"

pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="needs cargo")


@pytest.fixture(scope="module")
def binary():
    r = subprocess.run(["cargo", "build", "--quiet"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return CRATE / "target" / "debug" / "freestar-updater"


def registry():
    reg = Registry()
    for f in SPEC.rglob("*.yaml"):
        reg = reg.with_resource(f.as_uri(), Resource.from_contents(
            yaml.safe_load(f.read_text()), default_specification=DRAFT202012))
    return reg


REG = registry()


def validate(instance, file, pointer):
    schema = {"$ref": f"{(SPEC / file).as_uri()}#{pointer}"}
    Draft202012Validator(schema, registry=REG).validate(instance)


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def script(path, body):
    path.write_text(f"#!/bin/sh\n{body}\n")
    path.chmod(0o755)
    return path


class Daemon:
    def __init__(self, binary, tmp, check_line, install_rc):
        self.cp, self.up = free_port(), free_port()
        self.calls = tmp / "calls"
        fs = script(tmp / "freestar", f'''if [ "$3" = --check ]; then echo "{check_line}"; case "{check_line}" in freestar*) exit 0;; *) exit 1;; esac; fi
echo "$@" >> {self.calls}; [ {install_rc} = 0 ] || echo "install failed" >&2; exit {install_rc}''')
        sc = script(tmp / "systemctl", f'echo "$@" >> {self.calls}')
        self.p = subprocess.Popen([str(binary), "--control-port", str(self.cp), "--upload-port", str(self.up),
                                   "--staging", str(tmp / "up"), "--freestar", str(fs), "--systemctl", str(sc)],
                                  stderr=subprocess.DEVNULL)
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1", self.cp), timeout=0.2).close()
                # that probe used one of the two connection slots briefly; let it close
                time.sleep(0.1)
                break
            except OSError:
                time.sleep(0.05)

    def stop(self):
        # Other tests in the same pytest run leave SIGTERM ignored (cli.critical), and an ignored
        # disposition is inherited by a child, so terminate() may do nothing: fall back to kill().
        self.p.terminate()
        try:
            self.p.wait(2)
        except subprocess.TimeoutExpired:
            self.p.kill()
            self.p.wait(5)


class Conn:
    """A control connection that keeps what it has read but not yet returned."""

    def __init__(self, sock):
        self.sock, self.buf = sock, b""

    def line(self, timeout=5):
        self.sock.settimeout(timeout)
        while b"\r\n" not in self.buf:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise ConnectionError("closed by the daemon")
            self.buf += chunk
        l, self.buf = self.buf.split(b"\r\n", 1)
        return json.loads(l)

    def send(self, req):
        raw = req if isinstance(req, bytes) else (json.dumps(req) + "\n").encode()
        self.sock.sendall(raw)

    def close(self):
        self.sock.close()


def connect(d):
    """A control connection and its greeting. The daemon keeps 2 connections per port and
    frees a closed one a moment later, so a new connection made at once can be (rightly)
    closed as a third: try again until one is greeted."""
    for _ in range(50):
        c = Conn(socket.create_connection(("127.0.0.1", d.cp)))
        try:
            return c, c.line()
        except (ConnectionError, ValueError, OSError):
            c.close()
            time.sleep(0.1)
    raise AssertionError("no greeting from the daemon")


def upload(d, data, md5=None, name="air"):
    c, greeting = connect(d)
    u = socket.create_connection(("127.0.0.1", d.up))
    req = {"id": 100, "method": "begin_recv", "params": [{
        "file_name": name, "run_update": True, "file_len": len(data),
        "md5": md5 or hashlib.md5(data).hexdigest()}]}
    c.send(req)
    reply = c.line()
    u.sendall(data)
    return c, u, greeting, reply


def test_everything_the_daemon_sends_matches_the_catalog(binary, tmp_path):
    seen = []  # (kind, instance)
    # --- a refused (ZWO-style) package, then a bad MD5, then protocol replies
    d = Daemon(binary, tmp_path, "zwo a ZWO firmware package: not installed on a Freestar scope", 0)
    try:
        c, u, greeting, reply = upload(d, b"z" * 4000)
        seen += [("greeting", greeting), ("begin_recv", reply)]
        for _ in range(2):
            seen.append(("event", c.line()))  # Receive complete, Update fail
        c.close(); u.close()
        time.sleep(0.2)
        c, u, _, reply = upload(d, b"m" * 3000, md5="0" * 32)
        seen.append(("begin_recv", reply))
        for _ in range(2):
            seen.append(("event", c.line()))  # Receive md5 verify_fail, Update fail
        c.close(); u.close()
        time.sleep(0.2)
        c, _ = connect(d)
        for req in ({"id": 1, "method": "test_connection"}, {"id": 2, "method": "stop_recv"}):
            c.send(req)
            seen.append((req["method"], c.line()))
        for req in ({"id": 3, "method": "nope"}, {"id": 4, "method": "begin_recv"}, b"garbage\n"):
            c.send(req)
            seen.append(("error", c.line()))
    finally:
        d.stop()
    # --- a good release: Receive complete, Update working x3, with the reboot recorded
    tmp2 = tmp_path / "good"
    tmp2.mkdir()
    d = Daemon(binary, tmp2, "freestar Freestar release 0.3.1", 0)
    try:
        c, u, _, reply = upload(d, b"g" * 5000)
        seen.append(("begin_recv", reply))
        for _ in range(4):
            seen.append(("event", c.line()))
        # `systemctl reboot` runs after the last event; poll (a first exec of a new script can take
        # a few hundred ms on macOS).
        def recorded():
            return [l.split() for l in (tmp2 / "calls").read_text().splitlines()]
        deadline = time.time() + 10
        while ["reboot"] not in recorded() and time.time() < deadline:
            time.sleep(0.05)
        calls = recorded()
        assert any(c[0] == "install" and "--no-reboot" in c for c in calls), calls
        assert ["reboot"] in calls, calls  # the fake systemctl, never the real one
    finally:
        d.stop()

    kinds = {k for k, _ in seen}
    assert {"greeting", "begin_recv", "event", "test_connection", "stop_recv", "error"} <= kinds
    for kind, v in seen:
        if kind == "greeting":
            assert set(v) == {"Event", "Timestamp", "name"} and v["name"] == "ASI AIR updater"
        elif kind == "event":
            validate(v, f"updater/events/{v['Event']}.yaml", "/payload")
        elif kind == "test_connection":
            validate(v, "control/methods/test_connection.yaml", "/reply_success")
        elif kind in ("begin_recv", "stop_recv"):
            validate(v, f"updater/methods/{kind}.yaml", "/reply_success")
        else:
            validate(v, "common/schemas/ReplyError.yaml", "")


def test_the_validation_can_fail():
    """A control: the schemas reject a reply and an event that break the catalog."""
    from jsonschema import ValidationError
    with pytest.raises(ValidationError):
        validate({"Event": "Receive", "Timestamp": "1.000000000", "route": []},
                 "updater/events/Receive.yaml", "/payload")  # no state
    with pytest.raises(ValidationError):
        validate({"jsonrpc": "2.0", "method": "begin_recv", "result": 1, "code": 0, "id": 1},
                 "updater/methods/begin_recv.yaml", "/reply_success")  # result is not 0
