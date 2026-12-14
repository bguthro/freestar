# SPDX-License-Identifier: GPL-3.0-or-later
"""night_run.py: the stack loop, the header reader and park, against fakes (no unit, no sockets on the network)."""
import json
import struct

import pytest

from test_night_run_battery import load


class FakeStack:
    """Stands in for the stackd control socket: records every call, answers get_stack_state from a script."""

    def __init__(self, states):
        self.calls = []
        self.states = list(states)

    def __call__(self, method, params=None):
        self.calls.append((method, params))
        if method == "get_stack_state":
            return {"result": self.states.pop(0) if len(self.states) > 1 else self.states[0]}
        return {"code": 0}


def run_stack(monkeypatch, states, gauge, hint=None, frames=3):
    m = load()
    fake = FakeStack(states)
    monkeypatch.setattr(m, "call", fake)
    monkeypatch.setattr(m, "read_battery", lambda: gauge)
    monkeypatch.setattr(m.time, "sleep", lambda s: None)
    m.stack(1000, frames, hint)
    return fake


def names(fake):
    return [c[0] for c in fake.calls]


def test_the_stack_loop_stops_once_enough_frames_are_stacked(monkeypatch, capsys):
    ok = {"percent": 80, "millivolts": 3900, "status": "Discharging"}
    fake = run_stack(monkeypatch, [{"stacked_frame": 1}, {"stacked_frame": 3, "state": "working"}], ok)
    assert names(fake)[0] == "iscope_start_stack" and "iscope_stop_stack" in names(fake)
    out = capsys.readouterr().out
    assert "start 0" in out and "PARK NEEDED" not in out


def test_a_low_gauge_stops_the_stack_and_exits_3_with_the_park_reminder(monkeypatch, capsys):
    low = {"percent": 4, "millivolts": 3300, "status": "Discharging"}
    m = load()
    fake = FakeStack([{"stacked_frame": 0}])
    monkeypatch.setattr(m, "call", fake)
    monkeypatch.setattr(m, "read_battery", lambda: low)
    monkeypatch.setattr(m.time, "sleep", lambda s: None)
    with pytest.raises(SystemExit) as e:
        m.stack(1000, 50, None)
    assert e.value.code == 3
    assert "iscope_stop_stack" in names(fake), "the stack is stopped before the exit"
    assert "get_stack_state" not in names(fake)[: names(fake).index("iscope_stop_stack")], "no further polling once low"
    out = capsys.readouterr().out
    assert "battery low or unreadable" in out and "PARK NEEDED" in out


def test_an_unreadable_gauge_is_treated_as_low(monkeypatch, capsys):
    m = load()
    fake = FakeStack([{"stacked_frame": 0}])
    monkeypatch.setattr(m, "call", fake)
    monkeypatch.setattr(m, "read_battery", lambda: None)
    monkeypatch.setattr(m.time, "sleep", lambda s: None)
    with pytest.raises(SystemExit) as e:
        m.stack(1000, 5, None)
    assert e.value.code == 3 and "iscope_stop_stack" in names(fake)


@pytest.mark.parametrize(
    "hint, expect",
    [
        (None, {}),
        ("identity", {"register": "identity"}),
        ("10.5,-20.25", {"ra_dec": [10.5, -20.25]}),
    ],
)
def test_the_hint_becomes_the_start_parameters(monkeypatch, hint, expect):
    ok = {"percent": 90, "millivolts": 4000, "status": "Charging"}
    fake = run_stack(monkeypatch, [{"stacked_frame": 9}], ok, hint=hint, frames=1)
    method, params = fake.calls[0]
    assert method == "iscope_start_stack"
    assert params["restart"] is True and params["exposure_ms"] == 1000
    for k in ("register", "ra_dec"):
        assert params.get(k) == expect.get(k)


class FakeSock:
    def __init__(self, chunks):
        self.chunks = list(chunks)
        self.sent = []
        self.closed = False

    def sendall(self, b):
        self.sent.append(b)

    def recv(self, n):
        if not self.chunks:
            return b""
        c = self.chunks[0]
        if isinstance(c, Exception):
            self.chunks.pop(0)
            raise c
        if len(c) > n:  # a real socket never returns more than was asked for
            self.chunks[0] = c[n:]
            return c[:n]
        return self.chunks.pop(0)

    def settimeout(self, t):
        pass

    def close(self):
        self.closed = True


def sparse(first, mid, last):
    """1995 pixels; headers() samples every 997th, which here are `first`, `mid` and `last`."""
    px = [0] * 1995
    px[0], px[997], px[1994] = first, mid, last
    return px


def frame(kind, pixels):
    body = b"".join(struct.pack("<H", p) for p in pixels)
    head = bytearray(80)
    head[6:10] = struct.pack(">I", len(body))
    head[14] = kind
    head[24:30] = bytes.fromhex("0102030405ff")
    return bytes(head) + body


def test_read_exact_reads_across_chunks_and_raises_on_a_closed_socket():
    m = load()
    assert m.read_exact(FakeSock([b"ab", b"cde"]), 5) == b"abcde"
    with pytest.raises(EOFError):
        m.read_exact(FakeSock([b"ab"]), 5)


def test_headers_prints_one_line_per_image_and_skips_other_kinds(monkeypatch, capsys):
    m = load()
    sock = FakeSock([frame(7, [1, 2]), frame(2, sparse(10, 20, 30)), frame(2, sparse(5, 6, 7))])
    monkeypatch.setattr(m.socket, "create_connection", lambda addr, timeout: sock)
    m.headers("run1", 2)
    lines = [json.loads(l) for l in capsys.readouterr().out.splitlines()]
    assert len(lines) == 2
    assert lines[0] == {"label": "run1", "w24_29": "0102030405ff", "median": 20, "max": 30}
    assert lines[1]["max"] == 7
    assert b"begin_streaming" in sock.sent[0] and b"stop_streaming" in sock.sent[-1] and sock.closed


def test_park_prints_the_first_reply_line_and_survives_a_silent_mount(monkeypatch, capsys):
    m = load()
    sock = FakeSock([b'{"id":1,"result":0}\r\nmore'])
    monkeypatch.setattr(m.socket, "create_connection", lambda addr, timeout: sock)
    m.park()
    assert capsys.readouterr().out.strip() == '{"id":1,"result":0}'
    assert b"scope_park" in sock.sent[0]
    quiet = FakeSock([m.socket.timeout()])
    monkeypatch.setattr(m.socket, "create_connection", lambda addr, timeout: quiet)
    m.park()
    assert capsys.readouterr().out.strip() == ""


def test_battery_exits_3_when_low_and_prints_the_gauge(monkeypatch, capsys):
    m = load()
    monkeypatch.setattr(m, "read_battery", lambda: {"percent": 3, "millivolts": 3200, "status": "Discharging"})
    with pytest.raises(SystemExit) as e:
        m.battery()
    assert e.value.code == 3 and '"percent": 3' in capsys.readouterr().out
    monkeypatch.setattr(m, "read_battery", lambda: {"percent": 50, "millivolts": 3800, "status": "Discharging"})
    m.battery()
