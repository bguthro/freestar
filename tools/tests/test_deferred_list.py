# SPDX-License-Identifier: GPL-3.0-or-later
"""The deferred list: its table parses, the filters work, and the real files agree (every row has its notes, every tag is in the legend)."""
from pathlib import Path

from research import deferred_list as dl

REPO = Path(__file__).resolve().parent.parent.parent
TABLE = """# Deferred work

## Open

| id | tags | item | status | since |
|---|---|---|---|---|
| D01 | host | Tidy the front | open | 2026-12-10 |
| D02 | night, owner | Stack dither | partly done | 2026-12-22 |
| D03 | indoors | Park after an abort | open | 2026-12-16 |

## After

| D09 | host | Not in the open table | open | 2026-12-01 |
"""
NOTES = """# Notes

## D01 · Tidy the front

**Item.** a

## D02 · Stack dither

**Item.** b
"""


def test_only_the_open_table_is_read():
    rows = dl.parse_open(TABLE)
    assert [r.id for r in rows] == ["D01", "D02", "D03"]
    assert rows[1].tags == ("night", "owner") and rows[1].status == "partly done" and rows[1].since == "2026-12-22"


def test_rows_are_chosen_by_any_of_their_tags_and_by_status():
    rows = dl.parse_open(TABLE)
    assert [r.id for r in dl.select(rows, tag="owner")] == ["D02"]
    assert [r.id for r in dl.select(rows, tag="host")] == ["D01"]
    assert [r.id for r in dl.select(rows, status="open")] == ["D01", "D03"]
    assert [r.id for r in dl.select(rows, tag="night", status="open")] == []


def test_a_notes_section_runs_to_the_next_heading():
    assert dl.notes_section(NOTES, "D01").strip().endswith("**Item.** a")
    assert "**Item.** b" in dl.notes_section(NOTES, "D02") and "**Item.** a" not in dl.notes_section(NOTES, "D02")
    assert dl.notes_section(NOTES, "D09") is None
    assert dl.notes_ids(NOTES) == ["D01", "D02"]


def test_the_command_lists_and_shows(tmp_path, capsys):
    (tmp_path / "deferred.md").write_text(TABLE)
    (tmp_path / "deferred-notes.md").write_text(NOTES)
    assert dl.main(["--tag", "night"], tmp_path) == 0
    out = capsys.readouterr().out
    assert "D02" in out and "D01" not in out
    assert dl.main(["--notes", "D01"], tmp_path) == 0
    assert "**Item.** a" in capsys.readouterr().out
    assert dl.main(["--notes", "D09"], tmp_path) == 1


def test_the_real_list_and_its_notes_agree():
    docs = REPO / "docs" / "research"
    rows = dl.parse_open((docs / "deferred.md").read_text())
    notes = (docs / "deferred-notes.md").read_text()
    ids = [r.id for r in rows]
    table = (docs / "deferred.md").read_text().split("\n## Open\n")[1]
    assert len(rows) == sum(x.startswith("|") for x in table.split("\n")) - 2, "every table line after the header is a row"
    assert rows and len(ids) == len(set(ids)), "ids are unique"
    assert sorted(ids) == sorted(dl.notes_ids(notes)), "every row has its notes and every note has its row"
    for r in rows:
        assert r.tags and set(r.tags) <= dl.TAGS, (r.id, r.tags)
        assert r.status in dl.STATUSES, (r.id, r.status)
        assert r.item.strip(), r.id
        assert dl.notes_section(notes, r.id).strip(), r.id
