# SPDX-License-Identifier: GPL-3.0-or-later
"""validation/app_session.py over a real local socket: the signed handshake, the sealed call loop, the image socket, and main()'s step runner.
The crypto module is a stub (seestar_alp's is not in this repo); the RSA signature is checked for real."""
import base64
import json
import socket
import sys
import threading
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation"))
import app_session as a  # noqa: E402

STUB = '''
class RpcSession:
    @classmethod
    def from_envelope(cls, pem, challenge, envelope):
        s = cls()
        s.envelope, s.challenge = envelope, challenge
        return s

    def encrypt(self, text):
        return "rpc1:" + text

    def decrypt(self, line):
        return line[len("rpc1:"):]
'''


@pytest.fixture
def rig(tmp_path, monkeypatch):
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import padding, rsa

    (tmp_path / "rpc_crypto.py").write_text(STUB)
    monkeypatch.setenv("ALP_DEVICE", str(tmp_path))
    monkeypatch.setattr(sys, "path", list(sys.path))
    saved = sys.modules.pop("rpc_crypto", None)  # the stub must not outlive this test: other tests import the real module
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    pem = tmp_path / "key.pem"
    pem.write_bytes(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))

    state = {"verified": None, "seen": [], "verify_code": 0, "answer": True}
    srv = socket.socket()
    srv.bind(("127.0.0.1", 0))
    srv.listen(1)

    def serve():
        c, _ = srv.accept()
        r = c.makefile("rb")
        r.readline()
        c.sendall(b'{"id":1,"result":{"str":"challenge-1"}}\r\n')
        req = json.loads(r.readline())
        try:
            key.public_key().verify(base64.b64decode(req["params"]["sign"]), req["params"]["data"].encode(), padding.PKCS1v15(), hashes.SHA1())
            state["verified"] = req["params"]["data"] == "challenge-1"
        except Exception:
            state["verified"] = False
        c.sendall(json.dumps({"id": 2, "code": state["verify_code"], "result": {"key_envelope": "env"}}).encode() + b"\r\n")
        try:
            for line in r:
                msg = json.loads(line.decode().strip()[len("rpc1:"):])
                state["seen"].append(msg["method"])
                if not state["answer"]:
                    continue
                c.sendall(b'{"Event":"Noise"}\r\n')  # a plain event line before the reply
                c.sendall(("rpc1:" + json.dumps({"id": msg["id"], "code": 0, "result": "done"}) + "\r\n").encode())
        except OSError:  # the test closed the socket
            pass

    t = threading.Thread(target=serve, daemon=True)
    t.start()
    yield {"port": srv.getsockname()[1], "pem": str(pem), "state": state}
    srv.close()
    sys.modules.pop("rpc_crypto", None)
    if saved is not None:
        sys.modules["rpc_crypto"] = saved


def test_the_handshake_signs_the_challenge_and_calls_return_the_matching_reply(rig):
    rpc = a.Rpc("127.0.0.1", rig["port"], rig["pem"])
    assert rig["state"]["verified"] is True
    assert (rpc.session.envelope, rpc.session.challenge) == ("env", "challenge-1")
    reply = rpc.call("get_device_state")
    assert reply["code"] == 0 and reply["result"] == "done"
    assert rig["state"]["seen"] == ["get_device_state"]
    assert rpc.events == [{"Event": "Noise"}], "the event that arrived first is kept, not lost"
    assert rpc.next_event(0.1) == {"Event": "Noise"}


def test_a_call_with_no_answer_times_out_to_code_minus_one(rig):
    rig["state"]["answer"] = False
    rpc = a.Rpc("127.0.0.1", rig["port"], rig["pem"])
    r = rpc.call("scope_get_equ_coord", params={"x": 1}, timeout=0.3)
    assert r == {"method": "scope_get_equ_coord", "code": -1}
    assert rpc.next_event(0.1) is None


def test_a_refused_verify_client_raises(rig):
    rig["state"]["verify_code"] = 207
    with pytest.raises(ConnectionError, match="207"):
        a.Rpc("127.0.0.1", rig["port"], rig["pem"])


def test_next_event_reads_an_event_off_the_wire(rig):
    rpc = a.Rpc("127.0.0.1", rig["port"], rig["pem"])
    rpc.events = []
    # the server answers a request with a plain event line and then the reply; next_event returns the event
    rpc.s.sendall(rpc.session.encrypt(json.dumps({"id": 5, "method": "ping"})).encode() + b"\r\n")
    assert rpc.next_event(2) == {"Event": "Noise"}


