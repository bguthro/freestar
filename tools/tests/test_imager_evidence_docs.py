"""The imager evidence documents (docs/superpowers/plans/2026-12-09-imager-evidence-and-survey.md): each must exist, carry its
headings and at least one evidence label, so a deliverable cannot be left half-written."""
import re
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
LABELS = ("OBSERVED", "READ", "INFERRED")

REQUIRED: dict[str, list[str]] = {
    "docs/validation/imager-survey.md": [
        "## Question", "## Method", "## Running processes", "## Listening ports", "## Scripts and helpers",
        "## Kernel modules", "## Libraries", "## Replaced so far", "## Still ZWO", "## Evidence", "## Still unknown",
    ],
    "docs/validation/imager-anatomy.md": [
        "## Question", "## Build and linkage", "## Embedded components", "## Subsystems", "## Threads and queues",
        "## Files and devices it opens", "## Ports and protocols it serves", "## Evidence", "## Still unknown",
    ],
    "docs/validation/imager-request-surface.md": [
        "## Question", "## Source and method", "## By subsystem", "## Dependencies between subsystems", "## Events the imager emits",
        "## Methods the imager sends to the guider", "## Unused and risky methods", "## Evidence", "## Still unknown",
    ],
    "docs/research/imager-reuse.md": [
        "## Question", "## Licence rules for this project", "## Plate solving", "## Stacking and calibration",
        "## Image formats and EXIF", "## Autofocus", "## Polar alignment", "## Streaming and recording",
        "## Scheduler and mosaic", "## Verdicts", "## Evidence", "## Still unknown",
    ],
    "docs/validation/imager-takeover-options.md": [
        "## Question", "## How the stock world starts and restarts the imager",
        "## Who talks to 4700, 4701 and 4800 and how they find it",
        "## What the stock imager does if its ports or helpers differ", "## Options", "## Recommendation",
        "## Proof on the unit", "## Evidence", "## Still unknown",
    ],
    "docs/research/imager-roadmap.md": [
        "## Question", "## Inputs", "## What is left", "## Stages", "## Estimates", "## Risks and unknowns",
        "## Recommended next plan", "## Evidence",
    ],
    "docs/validation/imager-camera-path.md": [
        "## Question", "## Devices and nodes", "## Capture setup", "## Frame formats and sizes", "## Rates and timing",
        "## Exposure, gain and control path", "## What the open drivers already provide", "## Trace window", "## Evidence",
        "## Still unknown",
    ],
}


@pytest.mark.parametrize("path", sorted(REQUIRED))
def test_each_imager_document_has_its_headings_and_a_label(path):
    f = REPO / path
    assert f.is_file(), f"{path} is missing"
    text = f.read_text()
    for h in REQUIRED[path]:
        assert re.search(rf"^{re.escape(h)}\s*$", text, re.M), f"{path}: heading {h!r} missing"
    assert any(l in text for l in LABELS), f"{path}: no evidence label"


def test_the_survey_still_zwo_table_has_its_columns():
    text = (REPO / "docs/validation/imager-survey.md").read_text()
    sec = text.split("## Still ZWO", 1)[1].split("\n## ", 1)[0]
    assert re.search(r"\|\s*item\s*\|\s*kind\s*\|\s*size\s*\|\s*needed by\s*\|\s*notes\s*\|", sec)


def test_the_reuse_verdicts_table_has_its_columns():
    text = (REPO / "docs/research/imager-reuse.md").read_text()
    sec = text.split("## Verdicts", 1)[1].split("\n## ", 1)[0]
    assert re.search(r"\|\s*subsystem\s*\|\s*candidate\s*\|\s*licence\s*\|\s*verdict\s*\|\s*notes\s*\|", sec)


def test_the_roadmap_has_a_stage_table_and_states_its_assumptions():
    text = (REPO / "docs/research/imager-roadmap.md").read_text()
    stages = text.split("## Stages", 1)[1].split("\n## ", 1)[0]
    assert re.search(r"\|\s*stage\s*\|\s*what it replaces\s*\|\s*depends on\s*\|\s*size\s*\|\s*proof on the unit\s*\|", stages)
    assert "assumes" in text.split("## Estimates", 1)[1].split("\n## ", 1)[0]
