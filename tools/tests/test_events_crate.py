# SPDX-License-Identifier: GPL-3.0-or-later
"""The event crate (daemons/events): its registry covers the vendored spec, its samples match the spec's schemas, and no daemon builds
an event outside it. See docs/superpowers/specs/2026-12-21-event-system-design.md.

PENDING lists the daemons whose emitters have not moved to the crate yet; each daemon's move removes its name, and the list ends empty."""
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest
import yaml
from jsonschema import Draft202012Validator

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "events"
SPEC = CRATE / "spec"
STATUSES = {"ours", "stock", "not-applicable", "to-build"}
PENDING = ["camera", "imaging", "front", "guider", "updater"]


def catalog_events():
    return {f"{a.name}/{f.stem}" for a in (SPEC / "catalog").iterdir() if (a / "events").is_dir() for f in (a / "events").glob("*.yaml")}


def registry():
    return json.loads((CRATE / "registry.json").read_text())


def test_registry_matches_vendored_catalog():
    reg = registry()
    assert set(reg) == catalog_events()
    daemons = {p.name for p in (REPO / "daemons").iterdir() if p.is_dir()}
    for key, row in reg.items():
        assert row["status"] in STATUSES, key
        if row["status"] == "ours":
            assert row.get("owner") in daemons, key
        else:
            assert row.get("reason"), f"{key} needs a reason"


def samples():
    if shutil.which("cargo") is None:
        pytest.skip("needs cargo")
    out = subprocess.run(["cargo", "run", "--quiet", "--manifest-path", str(CRATE / "Cargo.toml"), "--bin", "event-samples"],
                         capture_output=True, text=True, check=True).stdout
    return [json.loads(line) for line in out.splitlines() if line.strip()]


def area_of(fn, name):
    keys = [k for k in registry() if k.endswith("/" + name)]
    assert keys, f"{fn}: no registry row for {name}"
    if len(keys) == 1:
        return keys[0]
    return ("guider/" if fn.startswith("guiding::") else "updater/" if fn.startswith("updater::") else "control/") + name


def schema_of(key):
    sys.path.insert(0, str(SPEC / "tools"))
    import specload
    area, name = key.split("/")
    path = SPEC / "catalog" / area / "events" / f"{name}.yaml"
    return specload.resolve(specload.load(path)["payload"], str(path))


def exceptions():
    p = CRATE / "exceptions.json"
    return json.loads(p.read_text()) if p.exists() else {}


def test_every_sample_validates_against_its_schema():
    ex = exceptions().get("fields", {})
    for s in samples():
        event = dict(s["event"], Timestamp="1234.123456789")
        key = area_of(s["fn"], event["Event"])
        extra = set(ex.get(key, []))
        problems = [e.message for e in Draft202012Validator(schema_of(key)).iter_errors(event)
                    if not (e.validator == "additionalProperties" and all(x in extra for x in re.findall(r"'([^']+)'", e.message)))]
        assert not problems, f"{s['fn']} ({key}): {problems}"


def test_samples_name_only_ours_rows():
    for s in samples():
        key = area_of(s["fn"], s["event"]["Event"])
        assert registry()[key]["status"] == "ours", f"{s['fn']} builds {key}, which is not an ours row"


LITERAL = re.compile(r'"Event"\s*:\s*"|insert\(\s*"Event"[^;]*json!\(\s*"|\\"Event\\":\\"|\bemit\(\s*"|protocol::event\(\s*"')


def literal_hits():
    """Daemon -> source files (outside tests and the crate) that build an event by hand."""
    hits = {}
    for d in sorted((REPO / "daemons").iterdir()):
        if d.name in ("events",) or not (d / "src").is_dir():
            continue
        for f in sorted((d / "src").rglob("*.rs")):
            if f.name.endswith("_tests.rs") or f.name == "test_support.rs" or "spec" in f.relative_to(d).parts:
                continue
            if LITERAL.search(f.read_text().split("#[cfg(test)]")[0]):
                hits.setdefault(d.name, []).append(str(f.relative_to(REPO)))
    return hits


def test_pending_daemons_are_the_only_ones_with_literals():
    hits = literal_hits()
    assert {d: f for d, f in hits.items() if d not in PENDING} == {}, "a daemon that has moved builds an event by hand"
    assert [d for d in PENDING if d not in hits] == [], "a daemon in PENDING has no literals left: take it out of PENDING"


def test_ours_rows_have_constructors():
    built = {area_of(s["fn"], s["event"]["Event"]) for s in samples()}
    ex = exceptions().get("no_constructor", {})
    for key, row in registry().items():
        if row["status"] == "ours" and row["owner"] not in PENDING and key not in ex:
            assert key in built, f"{key} is ours ({row['owner']}) but no constructor builds it"
