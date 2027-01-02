# SPDX-License-Identifier: GPL-3.0-or-later
"""The telemetry files the owner imports (docs/superpowers/plans/2026-12-12-telemetry.md, Task 4): the dashboard only asks for
metrics the daemons emit, the scrape job is well formed, and neither file carries a site position."""
import json
import re
from pathlib import Path

import yaml

REPO = Path(__file__).resolve().parent.parent.parent
DIR = REPO / "docs" / "telemetry"


def emitted():
    names = set()
    for src in [REPO / "daemons/imaging/src/metrics.rs", REPO / "daemons/telemetry/src/power.rs", REPO / "daemons/front/src/metrics.rs", REPO / "daemons/guider/src/trace.rs", *sorted((REPO / "daemons/camera/src").glob("metrics.rs"))]:
        names |= set(re.findall(r'"(freestar_[a-z_]+)"', src.read_text()))
    return names


def queried(dashboard):
    exprs = []
    for panel in dashboard["panels"]:
        exprs += [t["expr"] for t in panel.get("targets", []) if "expr" in t]
    return exprs, {m for e in exprs for m in re.findall(r"freestar_[a-z_]+", e)}


def test_the_dashboard_asks_only_for_metrics_the_daemons_emit():
    d = json.loads((DIR / "freestar-dashboard.json").read_text())
    exprs, names = queried(d)
    assert exprs, "the dashboard has queries"
    known = emitted()
    # A histogram is queried through its _bucket, _sum or _count series.
    base = {re.sub(r"_(bucket|sum|count)$", "", n) for n in names}
    assert base <= known, base - known


def test_the_scrape_job_is_named_freestar_and_has_the_one_port():
    y = yaml.safe_load((DIR / "prometheus-scrape.yml").read_text())
    jobs = y["scrape_configs"]
    assert [j["job_name"] for j in jobs] == ["freestar"]
    targets = jobs[0]["static_configs"][0]["targets"]
    assert targets == ["UNIT_ADDRESS:9479"]


def test_no_site_position_is_in_the_telemetry_files():
    for f in DIR.iterdir():
        text = f.read_text()
        assert not re.search(r"SITELAT|SITELONG|latitude|longitude", text, re.I), f.name


def spans_emitted():
    src = (REPO / "daemons/imaging/src/stackd.rs").read_text()
    return set(re.findall(r'(?:root|child)\("([a-z_]+)"\)', src))


def test_the_dashboard_traceql_names_only_spans_the_code_emits():
    d = json.loads((DIR / "freestar-dashboard.json").read_text())
    queries = [t["query"] for p in d["panels"] for t in p.get("targets", []) if t.get("queryType") == "traceql"]
    assert len(queries) >= 3, "the dashboard has trace panels"
    named = {m for q in queries for m in re.findall(r'name\s*=\s*"([a-z_]+)"', q)}
    assert named and named <= spans_emitted(), named - spans_emitted()
    assert {"frame", "capture", "stack", "solve", "dark_run"} <= spans_emitted()
