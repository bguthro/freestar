# SPDX-License-Identifier: GPL-3.0-or-later
"""validation/app_replay.py: replay a recorded app session (from the front's debug recorder) against a front and diff by shape.
Fixtures here are made up; a real recording holds the owner's site and never goes in the repo."""
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation"))
import app_replay as r  # noqa: E402


def rec(t, d, m, c=1):
    return {"t": t, "c": c, "d": d, "m": m}


def app(t, id, method, params=None):
    m = {"id": id, "method": method}
    if params is not None:
        m["params"] = params
    return rec(t, "app", m)


def reply(t, id, code=0, result=None):
    return rec(t, "imager", {"id": id, "code": code, "result": result if result is not None else {}})


def event(t, name, state):
    return rec(t, "imager", {"Event": name, "state": state})


SESSION = [
    app(0, 1, "get_setting"),
    reply(5, 1, 0, {"stack": {"cont_capt": True}, "x": 1}),
    app(1000, 2, "iscope_start_stack", {"restart": True}),
    reply(1010, 2, 0, "ok"),
    event(1100, "Stack", "working"),
    event(1200, "Exposure", "working"),
    event(1300, "Exposure", "working"),
    event(1400, "Exposure", "start"),
]


class FakeRpc:
    def __init__(self, replies, events):
        self.replies, self.by_method, self.queued, self.calls, self.events = replies, events, [], [], []

    def call(self, method, params=None, timeout=30):
        self.calls.append((method, params))
        self.queued = list(self.by_method.get(method, []))
        code, result = self.replies.get(method, (0, {}))
        return {"method": method, "code": code, "result": result}

    def next_event(self, timeout):
        return self.queued.pop(0) if self.queued else None


def run(records, replies, events, **kw):
    """`events`: method -> the events that follow that request."""
    steps = r.plan(records, allow_motion=kw.pop("allow_motion", False))
    fake = FakeRpc(replies, events)
    return r.replay(fake, steps, sleep=lambda s: None, **kw), fake


def test_load_names_the_bad_line_without_its_text(tmp_path):
    p = tmp_path / "x.jsonl"
    p.write_text(json.dumps(SESSION[0]) + "\nSECRET-TEXT not json\n")
    with pytest.raises(ValueError) as e:
        r.load(p)
    assert "line 2" in str(e.value) and "SECRET" not in str(e.value)


def test_a_recording_with_popen_or_format_emmc_is_refused_before_anything_is_sent():
    for bad in ("popen", "format_emmc"):
        assert r.refused([app(0, 1, bad)]) == [bad]
    assert r.refused(SESSION) == []


def test_the_same_replies_and_events_give_no_diff():
    evs = [{"Event": "Stack", "state": "working"}, {"Event": "Exposure", "state": "working"}, {"Event": "Exposure", "state": "start"}]
    out, fake = run(SESSION, {"get_setting": (0, {"stack": {}, "x": 9}), "iscope_start_stack": (0, "ok")}, {"iscope_start_stack": evs})
    assert out == [] and [c[0] for c in fake.calls] == ["get_setting", "iscope_start_stack"]


def test_a_missing_event_is_reported_by_name_and_state():
    evs = [{"Event": "Stack", "state": "working"}, {"Event": "Exposure", "state": "working"}]  # no Exposure start (the 414 case)
    out, _ = run(SESSION, {}, {"iscope_start_stack": evs})
    assert any("iscope_start_stack" in l and "Exposure" in l and "start" in l for l in out), out


def test_a_different_reply_code_is_reported():
    out, _ = run(SESSION, {"iscope_start_stack": (106, "x")}, {"iscope_start_stack": [{"Event": "Stack", "state": "working"}, {"Event": "Exposure", "state": "working"}, {"Event": "Exposure", "state": "start"}]})
    assert any("iscope_start_stack" in l and "106" in l for l in out), out


def test_different_values_with_the_same_shape_give_no_diff():
    a = r.shape_reply({"code": 0, "result": {"a": 1, "b": "x"}})
    b = r.shape_reply({"code": 0, "result": {"b": "other", "a": 99}})
    assert a == b
    assert r.shape_reply({"code": 0, "result": {"a": 1}}) != r.shape_reply({"code": 0, "result": {"a": 1, "c": 2}})


def test_periodic_noise_events_are_ignored_and_repeats_collapse():
    assert r.shape_events([{"Event": "PiStatus"}, {"Event": "Exposure", "state": "working"}, {"Event": "Exposure", "state": "working"}]) == [("Exposure", "working")]


def test_motion_methods_are_skipped_unless_allowed():
    recs = [app(0, 1, "scope_park", {"equ_mode": False}), reply(5, 1), app(10, 2, "get_setting"), reply(15, 2)]
    steps = r.plan(recs, allow_motion=False)
    assert [(s.method, s.skipped) for s in steps] == [("scope_park", "motion"), ("get_setting", None)]
    assert [s.skipped for s in r.plan(recs, allow_motion=True)] == [None, None]
    out, fake = run(recs, {}, {})
    assert [c[0] for c in fake.calls] == ["get_setting"]


def test_gaps_are_capped_and_scaled_by_speed():
    steps = r.plan(SESSION, allow_motion=False)
    assert [round(s.gap_s, 3) for s in steps] == [0.0, 1.0]
    assert r.gap(1.0, speed=2.0, max_gap=10) == 0.5
    assert r.gap(60.0, speed=1.0, max_gap=5) == 5


def test_a_batch_request_becomes_one_step_per_element_with_replies_matched_by_id():
    recs = [rec(0, "app", [{"id": 1, "method": "a"}, {"id": 2, "method": "b"}]), rec(5, "imager", [{"id": 1, "code": 0, "result": {}}, {"id": 2, "code": 7, "result": {}}])]
    steps = r.plan(recs, allow_motion=False)
    assert [(s.method, s.expected_code) for s in steps] == [("a", 0), ("b", 7)]


HEARTBEATS = [
    app(0, 1, "iscope_start_stack", {"restart": True}),
    reply(5, 1, 0, "ok"),
    event(100, "Stack", "working"),
    app(6000, 2, "test_connection"),
    reply(6002, 2, 0, "server connected!"),
    event(6100, "Exposure", "start"),
    app(12000, 3, "test_connection"),
    reply(12002, 3, 0, "server connected!"),
    app(20000, 4, "get_setting"),
    reply(20005, 4, 0, {"x": 1}),
]


def test_heartbeats_are_not_steps_and_do_not_split_the_event_window():
    steps = r.plan(HEARTBEATS, allow_motion=False)
    assert [s.method for s in steps] == ["iscope_start_stack", "get_setting"]
    assert steps[0].expected_events == [("Stack", "working"), ("Exposure", "start")]
    assert round(steps[1].gap_s, 3) == 20.0  # the gap still spans the whole wait


def test_the_replay_sends_its_own_heartbeats_while_it_waits_so_the_front_does_not_close_it():
    steps = r.plan(HEARTBEATS, allow_motion=False)
    fake = FakeRpc({}, {})
    r.replay(fake, steps, sleep=lambda s: None, max_gap=20.0, heartbeat_every=5.0)
    methods = [c[0] for c in fake.calls]
    assert methods.count("test_connection") >= 2 and methods[0] == "iscope_start_stack" and "get_setting" in methods, methods
