# SPDX-License-Identifier: GPL-3.0-or-later
"""The built freestar-front, driven by seestar_alp's own rpc1 client code (device/rpc_crypto.py).

Skips when seestar_alp is not checked out at ~/dev/seestar_alp or `cryptography` is missing. The keys are the
throwaway test pair from seestar-crypto, not ZWO's.
"""
import base64
import json
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "front"
TESTDATA = REPO / "daemons" / "seestar-crypto" / "src" / "testdata"
PRIVATE_PEM = TESTDATA / "signed-test-key.pem"
PUBLIC_PEM = TESTDATA / "signed-test-key.pub.pem"
ALP_DEVICE = Path.home() / "dev" / "seestar_alp" / "device"
WAIT = 5

pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="needs cargo")


def _default_sigterm():
    # An earlier test in the suite leaves SIGTERM ignored in this process, and a child inherits that.
    signal.signal(signal.SIGTERM, signal.SIG_DFL)


@pytest.fixture(scope="module")
def rpc_crypto():
    pytest.importorskip("cryptography")
    if not (ALP_DEVICE / "rpc_crypto.py").is_file():
        pytest.skip(f"seestar_alp not found at {ALP_DEVICE}")
    sys.path.insert(0, str(ALP_DEVICE))
    try:
        import rpc_crypto as mod
    finally:
        sys.path.remove(str(ALP_DEVICE))
    return mod


@pytest.fixture(scope="module")
def binary():
    r = subprocess.run(["cargo", "build", "--quiet", "--offline"], cwd=CRATE, capture_output=True, text=True)
    if r.returncode != 0:
        r = subprocess.run(["cargo", "build", "--quiet"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return CRATE / "target" / "debug" / "freestar-front"


# the front always listens on 4705, the port the 4700 redirect targets (front.json cannot move it)
FRONT_PORT = 4705


def front_port_is_free():
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)  # as the front's own bind does
    try:
        s.bind(("0.0.0.0", FRONT_PORT))
        return True
    except OSError:
        return False
    finally:
        s.close()


class FakeUpstream:
    """A stand-in for the imager: echoes each request as `{"jsonrpc","method","result":"echo:<method>","code":0,"id"}`
    and remembers which connection carried each method so a test can push an event line on the right one (the
    readiness probe opens an upstream connection of its own)."""

    def __init__(self):
        self.listener = socket.socket()
        self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen()
        self.port = self.listener.getsockname()[1]
        self.conns = []
        self.by_method = {}
        self.lock = threading.Lock()
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                c, _ = self.listener.accept()
            except OSError:
                return
            with self.lock:
                self.conns.append(c)
            threading.Thread(target=self._echo, args=(c,), daemon=True).start()

    def _echo(self, c):
        try:
            for line in c.makefile("rb"):
                v = json.loads(line)
                m = v.get("method", "")
                with self.lock:
                    self.by_method[m] = c
                reply = {"jsonrpc": "2.0", "method": m, "result": f"echo:{m}", "code": 0, "id": v.get("id")}
                c.sendall(json.dumps(reply).encode() + b"\r\n")
        except (OSError, ValueError):
            pass

    def conn_for(self, method):
        with self.lock:
            return self.by_method[method]

    def close(self):
        self.listener.close()
        with self.lock:
            for c in self.conns:
                c.close()


class Client:
    def __init__(self, port):
        self.s = socket.create_connection(("127.0.0.1", port), timeout=WAIT)
        self.r = self.s.makefile("rb")

    def send(self, line):
        self.s.sendall(line.encode() + b"\r\n")

    def recv(self):
        line = self.r.readline()
        assert line, "the front closed the connection"
        return line.decode().rstrip("\r\n")

    def close(self):
        self.r.close()
        self.s.close()


def sign_sha1(challenge):
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import padding

    key = serialization.load_pem_private_key(PRIVATE_PEM.read_bytes(), password=None)
    return base64.b64encode(key.sign(challenge.encode(), padding.PKCS1v15(), hashes.SHA1())).decode()


@pytest.fixture
def front(binary, tmp_path):
    up = FakeUpstream()
    port = FRONT_PORT
    if not front_port_is_free():
        pytest.fail(f"port {FRONT_PORT} is in use on this machine; the front can only listen there")
    cfg = tmp_path / "front.json"
    cfg.write_text(json.dumps({"listen_port": port, "upstream": f"127.0.0.1:{up.port}",
                               "public_key": str(PUBLIC_PEM), "max_clients": 2}))
    p = subprocess.Popen([str(binary), "--config", str(cfg)], stderr=subprocess.DEVNULL,
                         preexec_fn=_default_sigterm)
    try:
        deadline = time.monotonic() + WAIT
        while True:
            assert p.poll() is None, f"freestar-front exited with {p.returncode}"
            try:
                socket.create_connection(("127.0.0.1", port), timeout=0.2).close()
                break
            except OSError:
                assert time.monotonic() < deadline, "freestar-front did not start"
                time.sleep(0.1)
        yield port, up
    finally:
        # by exact pid only
        p.terminate()
        try:
            p.wait(5)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait(5)
        up.close()


def test_seestar_alp_client_talks_to_the_front(front, rpc_crypto):
    port, up = front
    c = Client(port)
    try:
        c.send('{"id":1,"method":"get_verify_str"}')
        challenge = json.loads(c.recv())["result"]["str"]
        c.send(json.dumps({"id": 2, "method": "verify_client", "params": {"sign": sign_sha1(challenge), "data": challenge}}))
        reply = json.loads(c.recv())
        assert reply["code"] == 0, reply
        assert rpc_crypto.wants_message_crypto(reply["result"]), reply
        session = rpc_crypto.RpcSession.from_envelope(PRIVATE_PEM.read_bytes(), challenge, reply["result"]["key_envelope"])

        # an encrypted request and its encrypted reply
        c.send(session.encrypt('{"id":10,"method":"get_device_state"}'))
        line = c.recv()
        assert line.startswith("rpc1:"), line
        r = json.loads(session.decrypt(line))
        assert (r["id"], r["method"], r["result"]) == (10, "get_device_state", "echo:get_device_state")

        # an event pushed by the imager arrives sealed
        event = '{"Event":"PiStatus","Timestamp":"1"}'
        up.conn_for("get_device_state").sendall(event.encode() + b"\r\n")
        line = c.recv()
        assert line.startswith("rpc1:"), line
        assert json.loads(session.decrypt(line)) == json.loads(event)

        # a plaintext-allowlisted request gets a plain reply
        c.send('{"id":11,"method":"test_connection"}')
        r = json.loads(c.recv())
        assert (r["id"], r["result"]) == (11, "echo:test_connection")

        # and the session counters still line up afterwards
        c.send(session.encrypt('{"id":12,"method":"scope_get_equ_coord"}'))
        r = json.loads(session.decrypt(c.recv()))
        assert (r["id"], r["result"]) == (12, "echo:scope_get_equ_coord")
    finally:
        c.close()
