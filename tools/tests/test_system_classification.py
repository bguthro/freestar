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


EFFECT_PREFIXES = ("set_", "pi_set_", "pi_output_set", "clear_", "start_", "stop_", "reset_", "format_", "remote_",
                   "pi_station_", "update_", "eject_", "charge_", "trigger_", "factory_")
EFFECT_EXACT = {"play_sound", "pi_reboot", "pi_shutdown", "popen", "pi_encrypt", "cali_user_location", "verify_client"}


def has_effect(name, entry):
    """Setters, actions, power and refusals, whatever their disposition."""
    return (
        entry["disposition"] in ("write_through", "refuse")
        or entry["group"] == "power"
        or name in EFFECT_EXACT
        or (name.startswith(EFFECT_PREFIXES) and name not in ("pi_station_state", "pi_station_list"))
    )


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
            assert getter in methods, (name, getter)
            assert methods[getter]["disposition"] in ("stock", "answer"), (name, getter)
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
        if has_effect(name, e):
            assert e["probe"] is False, name


def test_guest_and_master_members_are_never_owned(methods):
    for name, e in methods.items():
        assert not NEVER_OWNED & set(e.get("owned_members", [])), name


def test_auto_power_off_is_not_owned(methods):
    # CheckActive reads it and starts the stock idle shutdown, so the stock imager consumes it (fix round 1 ruling)
    assert "auto_power_off" not in methods["set_setting"]["owned_members"]


ANSWER_SEMANTICS = {
    "test_connection": {"result": "server connected!"},
    "test": {"result": 0},
    "need_reboot": {"marker": "/tmp/zwo/mini_boot_updated"},
    "pi_get_time": {"member_order": ["year", "mon", "day", "hour", "min", "sec", "time_zone"], "timezone_file": "/etc/timezone"},
    "get_power_supply": {"error_code": 210},
}


def test_answer_entries_carry_exact_semantics(methods):
    for name, e in methods.items():
        if e["disposition"] == "answer":
            assert isinstance(e.get("semantics"), dict) and e["semantics"], name
            for k, v in ANSWER_SEMANTICS.get(name, {}).items():
                assert e["semantics"].get(k) == v, (name, k)
        else:
            assert "semantics" not in e, name
