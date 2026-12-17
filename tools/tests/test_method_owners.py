"""The method owners table: who answers each method the app can send, and that no method has two owners."""
import json
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
ROUTES = ROOT / "daemons/front/stack-routes.json"
CLASSIFICATION = ROOT / "daemons/system/classification.json"
SPEC = Path.home() / "Development/seestar-spec"


def owners():
    stack_view = json.loads(ROUTES.read_text())["routes"]
    methods = json.loads(CLASSIFICATION.read_text())["methods"]
    system = {m for m, v in methods.items() if v["disposition"] in ("answer", "write_through")}
    refuse = {m for m, v in methods.items() if v["disposition"] == "refuse"}
    return set(stack_view), system, refuse


# `set_setting` is split by its parameters: the front sends it to the view service only when it carries a single view setting
# (`VIEW_SETTINGS` in daemons/front/src/route.rs) and otherwise lets the system daemon or stock have it, so it is in both lists on purpose.
SPLIT = {"set_setting"}


def test_no_method_is_in_two_owner_lists():
    stack, system, refuse = owners()
    assert not (stack & system) - SPLIT, sorted(stack & system)
    assert not stack & refuse, sorted(stack & refuse)
    assert not system & refuse, sorted(system & refuse)


@pytest.mark.skipif(not (SPEC / "catalog").is_dir(), reason="the seestar-spec catalog is not on this machine")
def test_the_generated_table_matches_the_script(tmp_path):
    out = tmp_path / "m.md"
    subprocess.run([sys.executable, str(ROOT / "tools/research/method_owners.py"), "--spec", str(SPEC), "--out", str(out)], check=True)
    assert out.read_text() == (ROOT / "docs/research/method-owners.md").read_text()
