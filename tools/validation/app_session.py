# SPDX-License-Identifier: GPL-3.0-or-later
"""A protocol client for the camera hand-over: what the Seestar app does on the front's port (the signed handshake, rpc1 encryption),
as named steps, each printing one JSON line with codes and counts only (never a request or reply body, never a site coordinate).

    app_session.py HOST --key PEM [--steps connect,status,view,stack,dark,events] [--port 4705] [--image-port 4800]
    app_session.py --selftest

It sends no slew, park, wheel move or setting write. The wheel must already be closed for `stack` and `dark` to be dark frames. The
handshake and rpc1 framing come from seestar_alp's `device/rpc_crypto.py` (set ALP_DEVICE to its directory; default ~/dev/seestar_alp/device),
the same client code the front's interop test uses. The key is the one the front trusts (its public half is in front.json).
"""
import argparse
import base64
import json
import os
import socket
import struct
import sys
import time
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

HEADER = 80
MAGIC = bytes.fromhex("03c300020050")


@dataclass
class Header:
    size: int
    kind: int
    width: int
    height: int


def parse_header(b):
    """An image-socket message header (docs/validation/image-socket-4800.md), or None if it is not one."""
    if len(b) != HEADER or b[:6] != MAGIC:
        return None
    (size,) = struct.unpack_from(">I", b, 6)
    width, height = struct.unpack_from(">HH", b, 16)
    return Header(size, b[14], width, height)


def decode_line(session, text):
    """One line from the front as a dict: sealed (`rpc1:`) lines are opened, plain ones (a few events are) parsed; None if neither."""
    text = text.strip()
    try:
        return json.loads(session.decrypt(text) if text.startswith("rpc1:") else text)
    except Exception:  # a record that will not open, or a line that is not JSON: skipped, never a crash mid-run
        return None


def read_exact(images, n):
    out = b""
    while len(out) < n:
        chunk = images.read(n - len(out))
        if not chunk:
            raise EOFError("image socket closed")
        out += chunk
    return out


def step_status(rpc):
    codes = {m: rpc.call(m)["code"] for m in ("test_connection", "get_view_state")}
    return {"step": "status", "ok": all(c == 0 for c in codes.values()), "codes": codes}


def step_view(rpc, open_images, frames=5):
    start = rpc.call("iscope_start_view", {"mode": "star"})
    if start["code"] != 0:
        return {"step": "view", "ok": False, "code": start["code"], "frames": 0}
    got, size = 0, (0, 0)
    try:
        images = open_images()
        images.send(json.dumps({"id": 1, "method": "test_connection"}) + "\r\n")
        images.send(json.dumps({"id": 2, "method": "begin_streaming"}) + "\r\n")
        while got < frames:
            h = parse_header(read_exact(images, HEADER))
            if h is None:
                raise ValueError("not a message header")
            read_exact(images, h.size)
            if h.kind == 2:
                got, size = got + 1, (h.width, h.height)
        images.send(json.dumps({"id": 3, "method": "stop_streaming"}) + "\r\n")
    except (OSError, EOFError, ValueError) as e:
        rpc.call("iscope_stop_view")
        return {"step": "view", "ok": False, "frames": got, "error": type(e).__name__}
    rpc.call("iscope_stop_view")
    return {"step": "view", "ok": got == frames, "frames": got, "width": size[0], "height": size[1]}


def wait_event(rpc, name, states, wait):
    """The first event named `name` whose state is in `states`, within `wait` seconds; else None."""
    end = time.monotonic() + wait
    while True:
        ev = rpc.next_event(max(0.0, end - time.monotonic()))
        if ev is None:
            return None
        if ev.get("Event") == name and ev.get("state") in states:
            return ev
        if time.monotonic() > end:
            return None


def step_stack(rpc, wait=20):
    start = rpc.call("iscope_start_stack", {"restart": True})
    ev = wait_event(rpc, "Stack", {"working"}, wait) if start["code"] == 0 else None
    state = rpc.call("get_stack_state") if ev else None
    rpc.call("iscope_stop_stack")
    ok = start["code"] == 0 and ev is not None and state["code"] == 0
    r = {"step": "stack", "ok": ok, "code": start["code"]}
    if state and isinstance(state.get("result"), dict):
        r["state"] = state["result"].get("state")
    return r


def step_dark(rpc, wait=60):
    start = rpc.call("start_create_dark", {"exposure_ms": 1000, "count": 1})
    ev = wait_event(rpc, "DarkLibrary", {"complete", "fail", "cancel"}, wait) if start["code"] == 0 else None
    state = ev.get("state") if ev else None
    return {"step": "dark", "ok": state == "complete", "code": start["code"], "state": state}


def step_events(rpc, seconds=10):
    counts, end = Counter(), time.monotonic() + seconds
    while True:
        ev = rpc.next_event(max(0.0, end - time.monotonic()))
        if ev is None:
            break
        if "Event" in ev:
            counts[str(ev["Event"])] += 1
    return {"step": "events", "ok": True, "counts": dict(counts)}


