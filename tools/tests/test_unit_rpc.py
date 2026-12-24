# SPDX-License-Identifier: GPL-3.0-or-later
"""tools/unit/rpc.py: what it sends to the imager and what it prints."""
import json
import runpy
import socket
import sys
from pathlib import Path

import pytest

RPC = Path(__file__).resolve().parents[1] / "unit" / "rpc.py"


@pytest.mark.parametrize("args,sent", [
    (["get_wheel_position"], {"id": 1, "method": "get_wheel_position"}),
    (["set_wheel_position", "[0]"], {"id": 1, "method": "set_wheel_position", "params": [0]}),
])
def test_sends_one_request_and_prints_the_reply(monkeypatch, capsys, args, sent):
    ours, imager = socket.socketpair()
    imager.sendall(b'{"id":1,"code":0}\r\n')
    imager.shutdown(socket.SHUT_WR)
    dialed = []
    monkeypatch.setattr(socket, "create_connection", lambda addr, timeout: dialed.append(addr) or ours)
    monkeypatch.setattr(sys, "argv", ["rpc.py", *args])
    runpy.run_path(str(RPC))
    assert dialed == [("127.0.0.1", 4700)]
    line = imager.recv(4096)
    assert line.endswith(b"\r\n") and json.loads(line) == sent
    assert capsys.readouterr().out == '{"id":1,"code":0}\n'
    imager.close()
