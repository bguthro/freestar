# SPDX-License-Identifier: GPL-3.0-or-later
"""The built freestar-fileserver binary, driven over real HTTP with the standard library only."""
import hashlib
import http.client
import os
import shutil
import socket
import subprocess
import time
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "fileserver"

pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="needs cargo")


@pytest.fixture(scope="module")
def binary():
    r = subprocess.run(["cargo", "build", "--quiet", "--offline"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return CRATE / "target" / "debug" / "freestar-fileserver"


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


@pytest.fixture
def server(binary, tmp_path):
    image, tmp = tmp_path / "image", tmp_path / "tmp"
    (image / "MyWorks").mkdir(parents=True)
    (tmp / "zwo" / "Image").mkdir(parents=True)
    (tmp_path / "secret.txt").write_bytes(b"TOP SECRET")
    port = free_port()
    p = subprocess.Popen([str(binary), "--listen", f"127.0.0.1:{port}", "--image-root", str(image),
                          "--tmp-root", str(tmp)], stderr=subprocess.DEVNULL)
    for _ in range(100):
        try:
            socket.create_connection(("127.0.0.1", port), timeout=0.2).close()
            break
        except OSError:
            time.sleep(0.05)
    time.sleep(0.1)
    yield port, image, tmp
    p.terminate()
    try:
        p.wait(2)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait(5)


def request(port, method, path, body=None, headers=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    c.request(method, path, body=body, headers=headers or {})
    r = c.getresponse()
    data = r.read()
    out = (r.status, {k.lower(): v for k, v in r.getheaders()}, data)
    c.close()
    return out


def test_a_download_is_byte_identical_and_has_the_pinned_headers(server):
    port, image, _ = server
    data = os.urandom(300_000)
    f = image / "MyWorks" / "pic.jpg"
    f.write_bytes(data)
    status, h, body = request(port, "GET", "/MyWorks/pic.jpg")
    assert status == 200 and hashlib.sha256(body).digest() == hashlib.sha256(data).digest()
    assert h["content-type"] == "application/octet-stream"
    assert h["accept-ranges"] == "bytes" and h["content-length"] == str(len(data))
    assert h["etag"] == f"{f}{len(data)}{int(f.stat().st_mtime)}" and '"' not in h["etag"]


def test_range_and_if_range(server):
    port, image, _ = server
    data = os.urandom(5000)
    (image / "a.bin").write_bytes(data)
    status, h, body = request(port, "GET", "/a.bin", headers={"Range": "bytes=10-19"})
    assert (status, body) == (206, data[10:20]) and h["content-range"] == "bytes 10-19/5000"
    status, h, _ = request(port, "GET", "/a.bin", headers={"Range": "bytes=9999-"})
    assert status == 416 and h["content-range"] == "bytes */5000"
    etag = request(port, "GET", "/a.bin")[1]["etag"]
    assert request(port, "GET", "/a.bin", headers={"Range": "bytes=0-4", "If-Range": etag})[0] == 206
    assert request(port, "GET", "/a.bin", headers={"Range": "bytes=0-4", "If-Range": "x"})[0] == 200


def test_traversal_and_missing_files(server):
    port, _, _ = server
    for p in ("/../secret.txt", "/%2e%2e/secret.txt", "/..%2fsecret.txt"):
        status, _, body = request(port, "GET", p)
        assert status == 403 and body == b"Access forbidden", p
    status, _, body = request(port, "GET", "/nope")
    assert (status, body) == (404, b"File not found")
    assert request(port, "GET", "/")[0] == 404  # a directory


def test_an_upload_can_be_read_back_and_the_image_store_is_untouched(server):
    port, image, tmp = server
    before = sorted(p.name for p in image.rglob("*"))
    assert request(port, "PUT", "/ai_process/x.bin", body=b"hello", headers={"Content-Length": "5"})[0] == 200
    assert (tmp / "zwo" / "Image" / "x.bin").read_bytes() == b"hello"
    status, _, body = request(port, "GET", "/ai_process/x.bin")
    assert (status, body) == (200, b"hello")
    assert request(port, "PUT", "/MyWorks/evil", body=b"x", headers={"Content-Length": "1"})[0] == 404
    assert request(port, "PUT", "/ai_process/../evil", body=b"x", headers={"Content-Length": "1"})[0] == 403
    assert sorted(p.name for p in image.rglob("*")) == before
