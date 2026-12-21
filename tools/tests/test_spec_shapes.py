# SPDX-License-Identifier: GPL-3.0-or-later
"""validation/spec_shapes.py: the checker flags what it should (needs the seestar-spec checkout; the literal reader does not)."""
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "validation"))
import spec_shapes as S  # noqa: E402

needs_spec = pytest.mark.skipif(not S.spec_available(), reason="no seestar-spec checkout (SEESTAR_SPEC)")
GOOD = {"jsonrpc": "2.0", "Timestamp": "1.0", "method": "test_connection", "result": "server connected!", "code": 0, "id": 1}


def check(reply, method="test_connection"):
    rep = S.Report()
    S.check_reply(rep, "control", method, reply)
    return rep.rows[0]


def test_literal_keys_reads_top_level_keys_only():
    src = 'x(json!({"Event": "View", "state": "working", "Stack": {"state": "a", "inner": 1}, "route": ["V", {"deep": 2}]}));'
    assert list(S.literal_keys(src)) == [("View", ["Event", "state", "Stack", "route"])]


@needs_spec
def test_a_good_reply_passes_clean():
    assert check(GOOD)[3:] == ([], [])


@needs_spec
def test_a_wrong_type_is_flagged():
    assert check({**GOOD, "result": 5})[3]


@needs_spec
def test_a_key_the_spec_does_not_name_is_noted():
    assert any("bogus" in n for n in check({**GOOD, "bogus": 1})[4])


@needs_spec
def test_an_error_code_the_spec_does_not_list_is_flagged():
    bad = {"jsonrpc": "2.0", "Timestamp": "1.0", "method": "test_connection", "error": "x", "code": 999, "id": 1}
    assert any("999" in p for p in check(bad)[3])


@needs_spec
def test_a_method_with_no_card_is_noted_not_failed():
    row = check({**GOOD, "method": "iscope_stop_stack"}, "iscope_stop_stack")
    assert (row[3], row[4]) == ([], ["no spec entry for this method"])


@needs_spec
def test_the_guider_list_never_names_a_method_that_returns_the_site():
    assert not S.SITE_METHODS & set(S.guider_methods())
