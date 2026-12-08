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
