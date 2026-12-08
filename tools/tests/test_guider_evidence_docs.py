"""The guider evidence documents (plan 2026-12-08-guider-daemon-evidence-and-spec) must be complete.

Each document is checked for its required headings and for at least one evidence label, so a deliverable cannot be
left half-written. Later tasks add their document here first (RED), then write it."""
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]

REQUIRED = {
    "docs/validation/guider-frame-source.md": [
        "## Question",
        "## Mechanism",
        "## Direction and trigger",
        "## Frame format",
        "## Rate and size",
        "## What a host replay needs",
        "## Evidence",
        "## Still unknown",
    ],
    "docs/validation/guider-stock-world-without-guider.md": [
        "## Question",
        "## How the stock world starts and restarts the guider",
        "## What the stock imager does when 4400 is unavailable or answers differently",
        "## Options",
        "## Recommendation",
        "## Proof on the unit",
        "## Evidence",
        "## Still unknown",
    ],
    "docs/superpowers/plans/2026-12-08-guider-reference-capture.md": [
        "## Preconditions (owner present)",
        "## Tools on the unit",
        "## Captures",
        "## What is never recorded",
        "## Stop conditions",
        "## Reference document outline",
    ],
    "docs/validation/guider-reference.md": [
        "## Setup",
        "## Idle serial traffic",
        "## 4400 and 4500 traffic at rest",
        "## Owner action",
        "## Getter replies",
        "## Camera and frames",
        "## What this changes in the design",
        "## Not captured",
    ],
    "docs/research/phd2-reuse.md": [
        "## Licence (checked 2026-12-08)",
        "## Verdict",
        "## Method to PHD2 map",
        "## Parameters and defaults fixed by the spec",
        "## Evidence",
        "## Still unknown",
    ],
    "docs/validation/guider-imager-requests.md": ["## Inputs", "## Requests", "## Limits"],
    "docs/validation/guider-gaps-for-seestar-spec.md": [
        "## Methods the guider registers that the catalog lacks",
        "## Differences between the 32-bit and 64-bit builds",
        "## Events the imager consumes",
        "## Wide camera and speed_move_ratio",
        "## Notes for the maintainers",
    ],
}

LABELS = ("READ", "OBSERVED", "INFERRED")


@pytest.mark.parametrize("path", sorted(REQUIRED))
def test_each_evidence_document_has_its_headings_and_a_label(path):
    f = REPO / path
    assert f.is_file(), f"{path} is missing"
    text = f.read_text()
    for heading in REQUIRED[path]:
        assert heading in text, f"{path}: missing heading {heading!r}"
    assert any(label in text for label in LABELS), f"{path}: no READ/OBSERVED/INFERRED label"


def test_phd2_reuse_document_names_the_upstream_repository():
    text = (REPO / "docs/research/phd2-reuse.md").read_text()
    assert "https://github.com/OpenPHDGuiding/phd2" in text


def test_capture_plan_states_its_safety_phrases():
    text = (REPO / "docs/superpowers/plans/2026-12-08-guider-reference-capture.md").read_text()
    for phrase in ("stock boot", "read-only", "no write to /dev/ttyS3", "owner present"):
        assert phrase in text, phrase