def test_images_sends_and_reads_on_a_plain_socket():
    srv = socket.socket()
    srv.bind(("127.0.0.1", 0))
    srv.listen(1)

    def echo():
        c, _ = srv.accept()
        c.sendall(c.recv(100).upper())

    threading.Thread(target=echo, daemon=True).start()
    im = a.Images("127.0.0.1", srv.getsockname()[1])
    im.send("begin_streaming")
    assert im.read(100) == b"BEGIN_STREAMING"
    srv.close()


class StepRpc:
    def __init__(self, *args):
        pass


def run_main(monkeypatch, capsys, argv, **patches):
    monkeypatch.setattr(sys, "argv", ["app_session.py", *argv])
    for k, v in patches.items():
        monkeypatch.setattr(a, k, v)
    code = a.main()
    lines = [json.loads(l) for l in capsys.readouterr().out.splitlines() if l.startswith("{")]
    return code, lines


def test_main_runs_connect_then_the_named_steps_and_exits_0_when_all_pass(monkeypatch, capsys):
    code, lines = run_main(monkeypatch, capsys, ["unit", "--key", "k.pem", "--steps", "connect,status"], Rpc=StepRpc, step_status=lambda rpc: {"step": "status", "ok": True})
    assert code == 0 and [l["step"] for l in lines] == ["connect", "status"]


def test_main_refuses_a_step_before_connect_and_an_unknown_step(monkeypatch, capsys):
    code, lines = run_main(monkeypatch, capsys, ["unit", "--key", "k", "--steps", "status,connect,warp"], Rpc=StepRpc)
    assert code == 1
    assert lines[0]["error"] == "no connection: put connect first"
    assert lines[1]["ok"] is True
    assert lines[2] == {"step": "warp", "ok": False, "error": "unknown step"}


def test_main_turns_a_network_error_into_a_failed_step_not_a_crash(monkeypatch, capsys):
    def boom(*args):
        raise ConnectionRefusedError()

    code, lines = run_main(monkeypatch, capsys, ["unit", "--key", "k", "--steps", "connect,status"], Rpc=boom)
    assert code == 1
    assert lines[0] == {"step": "connect", "ok": False, "error": "ConnectionRefusedError"}
    assert lines[1]["error"] == "no connection: put connect first"


def test_main_dispatches_each_step_to_its_function(monkeypatch, capsys):
    seen = []
    mk = lambda n: (lambda *args, **kw: (seen.append(n), {"step": n, "ok": True})[1])
    code, lines = run_main(
        monkeypatch, capsys, ["unit", "--key", "k", "--steps", "connect,view,stack,dark,events"], Rpc=StepRpc, step_view=mk("view"), step_stack=mk("stack"), step_dark=mk("dark"), step_events=mk("events")
    )
    assert code == 0 and seen == ["view", "stack", "dark", "events"]


def test_main_needs_a_host_and_a_key(monkeypatch, capsys):
    monkeypatch.setattr(sys, "argv", ["app_session.py", "unit"])
    with pytest.raises(SystemExit) as e:
        a.main()
    assert e.value.code == 2


def test_main_selftest_needs_no_host(monkeypatch, capsys):
    monkeypatch.setattr(sys, "argv", ["app_session.py", "--selftest"])
    assert a.main() == 0


def test_readline_joins_split_lines_keeps_the_rest_and_reports_a_close():
    left, right = socket.socketpair()
    rpc = object.__new__(a.Rpc)
    rpc.s, rpc.buf = left, b""
    right.sendall(b"one\r\ntw")
    assert rpc._readline() == b"one\r\n"
    right.sendall(b"o\r\nthree\r\n")
    assert rpc._readline() == b"two\r\n"
    assert rpc._readline() == b"three\r\n"
    right.sendall(b"partial")
    right.close()
    assert rpc._readline() == b"partial", "what was buffered is returned when the peer closes"
    assert rpc._readline() == b""
    left.close()


def test_a_timed_out_read_leaves_the_session_usable():
    left, right = socket.socketpair()
    rpc = object.__new__(a.Rpc)
    rpc.s, rpc.buf, rpc.events = left, b"", []
    rpc.session = type("S", (), {"decrypt": lambda self, t: t})()
    assert rpc._line(0.05) is None
    right.sendall(b'{"Event": "Late"}\n')
    assert rpc._line(1) == {"Event": "Late"}
    left.close()
    right.close()
