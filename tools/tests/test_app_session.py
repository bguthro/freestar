# SPDX-License-Identifier: GPL-3.0-or-later
"""validation/app_session.py: the steps the owner-present app run and the proof on the unit use, driven here by fakes. A step prints
only codes and counts, never a request or reply body, and nothing it sends moves the scope or writes a setting."""
import json
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation"))
import app_session as a  # noqa: E402

SENDS_NOTHING_PHYSICAL = {"scope_park", "scope_move_to_horizon", "set_setting", "set_wheel_position", "iscope_start_goto"}


class FakeRpc:
    """Records each call; answers from `replies` (method -> (code, result)); events are fed from `events`, one list per call."""

    def __init__(self, replies=None, events=None):
        self.replies = replies or {}
        self.pending = list(events or [])
        self.calls = []

    def call(self, method, params=None):
        self.calls.append(method)
        code, result = self.replies.get(method, (0, "ok"))
        return {"method": method, "code": code, "result": result}

    def next_event(self, timeout):
        return self.pending.pop(0) if self.pending else None


def frame(width=1080, height=1920, size=16):
    head = bytearray(80)
    head[0:6] = bytes.fromhex("03c300020050")
    struct.pack_into(">I", head, 6, size)
    head[14] = 2
    struct.pack_into(">HH", head, 16, width, height)
    return bytes(head) + bytes(size)


class FakeImages:
    def __init__(self, frames):
        self.buf = b"".join(frames)
        self.sent = []

    def send(self, line):
        self.sent.append(json.loads(line)["method"])

    def read(self, n):
        out, self.buf = self.buf[:n], self.buf[n:]
        return out


def test_parse_header_gives_size_kind_and_dimensions():
    h = a.parse_header(frame(1080, 1920, 16)[:80])
    assert (h.size, h.kind, h.width, h.height) == (16, 2, 1080, 1920)
    assert a.parse_header(b"\0" * 80) is None, "not a message header"


def test_view_step_counts_frames_and_stops_the_view():
    rpc, images = FakeRpc(), FakeImages([a_frame for a_frame in [frame()] * 3])
    r = a.step_view(rpc, lambda: images, frames=3)
    assert r == {"step": "view", "ok": True, "frames": 3, "width": 1080, "height": 1920}
    assert rpc.calls == ["iscope_start_view", "iscope_stop_view"]
    assert images.sent[0] == "test_connection" and "begin_streaming" in images.sent and images.sent[-1] == "stop_streaming"


def test_view_step_reports_a_start_refusal_without_reading_frames():
    rpc = FakeRpc({"iscope_start_view": (207, "x")})
    r = a.step_view(rpc, lambda: FakeImages([]), frames=3)
    assert r["ok"] is False and r["code"] == 207 and r["frames"] == 0


def test_stack_step_waits_for_working_then_reads_state_and_stops():
    ev = [{"Event": "Stack", "state": "working"}]
    rpc = FakeRpc({"get_stack_state": (0, {"state": "working"})}, events=[{"Event": "Other"}] + ev)
    r = a.step_stack(rpc, wait=1)
    assert r["ok"] is True and r["state"] == "working"
    assert rpc.calls == ["iscope_start_stack", "get_stack_state", "iscope_stop_stack"]


def test_stack_step_fails_when_working_never_comes_but_still_stops():
    rpc = FakeRpc()
    r = a.step_stack(rpc, wait=0)
    assert r["ok"] is False and rpc.calls[-1] == "iscope_stop_stack"


def test_dark_step_waits_for_the_dark_library_event():
    rpc = FakeRpc(events=[{"Event": "DarkLibrary", "state": "working"}, {"Event": "DarkLibrary", "state": "complete"}])
    r = a.step_dark(rpc, wait=1)
    assert r["ok"] is True and r["state"] == "complete" and rpc.calls == ["start_create_dark"]


def test_events_step_counts_names_and_prints_no_bodies():
    rpc = FakeRpc(events=[{"Event": "Stack", "secret": "x"}, {"Event": "Stack"}, {"Event": "View"}])
    r = a.step_events(rpc, seconds=1)
    assert r == {"step": "events", "ok": True, "counts": {"Stack": 2, "View": 1}}
    assert "secret" not in json.dumps(r)


def test_status_step_reads_the_two_getters_only():
    rpc = FakeRpc()
    r = a.step_status(rpc)
    assert r["ok"] is True and rpc.calls == ["test_connection", "get_view_state"]


def test_no_step_sends_anything_physical():
    src = (Path(a.__file__)).read_text()
    for m in SENDS_NOTHING_PHYSICAL:
        assert f'"{m}"' not in src, m


def test_selftest_passes():
    assert a.selftest() == 0


class FakeSession:
    def decrypt(self, line):
        assert line.startswith("rpc1:")
        return '{"id": 7, "code": 0}'


def test_decode_line_reads_sealed_and_plain_lines_and_skips_junk():
    assert a.decode_line(FakeSession(), "rpc1:abc") == {"id": 7, "code": 0}
    assert a.decode_line(FakeSession(), '{"Event": "Alert", "code": 429}') == {"Event": "Alert", "code": 429}
    assert a.decode_line(FakeSession(), "not json") is None
    assert a.decode_line(FakeSession(), "") is None
