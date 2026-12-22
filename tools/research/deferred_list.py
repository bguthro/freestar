# SPDX-License-Identifier: GPL-3.0-or-later
"""List the open rows of docs/research/deferred.md by where they can be done.

    uv run python -m research.deferred_list                  every open row
    uv run python -m research.deferred_list --tag indoors    rows with that tag (host, indoors, day, night, owner, blocked)
    uv run python -m research.deferred_list --status open    rows with that status (open, partly done)
    uv run python -m research.deferred_list --notes D57      the full notes of one row (docs/research/deferred-notes.md)

The table keeps one short line per item; the evidence and history are in the notes file under the same id.
"""
import argparse
import re
import sys
from collections import namedtuple
from pathlib import Path

TAGS = {"host", "indoors", "day", "night", "owner", "blocked"}
STATUSES = {"open", "partly done"}
Row = namedtuple("Row", "id tags item status since")


def parse_open(text):
    """The rows of the table under `## Open`: `| id | tags | item | status | since |`."""
    rows, inside = [], False
    for line in text.split("\n"):
        if line.startswith("## "):
            inside = line.strip() == "## Open"
        elif inside and re.match(r"\| D\d+ \|", line):
            c = [x.strip() for x in line.strip().strip("|").split(" | ")]
            rows.append(Row(c[0], tuple(t.strip() for t in c[1].split(",")), c[2], c[3], c[4] if len(c) > 4 else ""))
    return rows


def select(rows, tag=None, status=None):
    return [r for r in rows if (tag is None or tag in r.tags) and (status is None or r.status == status)]


def notes_ids(text):
    return re.findall(r"^## (D\d+) ", text, re.M)


def notes_section(text, id):
    m = re.search(rf"^## {re.escape(id)} .*?(?=^## D\d+ |\Z)", text, re.M | re.S)
    return m.group(0) if m else None


def main(argv=None, docs=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--tag", choices=sorted(TAGS))
    ap.add_argument("--status", choices=sorted(STATUSES))
    ap.add_argument("--notes", metavar="ID")
    a = ap.parse_args(argv)
    docs = Path(docs) if docs else Path(__file__).resolve().parents[2] / "docs" / "research"
    if a.notes:
        section = notes_section((docs / "deferred-notes.md").read_text(), a.notes)
        if section is None:
            print(f"no notes for {a.notes}", file=sys.stderr)
            return 1
        print(section.rstrip())
        return 0
    for r in select(parse_open((docs / "deferred.md").read_text()), a.tag, a.status):
        print(f"{r.id:4} {','.join(r.tags):14} {r.status:11} {r.item}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
