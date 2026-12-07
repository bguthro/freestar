# SPDX-License-Identifier: GPL-3.0-or-later
"""The image-filer's real replies against the seestar-spec catalog (vendored, CC0, never edited).

Every example request in the cards of the nine 4801 methods is sent to the built daemon and the reply is checked
for the documented framing and for the documented or observed text; the three methods only the 4800 stream
answers must be refused here."""
import json
import shutil
import signal
import socket
import struct
import subprocess
import time
from pathlib import Path

import pytest
import yaml
from jsonschema import Draft202012Validator
from referencing import Registry, Resource
from referencing.jsonschema import DRAFT202012

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "image-filer"
SPEC = CRATE / "spec" / "catalog"
CARDS = SPEC / "files" / "methods"

def _default_sigterm():
    # An earlier test in the suite leaves SIGTERM ignored in this process, and a child inherits that.
    signal.signal(signal.SIGTERM, signal.SIG_DFL)


def _stop(p):
    p.terminate()
    try:
        p.wait(5)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait(5)


pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="needs cargo")

NINE = ["get_img_thumbnail", "get_img_file", "get_fits_file", "get_img_file_in_jpg", "get_server_log",
        "get_user_log", "get_batch_stack_thumbnail", "get_img_page_thumbnail"]
STREAM_ONLY = ["begin_streaming", "get_camera_img", "get_current_img"]
# what a text reply may say: the spec's labels and the texts the stock imager was observed to give
OBSERVED_TEXTS = {"server connected!", "file not exist", "open file failed", "invalid params", "expected string param",
                  "expected int param", "no image", "out of limit", "fail to operate", "unknown mothod",
                  "can't parse", "can't find id field", "can't find method field", "invalid id type"}


def registry():
    reg = Registry()
    for f in SPEC.rglob("*.yaml"):
        reg = reg.with_resource(f.as_uri(), Resource.from_contents(yaml.safe_load(f.read_text()),
                                                                   default_specification=DRAFT202012))
    return reg


REG = registry()


@pytest.fixture(scope="module")
def daemon(tmp_path_factory):
    r = subprocess.run(["cargo", "build", "--quiet", "--offline"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    tmp = tmp_path_factory.mktemp("conf")
    root = tmp / "Image"
    (root / "MyWorks").mkdir(parents=True)
    for rel, data in (("example.fit", b"SIMPLE  =                    T"), ("example.jpg", b"\xff\xd8x\xff\xd9"),
                      ("example_thn.jpg", b"\xff\xd8t\xff\xd9"), ("MyWorks/example.jpg", b"\xff\xd8x\xff\xd9"),
                      ("MyWorks/example_thn.jpg", b"\xff\xd8t\xff\xd9")):
        (root / rel).write_bytes(data)
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    p = subprocess.Popen([str(CRATE / "target" / "debug" / "freestar-image-filer"), "--listen", f"127.0.0.1:{port}",
                          "--image-root", str(root), "--config", str(tmp / "c.json"), "--zwo-log-dir", str(tmp / "z")],
                         stderr=subprocess.DEVNULL, preexec_fn=_default_sigterm)
    time.sleep(0.5)
    yield port
    _stop(p)


def ask(port, payload):
    c = socket.create_connection(("127.0.0.1", port), timeout=5)
    try:
        c.sendall(json.dumps(payload).encode() + b"\r\n")
        h = b""
        while len(h) < 80:
            h += c.recv(80 - len(h))
        n = struct.unpack(">I", h[6:10])[0]
        body = b""
        while len(body) < n:
            body += c.recv(n - len(body))
        return h, body
    finally:
        c.close()


def examples(method):
    card = yaml.safe_load((CARDS / f"{method}.yaml").read_text())
    return card, [e["payload"] for e in card.get("examples", []) if e.get("of") == "request"]


@pytest.mark.parametrize("method", NINE)
def test_every_documented_example_is_answered_in_the_documented_framing(daemon, method):
    card, payloads = examples(method)
    assert payloads, method
    for payload in payloads:
        Draft202012Validator({"$ref": f"{(CARDS / (method + '.yaml')).as_uri()}#/request"}, registry=REG).validate(payload)
        h, body = ask(daemon, payload)
        assert h[:6] == b"\x03\xc3\x00\x02\x00\x50", (method, h[:6])
        assert h[15] == payload["id"] & 0xFF
        img_type, data_type = h[13], h[14]
        assert img_type in (0, 4, 6) and data_type in (0, 1, 2, 3), (method, img_type, data_type)
        if img_type == 0:
            assert body.decode() in OBSERVED_TEXTS | {l["label"] for l in card.get("errors", [])}, (method, body)
            assert data_type in (0, 1)
        else:
            assert (img_type, data_type) in ((4, 2), (6, 2), (6, 3))


def test_test_connection_is_answered(daemon):
    h, body = ask(daemon, {"id": 1, "method": "test_connection"})
    assert body == b"server connected!" and (h[13], h[14]) == (0, 0)


@pytest.mark.parametrize("method", STREAM_ONLY)
def test_methods_only_the_4800_stream_answers_are_refused_here(daemon, method):
    h, body = ask(daemon, {"id": 5, "method": method})
    assert (h[13], h[14], body) == (0, 1, b"unknown mothod")
