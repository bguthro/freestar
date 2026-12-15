# SPDX-License-Identifier: GPL-3.0-or-later
"""Replay a recorded app session against a front and diff by shape.

    app_replay.py HOST --key PEM RECORDING.jsonl [--port 4705] [--speed N] [--max-gap S] [--allow-motion]

RECORDING is a file the front's debug recorder wrote (`handover.sh record on`; docs/superpowers/specs/2026-12-15-app-session-recorder-design.md):
one JSON line per decrypted message, `{"t": ms, "c": client, "d": "app"|"imager", "m": message}`. The app's requests are sent in order, with
their recorded gaps (scaled by --speed, each capped at --max-gap), over the signed session `app_session.Rpc` opens. What comes back is compared
to what the imager sent in the recording by SHAPE only: the reply's code and the names of its result members, and the ordered (Event, state)
pairs seen before the next request. Values, ids and timestamps are ignored. A recording holds the owner's site: it never goes in the repo,
and the output here names methods, codes and event names only.

Never sent: `popen` and `format_emmc` (the whole recording is refused). Mount motion (`scope_park`, `scope_move_to_horizon`, `iscope_start_goto`,
`scope_speed_move`) is skipped unless --allow-motion.
"""
import argparse
import difflib
import json
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

FORBIDDEN = {"popen", "format_emmc"}
MOTION = {"scope_park", "scope_move_to_horizon", "iscope_start_goto", "scope_speed_move"}
# events that fire on their own clock, whatever the app did
NOISE = {"PiStatus"}


@dataclass
class Step:
    method: str
    params: object
    gap_s: float
    skipped: str | None
    expected_code: object
    expected_shape: tuple
    expected_events: list = field(default_factory=list)


def load(path):
    """The records of a recording; a bad line raises ValueError naming the line number, never its text."""
    out = []
    for n, text in enumerate(Path(path).read_text().splitlines(), 1):
        if not text.strip():
            continue
        try:
            rec = json.loads(text)
        except ValueError:
            raise ValueError(f"line {n} is not JSON") from None
        if not isinstance(rec, dict) or rec.get("d") not in ("app", "imager") or "t" not in rec or "m" not in rec:
            raise ValueError(f"line {n} is not a recorder line")
        out.append(rec)
    return out


def _requests(m):
    return [e for e in (m if isinstance(m, list) else [m]) if isinstance(e, dict) and "method" in e]


def refused(records):
    """The forbidden methods a recording holds, in the order first seen."""
    seen = []
    for rec in records:
        if rec["d"] == "app":
            seen += [q["method"] for q in _requests(rec["m"]) if q["method"] in FORBIDDEN and q["method"] not in seen]
    return seen


def shape_reply(msg):
    """(code, result member names, or the result's type name): what must match between two runs."""
    if not isinstance(msg, dict):
        return (None, "none")
    res = msg.get("result")
    keys = tuple(sorted(res)) if isinstance(res, dict) else type(res).__name__
    return (msg.get("code"), keys)


def shape_events(events):
    """The ordered (Event, state) pairs, periodic noise dropped and consecutive repeats collapsed."""
    out = []
    for e in events:
        name = e.get("Event")
        if name is None or name in NOISE:
            continue
        pair = (name, e.get("state"))
        if not out or out[-1] != pair:
            out.append(pair)
    return out


def gap(seconds, speed=1.0, max_gap=10.0):
    return min(seconds / speed, max_gap)


def _reply_for(records, start, q):
    """The imager's reply to request `q`: the first later reply message with its id (alone or inside a batch reply)."""
    for rec in records[start + 1 :]:
        if rec["d"] != "imager":
            continue
        for e in rec["m"] if isinstance(rec["m"], list) else [rec["m"]]:
            if isinstance(e, dict) and "Event" not in e and "id" in e and e["id"] == q.get("id"):
                return e
    return None


HEARTBEAT = "test_connection"


