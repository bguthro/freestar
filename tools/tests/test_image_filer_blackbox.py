# SPDX-License-Identifier: GPL-3.0-or-later
"""The built freestar-image-filer binary, driven over real TCP with the standard library only."""
import json
import shutil
import signal
import socket
import struct
import subprocess
import time
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "image-filer"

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


@pytest.fixture(scope="module")
def binary():
    r = subprocess.run(["cargo", "build", "--quiet", "--offline"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return CRATE / "target" / "debug" / "freestar-image-filer"


def fits16(w, h, f):
    cards = [("SIMPLE", "T"), ("BITPIX", "16"), ("NAXIS", "2"), ("NAXIS1", str(w)), ("NAXIS2", str(h)), ("BZERO", "32768")]
    hdr = b"".join(f"{k:<8}= {v:>20}".ljust(80).encode() for k, v in cards) + b"END".ljust(80)
    hdr += b" " * (-len(hdr) % 2880)
    data = b"".join(struct.pack(">h", f(x, y)) for y in range(h) for x in range(w))
    return hdr + data + b"\0" * (-len(data) % 2880)


class Daemon:
    def __init__(self, binary, tmp):
        self.root = tmp / "Image"
        self.root.mkdir()
        self.cfg = tmp / "image-filer.json"
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        self.port = s.getsockname()[1]
        s.close()
        self.p = subprocess.Popen([str(binary), "--listen", f"127.0.0.1:{self.port}", "--image-root", str(self.root),
                                   "--config", str(self.cfg), "--zwo-log-dir", str(tmp / "zlog")],
                                  stderr=subprocess.DEVNULL, preexec_fn=_default_sigterm)
        for _ in range(50):
            try:
                socket.create_connection(("127.0.0.1", self.port), timeout=0.2).close()
                return
            except OSError:
                time.sleep(0.1)
        raise AssertionError("the daemon did not start")

    def stop(self):
        _stop(self.p)

    def ask(self, line, raw=False):
        c = socket.create_connection(("127.0.0.1", self.port), timeout=5)
        try:
            c.sendall(line if raw else line.encode() + b"\r\n")
            return read_reply(c)
        finally:
            c.close()


def read_exact(c, n):
    b = b""
    while len(b) < n:
        chunk = c.recv(n - len(b))
        assert chunk, "connection closed early"
        b += chunk
    return b


def read_reply(c):
    h = read_exact(c, 80)
    return h, read_exact(c, struct.unpack(">I", h[6:10])[0])


@pytest.fixture
def daemon(binary, tmp_path):
    d = Daemon(binary, tmp_path)
    yield d
    d.stop()


def test_test_connection(daemon):
    h, p = daemon.ask('{"id":1,"method":"test_connection"}')
    assert p == b"server connected!" and h[:2] == b"\x03\xc3" and h[13] == 0 and h[14] == 0


def test_stored_thumbnail_is_served_and_a_path_escape_is_not(daemon, tmp_path):
    (daemon.root / "MyWorks").mkdir()
    (daemon.root / "MyWorks" / "a.fit").write_bytes(b"x")
    (daemon.root / "MyWorks" / "a_thn.jpg").write_bytes(b"\xff\xd8abc\xff\xd9")
    secret = tmp_path / "secret.txt"
    secret.write_text("TOP SECRET")
    h, p = daemon.ask('{"id":2,"method":"get_img_thumbnail","params":{"name":"MyWorks/a.fit"}}')
    assert (h[13], h[14], p) == (4, 2, b"\xff\xd8abc\xff\xd9")
    for name in ("../secret.txt", str(secret), "MyWorks/../../secret.txt"):
        for m in ("get_img_thumbnail", "get_img_file", "get_img_file_in_jpg"):
            h, p = daemon.ask(json.dumps({"id": 3, "method": m, "params": {"name": name}}))
            assert (h[13], h[14], p) == (0, 1, b"file not exist"), (m, name)
    h, p = daemon.ask(json.dumps({"id": 3, "method": "get_fits_file", "params": {"name": "../secret.txt"}}))
    assert p == b"open file failed" and b"SECRET" not in p


def test_fits_to_jpeg_writes_one_thumbnail_then_obeys_the_switch(daemon):
    (daemon.root / "M31").mkdir()
    (daemon.root / "M31" / "a.fit").write_bytes(fits16(300, 200, lambda x, y: (x * y) % 3000 - 30000))
    h, p = daemon.ask('{"id":4,"method":"get_img_file_in_jpg","params":{"name":"M31/a.fit"}}')
    assert (h[13], h[14]) == (4, 2) and p[:2] == b"\xff\xd8" and p[-2:] == b"\xff\xd9"
    thn = daemon.root / "M31" / "a_thn.jpg"
    assert thn.is_file() and thn.read_bytes()[:2] == b"\xff\xd8" and len(thn.read_bytes()) < len(p)
    # the owner turns writing off: a second file converts but leaves nothing behind
    daemon.cfg.write_text('{"thumbnails":"never"}')
    (daemon.root / "M31" / "b.fit").write_bytes(fits16(64, 64, lambda x, y: x))
    h, p = daemon.ask('{"id":5,"method":"get_img_file_in_jpg","params":{"name":"M31/b.fit"}}')
    assert (h[13], h[14]) == (4, 2)
    assert not (daemon.root / "M31" / "b_thn.jpg").exists()
    assert sorted(f.name for f in (daemon.root / "M31").iterdir()) == ["a.fit", "a_thn.jpg", "b.fit"]


def test_hostile_lines_do_not_stop_the_daemon(daemon):
    for junk in (b"\x00\x01\x02\xff\xfe\n", b"[" * 100000 + b"\n", b"A" * 1_000_000 + b"\r\n",
                 b'{"id":1,"method":"get_img_file","params":{"name":"\xff\xfe"}}\n', b"{{{{{{\n"):
        c = socket.create_connection(("127.0.0.1", daemon.port), timeout=5)
        try:
            c.sendall(junk)
            c.settimeout(0.3)
            try:
                c.recv(4096)
            except OSError:
                pass
        finally:
            c.close()
    h, p = daemon.ask('{"id":9,"method":"test_connection"}')
    assert p == b"server connected!"


def test_the_port_is_not_shared(binary, tmp_path):
    d = Daemon(binary, tmp_path)
    try:
        second = subprocess.Popen([str(binary), "--listen", f"127.0.0.1:{d.port}", "--image-root", str(d.root)],
                                  stderr=subprocess.DEVNULL, preexec_fn=_default_sigterm)
        time.sleep(1.0)
        assert second.poll() is None, "it should wait and retry, not give up at once"
        _stop(second)
        assert d.ask('{"id":1,"method":"test_connection"}')[1] == b"server connected!"
    finally:
        d.stop()