class Rpc:
    """The signed handshake and rpc1 session on the front's port; events (lines with no id) are queued for `next_event`."""

    def __init__(self, host, port, key_pem):
        sys.path.insert(0, os.environ.get("ALP_DEVICE", str(Path.home() / "dev" / "seestar_alp" / "device")))
        import rpc_crypto
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import padding

        self.s = socket.create_connection((host, port), timeout=10)
        self.buf = b""
        self.events, self.n = [], 100
        self.s.sendall(b'{"id":1,"method":"get_verify_str"}\r\n')
        challenge = json.loads(self._readline())["result"]["str"]
        key = serialization.load_pem_private_key(Path(key_pem).read_bytes(), password=None)
        sign = base64.b64encode(key.sign(challenge.encode(), padding.PKCS1v15(), hashes.SHA1())).decode()
        self.s.sendall((json.dumps({"id": 2, "method": "verify_client", "params": {"sign": sign, "data": challenge}}) + "\r\n").encode())
        reply = json.loads(self._readline())
        if reply.get("code") != 0:
            raise ConnectionError(f"verify_client code {reply.get('code')}")
        self.session = rpc_crypto.RpcSession.from_envelope(Path(key_pem).read_bytes(), challenge, reply["result"]["key_envelope"])

    def _readline(self):
        """One line, newline included; b"" when the peer closed. Our own buffer, because a buffered file object from `makefile` refuses every
        read after one timeout ("cannot read from timed out object"), and a timed-out call must not end the session."""
        while b"\n" not in self.buf:
            chunk = self.s.recv(65536)
            if not chunk:
                line, self.buf = self.buf, b""
                return line
            self.buf += chunk
        line, _, self.buf = self.buf.partition(b"\n")
        return line + b"\n"

    def _line(self, timeout):
        self.s.settimeout(timeout)
        try:
            line = self._readline()
        except (socket.timeout, TimeoutError):
            return None
        return decode_line(self.session, line.decode()) if line else None

    def call(self, method, params=None, timeout=30):
        self.n += 1
        req = {"id": self.n, "method": method}
        if params is not None:
            req["params"] = params
        self.s.sendall(self.session.encrypt(json.dumps(req)).encode() + b"\r\n")
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            msg = self._line(max(0.1, end - time.monotonic()))
            if msg is None:
                break
            if msg.get("id") == self.n:
                return msg
            self.events.append(msg)
        return {"method": method, "code": -1}

    def next_event(self, timeout):
        if self.events:
            return self.events.pop(0)
        while True:
            msg = self._line(max(0.05, timeout))
            if msg is None or "Event" in msg:
                return msg
            timeout = 0.05


class Images:
    def __init__(self, host, port):
        self.s = socket.create_connection((host, port), timeout=10)

    def send(self, line):
        self.s.sendall(line.encode())

    def read(self, n):
        return self.s.recv(n)


def selftest():
    """Runs the steps against in-process fakes: no network."""
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tests"))
    from test_app_session import FakeImages, FakeRpc, frame

    rpc, images = FakeRpc(), FakeImages([frame()] * 2)
    results = [step_status(rpc), step_view(rpc, lambda: images, frames=2), step_events(FakeRpc(events=[{"Event": "View"}]), seconds=1)]
    for r in results:
        print(json.dumps(r))
    return 0 if all(r["ok"] for r in results) else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("host", nargs="?")
    ap.add_argument("--key")
    ap.add_argument("--steps", default="connect,status")
    ap.add_argument("--port", type=int, default=4705)
    ap.add_argument("--image-port", type=int, default=4800)
    ap.add_argument("--selftest", action="store_true")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    if not args.host or not args.key:
        ap.error("HOST and --key are required")
    rpc, code = None, 0
    for name in args.steps.split(","):
        try:
            if name == "connect":
                rpc = Rpc(args.host, args.port, args.key)
                r = {"step": "connect", "ok": True}
            elif rpc is None:
                r = {"step": name, "ok": False, "error": "no connection: put connect first"}
            elif name == "status":
                r = step_status(rpc)
            elif name == "view":
                r = step_view(rpc, lambda: Images(args.host, args.image_port))
            elif name == "stack":
                r = step_stack(rpc)
            elif name == "dark":
                r = step_dark(rpc)
            elif name == "events":
                r = step_events(rpc)
            else:
                r = {"step": name, "ok": False, "error": "unknown step"}
        except (OSError, ConnectionError, ImportError, KeyError, ValueError) as e:
            r = {"step": name, "ok": False, "error": type(e).__name__}
        print(json.dumps(r), flush=True)
        code |= 0 if r["ok"] else 1
    return code


if __name__ == "__main__":
    sys.exit(main())