def plan(records, allow_motion):
    # heartbeats keep the app connected; they are not part of what is compared, and must not cut an event window short
    app_idx = [i for i, rec in enumerate(records) if rec["d"] == "app" and _requests(rec["m"])
               and not all(q["method"] == HEARTBEAT for q in _requests(rec["m"]))]
    steps, prev_t = [], None
    for n, i in enumerate(app_idx):
        end = app_idx[n + 1] if n + 1 < len(app_idx) else len(records)
        window = [e for rec in records[i + 1 : end] if rec["d"] == "imager" for e in ([rec["m"]] if isinstance(rec["m"], dict) else [])]
        events = shape_events([e for e in window if "Event" in e])
        t = records[i]["t"]
        reqs = _requests(records[i]["m"])
        for k, q in enumerate(reqs):
            rep = _reply_for(records, i, q)
            skipped = "motion" if q["method"] in MOTION and not allow_motion else None
            steps.append(Step(q["method"], q.get("params"), 0.0 if prev_t is None or k else (t - prev_t) / 1000.0, skipped,
                              (rep or {}).get("code"), shape_reply(rep), events if k == len(reqs) - 1 else []))
        prev_t = t
    return steps


def _drain(rpc, seconds):
    """The events that arrive within `seconds` (those already queued first); stops early if the source goes quiet."""
    got = []
    while getattr(rpc, "events", None):
        got.append(rpc.events.pop(0))
    end = time.monotonic() + seconds
    while True:
        ev = rpc.next_event(max(0.0, end - time.monotonic()))
        if ev is None:
            break
        got.append(ev)
    return got


def _diff_events(method, want, got):
    out = []
    for op, a0, a1, b0, b1 in difflib.SequenceMatcher(None, want, got).get_opcodes():
        out += [f"{method}: event missing {n} {s}" for n, s in want[a0:a1] if op in ("delete", "replace")]
        out += [f"{method}: unexpected event {n} {s}" for n, s in got[b0:b1] if op in ("insert", "replace")]
    return out


def replay(rpc, steps, sleep=time.sleep, speed=1.0, max_gap=10.0, settle=1.0, heartbeat_every=5.0):
    """Sends the steps; returns the diff lines (empty when the shapes match). Skipped steps are not sent."""
    out = []
    for n, s in enumerate(steps):
        if s.skipped:
            continue
        rep = rpc.call(s.method, s.params)
        window = gap(steps[n + 1].gap_s, speed, max_gap) if n + 1 < len(steps) else settle
        got_events = []  # the wait for the next request is spent collecting this one's events, with a heartbeat now and then
        while window > 0:
            chunk = min(window, heartbeat_every)
            got_events += _drain(rpc, chunk)
            window -= chunk
            if window > 0:
                rpc.call(HEARTBEAT)
        events = shape_events(got_events)
        got = shape_reply(rep)
        if got[0] != s.expected_code:
            out.append(f"{s.method}: reply code expected {s.expected_code} got {got[0]}")
        elif got[1] != s.expected_shape[1]:
            out.append(f"{s.method}: result members expected {s.expected_shape[1]} got {got[1]}")
        out += _diff_events(s.method, s.expected_events, events)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("host")
    ap.add_argument("recording")
    ap.add_argument("--key", required=True)
    ap.add_argument("--port", type=int, default=4705)
    ap.add_argument("--speed", type=float, default=1.0)
    ap.add_argument("--max-gap", type=float, default=10.0)
    ap.add_argument("--allow-motion", action="store_true")
    a = ap.parse_args()
    records = load(a.recording)
    bad = refused(records)
    if bad:
        print("refused: the recording holds " + ", ".join(bad), file=sys.stderr)
        return 1
    steps = plan(records, a.allow_motion)
    from app_session import Rpc

    diff = replay(Rpc(a.host, a.port, a.key), steps, speed=a.speed, max_gap=a.max_gap)
    print(json.dumps({"steps": len(steps), "skipped": sum(1 for s in steps if s.skipped), "diffs": len(diff)}))
    for line in diff:
        print(line)
    return 1 if diff else 0


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    sys.exit(main())
