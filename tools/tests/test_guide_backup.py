# SPDX-License-Identifier: GPL-3.0-or-later
"""docs/guides/backup.md is followed literally by testers and their agents, so
its commands must match the tools, and its sections must stay in order."""
import contextlib
import io
import re
from pathlib import Path

import pytest

from freestar_recovery.cli import backup_main, restore_main

GUIDE = Path(__file__).resolve().parents[2] / "docs" / "guides" / "backup.md"


def _options(main):
    out = io.StringIO()
    with contextlib.redirect_stdout(out), pytest.raises(SystemExit):
        main(["--help"])
    return set(re.findall(r"--[a-z][a-z0-9-]*", out.getvalue()))


def _commands(tool):
    text = GUIDE.read_text()
    blocks = re.findall(r"```[a-z]*\n(.*?)```", text, re.S)
    cmds = []
    for b in blocks:
        for line in b.replace("\\\n", " ").splitlines():
            line = line.strip()
            if line.startswith(tool + " "):
                cmds.append(line)
    return cmds


def test_guide_flags_exist():
    known = {"freestar-backup": _options(backup_main), "freestar-restore": _options(restore_main)}
    seen = 0
    for tool, opts in known.items():
        for cmd in _commands(tool):
            for flag in re.findall(r"(?<!\S)(--[a-z][a-z0-9-]*)", cmd):
                assert flag in opts, f"{flag} in `{cmd}` is not an option of {tool}"
                seen += 1
    assert seen >= 5  # the guide really does give commands


def test_guide_never_tells_you_to_restore():
    assert _commands("freestar-restore") == []


def test_guide_has_every_section():
    text = GUIDE.read_text()
    heads = [h.lower() for h in re.findall(r"^## (.+)$", text, re.M)]
    # Two independent backups (owner, 2026-12-04): SSH first (hashed on the
    # scope too, writes the marker), then USB/Maskrom (nothing mounted), then
    # both archived to a second place.
    want = ["before you start", "ssh access", "install", "loader", "take the ssh backup",
            "check", "usb backup", "second copy", "marker", "ai agents"]
    pos = []
    for w in want:
        idx = next((i for i, h in enumerate(heads) if w in h), None)
        assert idx is not None, f"no section heading containing {w!r}"
        pos.append(idx)
    assert pos == sorted(pos), "sections out of order"


def test_every_step_says_what_you_should_see():
    text = GUIDE.read_text()
    steps = re.split(r"^## ", text, flags=re.M)[1:]
    for s in steps:
        title = s.splitlines()[0]
        if re.sub(r"^\d+\.\s*", "", title).lower().startswith(("before you start", "for ai agents")):
            continue
        assert "You should see" in s, f"step {title!r} has no 'You should see'"
        assert "If not" in s, f"step {title!r} has no 'If not'"


def test_guide_has_no_home_paths():
    text = GUIDE.read_text()
    assert "/Users/" not in text
    assert not re.search(r"/home/(?!pi\b)[a-z]", text)


def test_usb_backup_is_kept():
    text = GUIDE.read_text()
    assert "~/freestar-usb-backup" in text
    assert "rm -rf ~/freestar-usb" not in text
    assert "usb-check" not in text
    # the second copy archives both backups
    second = re.split(r"^## ", text, flags=re.M)
    sec = next(s for s in second if "second copy" in s.splitlines()[0].lower())
    assert "freestar-backup" in sec and "freestar-usb-backup" in sec


def test_checksum_file_uses_a_relative_name():
    # Final review: `shasum … ~/x > x.sha256` stores an absolute path, so the
    # check fails on the other machine (or silently re-checks the original).
    for line in GUIDE.read_text().splitlines():
        if ("shasum" in line or "sha256sum" in line) and ">" in line:
            assert "~/" not in line.split(">")[0], line


def test_agents_only_type_safe_rkdeveloptool_commands():
    # Final review: `ul`/`wl` "with the loader" would write flash. The only
    # rkdeveloptool commands the guide has anyone type are ld, rd and -v.
    text = GUIDE.read_text()
    for b in re.findall(r"```[a-z]*\n(.*?)```", text, re.S):
        for line in b.splitlines():
            line = line.strip()
            if line.startswith("rkdeveloptool "):
                assert line.split()[1] in {"ld", "rd", "-v"}, line
    agents = text.split("For AI agents")[-1]
    for sub in ("wl", "wlx", "ul", "ef", "db", "rd 3"):
        assert f"`{sub}`" in agents or f"`rkdeveloptool {sub}`" in agents, sub
    assert "`ld`, `rd` and `-v`" in agents
