# SPDX-License-Identifier: GPL-3.0-or-later
"""Our replies and events against the seestar-spec catalog's schemas (checks wrong types, error codes the spec does not list, and keys it does not name).

    spec_shapes.py control HOST --key PEM    live read-only calls and a short star view through the front on 4705 (hand-over on)
    spec_shapes.py guider HOST               the guider's read-only getters on loopback 4400, over ssh as pi
    spec_shapes.py events                    every `json!({"Event": ...})` literal in daemons/ against each event's properties (no unit)

Run with `uv run --with cryptography --with jsonschema --with pyyaml python tools/validation/spec_shapes.py ...`. The spec checkout is
SEESTAR_SPEC (default ~/Development/seestar-spec). Only paths and expected types are printed, never a value seen, and no method that
returns the owner's site (`scope_get_location`, `get_user_location`, `get_setting`) is called. The control run starts and stops a view:
the wheel should be open and the scope parked. Findings are recorded in docs/validation/spec-shapes-*.md.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

SPEC = os.path.expanduser(os.environ.get("SEESTAR_SPEC", "~/Development/seestar-spec"))
ROOT = Path(__file__).resolve().parents[2]
SITE_METHODS = {"scope_get_location", "get_user_location", "get_setting"}
NOISE = ("PiStatus", "BalanceSensor")


def spec_available():
    return os.path.isdir(SPEC + "/catalog")


def _spec():
    sys.path.insert(0, SPEC + "/tools")
    import specload
    from jsonschema import Draft202012Validator
    return specload, Draft202012Validator


def doc(area, kind, name):
    path = f"{SPEC}/catalog/{area}/{kind}/{name}.yaml"
    return (path, _spec()[0].load(path)) if os.path.exists(path) else (None, None)


def _short(v):
    s = json.dumps(v, default=str)
    return s if len(s) < 60 else s[:57] + "..."


def violations(instance, schema):
    out = []
    for e in _spec()[1](schema).iter_errors(instance):
        p = "/".join(str(x) for x in e.absolute_path) or "(top)"
        if e.validator == "required":
            have = e.instance if isinstance(e.instance, dict) else {}
            out.append(f"{p}: missing {[k for k in e.validator_value if k not in have]}")
        elif e.validator in ("type", "enum", "const", "minimum", "maximum", "format", "pattern", "oneOf", "anyOf"):
            out.append(f"{p}: {e.validator} expects {_short(e.validator_value)}")
        else:
            out.append(f"{p}: {e.validator}")
    return out


def props(schema):
    """The properties of a schema, merged across its allOf branches (the spec's reply schemas compose with allOf)."""
    if not isinstance(schema, dict):
        return {}
    out = dict(schema.get("properties", {}))
    for sub in schema.get("allOf", []):
        for k, v in props(sub).items():
            out.setdefault(k, v)
    return out


def extras(instance, schema, path=""):
    """Keys sent that the schema does not define: a gap in the spec, or ours."""
    out, p = [], props(schema)
    if isinstance(instance, dict) and p:
        for k, v in instance.items():
            out += [f"{path}/{k}".lstrip("/")] if k not in p else extras(v, p[k], f"{path}/{k}")
    elif isinstance(instance, list) and isinstance(schema, dict) and isinstance(schema.get("items"), dict):
        for i, v in enumerate(instance[:3]):
            out += extras(v, schema["items"], f"{path}[{i}]")
    return out


class Report:
    def __init__(self):
        self.rows = []

    def add(self, area, name, label, problems, notes=()):
        self.rows.append((area, name, label, list(problems), list(notes)))

    def bad(self):
        return [r for r in self.rows if r[3]]

    def print(self):
        for area, name, label, problems, notes in self.rows:
            print(("OK  " if not problems else "BAD ") + f"{area}/{name} [{label}]" + (" | " + "; ".join(notes) if notes else ""))
            for p in problems:
                print("      -", p)
        print(f"\n{len(self.rows)} checked, {len(self.bad())} with problems")


def check_reply(rep, area, method, reply, label=""):
    path, d = doc(area, "methods", method)
    if d is None:
        rep.add(area, method, label or "reply", [], ["no spec entry for this method"])
        return
    resolve = _spec()[0].resolve
    ok = reply.get("code") == 0
    schema = resolve(d["reply_success" if ok else "reply_error"], path)
    probs, notes = violations(reply, schema), []
    if ex := extras(reply, schema):
        notes.append(f"fields not in spec: {ex}")
    if not ok:
        listed = {e.get("code"): e.get("label") for e in d.get("errors", [])}
        c = reply.get("code")
        if c not in listed:
            probs.append(f"code {c} is not among the spec's errors for this method {sorted(k for k in listed if k is not None)}")
        elif listed[c] and reply.get("error") != listed[c]:
            probs.append(f"code {c} text is {reply.get('error')!r}, spec label {listed[c]!r}")
    rep.add(area, method, label or ("ok" if ok else f"error {reply.get('code')}"), probs, notes)


def check_event(rep, areas, ev):
    name = ev.get("Event")
    for area in areas:
        path, d = doc(area, "events", name)
        if d is not None:
            schema = _spec()[0].resolve(d["payload"], path)
            ex = extras(ev, schema)
            state = ev.get("state") if isinstance(ev.get("state"), str) else ""
            rep.add(area, "event " + name, state, violations(ev, schema), [f"fields not in spec: {ex}"] if ex else [])
            return
    rep.add("?", "event " + str(name), "", [], ["no spec entry for this event"])


def run_control(host, key):
    sys.path.insert(0, str(Path(__file__).parent))
    from app_session import Rpc
    rep, events, a = Report(), [], Rpc(host, 4705, key)

    def call(m, p=None, label=""):
        check_reply(rep, "control", m, a.call(m, p, timeout=15), label)

    def drain(secs):
        end = time.monotonic() + secs
        while time.monotonic() < end:
            e = a.next_event(0.5)
            if e and "Event" in e:
                events.append(e)
        events.extend(e for e in a.events if "Event" in e)
        a.events.clear()

    for m, p in [("test_connection", None), ("test", None), ("get_power_supply", None), ("need_reboot", None), ("pi_get_time", None),
                 ("get_view_state", None), ("get_control_value", {"name": "temperature"}), ("get_stack_info", None), ("get_dark_files", None),
                 ("stop_exposure", None), ("stop_auto_focuse", None), ("stop_create_dark", None), ("iscope_stop_view", None)]:
        call(m, p, "idle")
    drain(2)
    call("iscope_start_view", {"mode": "star"}, "start")
    drain(6)
    call("get_view_state", None, "running")
    call("set_setting", {"rtsp_roi_index": 1}, "view setting")
    drain(2)
    call("iscope_stop_view", None, "stop")
    drain(4)
    call("get_view_state", None, "after stop")
    for ev in events:
        if ev.get("Event") not in NOISE:
            check_event(rep, ["control"], ev)
    return rep


GUIDER_SCRIPT = r'''
import json, socket, sys, time
s = socket.create_connection(("127.0.0.1", 4400), timeout=5); buf = b""
def lines(wait):
    global buf
    end, out = time.time() + wait, []
    s.settimeout(0.3)
    while time.time() < end:
        try: d = s.recv(65536)
        except socket.timeout: continue
        if not d: break
        buf += d
        while b"\n" in buf:
            l, _, buf = buf.partition(b"\n")
            if l.strip():
                try: out.append(json.loads(l))
                except ValueError: pass
    return out
res = []
for i, m in enumerate(sys.argv[1:], 1):
    s.sendall((json.dumps({"id": i, "method": m}) + "\r\n").encode())
    got = lines(0.6)
    res.append({"method": m, "reply": next((g for g in got if g.get("id") == i), None), "events": [g for g in got if "Event" in g]})
res.append({"method": "(idle)", "reply": None, "events": [g for g in lines(3) if "Event" in g]})
print(json.dumps(res))
'''


def guider_methods():
    names = sorted(p[:-5] for p in os.listdir(f"{SPEC}/catalog/guider/methods"))
    return ["test_connection"] + [n for n in names if (n.startswith(("get_", "scope_get_", "can_")) or n == "scope_is_moving") and n not in SITE_METHODS]


def run_guider(host):
    methods = guider_methods()
    assert not SITE_METHODS & set(methods)
    out = subprocess.run(["ssh", f"pi@{host}", "python3 - " + " ".join(methods)], input=GUIDER_SCRIPT, capture_output=True, text=True, check=True).stdout
    rep = Report()
    for s in json.loads(out):
        if s["method"] != "(idle)":
            if s["reply"] is None:
                rep.add("guider", s["method"], "no reply", ["no reply within 0.6 s"])
            else:
                check_reply(rep, "guider", s["method"], s["reply"])
        for e in s["events"]:
            if e.get("Event") not in NOISE:
                check_event(rep, ["guider", "control"], e)
    return rep


def literal_keys(text):
    """(event name, top-level keys) of each `json!({"Event": "X", ...})` literal."""
    for m in re.finditer(r'json!\(\{\s*"Event":\s*"([A-Za-z0-9]+)"', text):
        i, depth, j = text.index("{", m.start()), 0, text.index("{", m.start())
        while j < len(text):
            depth += text[j] == "{"
            depth -= text[j] == "}"
            if depth == 0:
                break
            j += 1
        keys, d = [], 0
        for mm in re.finditer(r'[{\[]|[}\]]|"([A-Za-z_0-9]+)"\s*:', text[i + 1:j]):
            s = mm.group(0)
            d += s in "{[" and 1 or (s in "}]" and -1 or 0)
            if d == 0 and mm.group(1):
                keys.append(mm.group(1))
        yield m.group(1), keys


def run_events():
    rep, lits = Report(), {}
    for p in sorted((ROOT / "daemons").rglob("*.rs")):
        if "target" in p.parts or p.name.endswith("_tests.rs") or "tests" in p.parts or p.name == "blackbox.rs":
            continue
        for ev, keys in literal_keys(p.read_text().split("#[cfg(test)]")[0]):
            lits.setdefault(ev, []).append((p.name, keys))
    for ev, items in sorted(lits.items()):
        for area in ("control", "guider"):
            path, d = doc(area, "events", ev)
            if d:
                break
        else:
            rep.add("?", "event " + ev, "static", [], [f"no spec entry (emitted in {sorted({f for f, _ in items})})"])
            continue
        sc = _spec()[0].resolve(d["payload"], path)
        pr, probs = props(sc), []
        for f, keys in items:
            probs += [f"{f}: key {k!r} not in spec" for k in keys if k not in pr]
        rep.add(area, "event " + ev, f"{len(items)} literals", sorted(set(probs)))
    return rep


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="mode", required=True)
    c = sub.add_parser("control")
    c.add_argument("host")
    c.add_argument("--key", required=True)
    sub.add_parser("guider").add_argument("host")
    sub.add_parser("events")
    a = ap.parse_args()
    if not spec_available():
        sys.exit(f"no seestar-spec checkout at {SPEC} (set SEESTAR_SPEC)")
    rep = {"control": lambda: run_control(a.host, a.key), "guider": lambda: run_guider(a.host), "events": run_events}[a.mode]()
    rep.print()
    sys.exit(1 if rep.bad() else 0)


if __name__ == "__main__":
    main()
