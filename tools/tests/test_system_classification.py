"""The stage 1 classification (daemons/system/classification.json): the contract the front, freestar-system and the parity
harness build against. Spec: docs/superpowers/specs/2026-12-10-system-methods-design.md."""
import json
import re
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
CLASSIFICATION = REPO / "daemons" / "system" / "classification.json"
SURFACE = REPO / "docs" / "validation" / "imager-request-surface.md"

DISPOSITIONS = {"answer", "write_through", "refuse", "stock", "front"}
GROUPS = {"time", "info", "power", "settings", "location", "system", "network", "factory"}
NETWORK_EXACT = {"pi_set_ap", "pi_set_5g", "set_wifi_country", "check_internet", "pi_encrypt"}
NETWORK_PREFIXES = ("pi_station_", "pi_get_ap", "remote_")
REFUSED = {
    "format_emmc",
    "factory_test_control",
    "get_factory_test_state",
    "popen",
    "trigger_test_crash",
    "reset_factory_focal_pos",
    "start_demonstrate",
    "stop_demonstrate",
}
FRONT = {"get_verify_str", "verify_client"}
NEVER_OWNED = {"guest_mode", "master_cli", "cli_name", "cli_uuid"}


@pytest.fixture(scope="module")
def doc():
    return json.loads(CLASSIFICATION.read_text())


@pytest.fixture(scope="module")
def methods(doc):
    return doc["methods"]


def surface_names(subsystems):
    """Method names in the request-surface table rows whose subsystem column is one of `subsystems`."""
    names = set()
    for line in SURFACE.read_text().splitlines():
        m = re.match(r"^\| ([a-z0-9_]+) \| ([^|]+?) \|", line)
        if m and m.group(2) in subsystems:
            names.add(m.group(1))
    return names


def is_network(name):
    return name in NETWORK_EXACT or name.startswith(NETWORK_PREFIXES)


def has_effect(entry):
    return entry["disposition"] in ("write_through", "refuse") or entry["group"] == "power"


def test_version_is_1(doc):
    assert doc["version"] == 1


def test_surface_tables_are_parsed():
    # guards the parser: the two tables hold 69 and 3 names
    assert len(surface_names({"network, power and system"})) == 69
    assert len(surface_names({"time and location"})) == 3


def test_every_in_scope_method_is_classified(methods):
    missing = surface_names({"network, power and system", "time and location"}) - set(methods)
    assert not missing, sorted(missing)


def test_entries_have_a_known_group_and_disposition(methods):
    for name, e in methods.items():
        assert e["group"] in GROUPS, name
        assert e["disposition"] in DISPOSITIONS, name
        assert isinstance(e["root"], bool), name
        assert isinstance(e["probe"], bool), name
        assert isinstance(e["events"], list), name
        assert set(e["reply"]) >= {"result", "codes", "errors"}, name
        assert 0 in e["reply"]["codes"] or e["disposition"] == "refuse" or name == "get_power_supply", name
        for code in e["reply"]["codes"]:
            if code != 0:
                assert str(code) in e["reply"]["errors"], (name, code)


def test_network_group_stays_stock(methods):
    network = [n for n in methods if is_network(n)]
    assert {"pi_station_scan", "pi_get_ap", "remote_join", "pi_set_ap", "pi_encrypt"} <= set(network)
    for name in network:
        assert methods[name]["disposition"] == "stock", name
        assert methods[name]["group"] == "network", name


def test_destructive_and_factory_methods_are_refused(methods):
    for name in REFUSED:
        assert methods[name]["disposition"] == "refuse", name


def test_refusals_use_the_stock_error_shape(methods):
    for name, e in methods.items():
        if e["disposition"] == "refuse":
            assert e["reply"]["result"] is None, name
            assert e["reply"]["codes"] and 0 not in e["reply"]["codes"], name


def test_handshake_methods_belong_to_the_front(methods):
    for name in FRONT:
        assert methods[name]["disposition"] == "front", name


def test_stock_and_refuse_entries_give_a_reason(methods):
    for name, e in methods.items():
        if e["disposition"] in ("stock", "refuse"):
            assert isinstance(e.get("reason"), str) and e["reason"].strip(), name


def test_owned_members_only_on_write_through(methods):
    for name, e in methods.items():
        if e["disposition"] == "write_through":
            assert isinstance(e.get("owned_members"), list), name
        else:
            assert "owned_members" not in e, name


def test_write_through_names_a_stock_seed_getter(methods):
    for name, e in methods.items():
        if e["disposition"] == "write_through":
            getter = e.get("seed_getter")
            assert isinstance(getter, str) and getter, name
            assert methods.get(getter, {}).get("disposition") in (None, "stock", "answer"), (name, getter)
        else:
            assert "seed_getter" not in e, name


def test_power_entries_record_a_pre_action(methods):
    power = [n for n, e in methods.items() if e["group"] == "power"]
    assert {"pi_reboot", "pi_shutdown"} <= set(power)
    for name in power:
        assert "pre_action" in methods[name], name
        assert methods[name]["pre_action"] is None or isinstance(methods[name]["pre_action"], str), name


def test_nothing_with_an_effect_is_probed(methods):
    for name, e in methods.items():
        if has_effect(e):
            assert e["probe"] is False, name


def test_guest_and_master_members_are_never_owned(methods):
    for name, e in methods.items():
        assert not NEVER_OWNED & set(e.get("owned_members", [])), name
