# SPDX-License-Identifier: GPL-3.0-or-later
"""The upload client against a stand-in updater (D114): a link lost once the install has begun must not read as a failed install."""
import io
import json
import socket
import sys
import threading
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "os" / "update"))
from freestar_update.upload_cli import Unreachable, upload  # noqa: E402


def updater(events):
    """Greets, answers begin_recv, takes the upload, sends `events` and closes the control connection."""
    ctl, data = (socket.create_server(("127.0.0.1", 0)) for _ in range(2))

    def run():
        c, _ = ctl.accept()
        send = lambda o: c.sendall((json.dumps(o) + "\r\n").encode())
        send({"Event": "Version", "name": "fake"})
        d, _ = data.accept()
        c.recv(4096)
        send({"id": 100, "result": 0})
        d.recv(4096)
        for e in events:
            send(e)
        c.close()

    threading.Thread(target=run, daemon=True).start()
    return ctl.getsockname()[1], data.getsockname()[1]


def lost(tmp_path, events):
    pkg = tmp_path / "pkg"
    pkg.write_bytes(b"x" * 100)
    port, upload_port = updater(events)
    with pytest.raises(Unreachable) as e:
        upload("127.0.0.1", pkg, port, upload_port, 5.0, out=io.StringIO())
    return str(e.value)


def test_a_link_lost_during_the_install_says_it_may_still_be_running(tmp_path):
    why = lost(tmp_path, [{"Event": "Update", "state": "working", "desc": "write disk"}])
    assert "closed the control connection" in why
    assert "may still be running" in why and "freestar status" in why


def test_a_link_lost_before_the_install_began_says_only_that(tmp_path):
    assert "may still be running" not in lost(tmp_path, [])
