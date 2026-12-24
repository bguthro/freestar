# SPDX-License-Identifier: GPL-3.0-or-later
"""The system parity harness (tools/research/system_parity.py): the pure shape comparison, then the whole flow against
two in-process fakes, the stock imager over a plain line and Freestar with --freestar-plain (the signed handshake is
exercised on the unit)."""
import json
import socket
import threading
from pathlib import Path

import pytest

from research import system_parity as sp

REPO = Path(__file__).resolve().parent.parent.parent
CLASSIFICATION = REPO / "daemons" / "system" / "classification.json"


def reply(method, result=None, code=0, id=1, ts="1234.5", error=None):
    r = {"jsonrpc": "2.0", "Timestamp": ts, "method": method}
    if error is not None:
        r["error"] = error
    else:
        r["result"] = result
    r["code"] = code
    r["id"] = id
    return r


# --- compare ---------------------------------------------------------------------------------------------------------

def test_identical_replies_match():
    a = reply("pi_get_time", {"year": 2026, "mon": 12, "time_zone": "UTC\n"})
    assert sp.compare(a, dict(a)) == []


def test_scalar_results_compare_by_value_without_printing_it():
    a = reply("get_device_name", {"name": "ALPHA-ONE", "n": 3, "f": 1.5, "ok": True, "z": None})
    b = reply("get_device_name", {"name": "BRAVO-TWO", "n": 4, "f": 2.5, "ok": False, "z": None})
    assert sp.compare(a, b) == ["result.name: value differs", "result.n: value differs", "result.f: value differs",
                                "result.ok: value differs"]
    assert sp.compare(reply("x", 5), reply("x", 6)) == ["result: value differs"]


def test_error_text_compares_by_value_without_printing_it():
    a = reply("popen", error="not supported", code=210)
    b = reply("popen", error="NOT-SUPPORTED-X", code=210)
    out = sp.compare(a, b)
    assert out == ["error: value differs"]
    assert "not supported" not in " ".join(out) and "NOT-SUPPORTED-X" not in " ".join(out)


def test_pi_get_time_date_and_zone_compare_by_value():
    base = {"year": 2026, "mon": 12, "day": 10, "hour": 21, "min": 3, "sec": 7, "time_zone": "UTC\n"}
    for k, v in (("year", 1999), ("mon", 1), ("day", 11), ("time_zone", "Europe/Paris\n")):
        other = dict(base, **{k: v})
        assert sp.compare(reply("pi_get_time", base), reply("pi_get_time", other)) == [f"result.{k}: value differs"], k


def test_pi_get_time_clock_may_move_between_the_calls_but_keeps_its_type():
    base = {"year": 2026, "mon": 12, "day": 10, "hour": 21, "min": 59, "sec": 59, "time_zone": "UTC\n"}
    moved = dict(base, hour=22, min=0, sec=0)
    assert sp.compare(reply("pi_get_time", base), reply("pi_get_time", moved)) == []
    assert sp.compare(reply("pi_get_time", base), reply("pi_get_time", dict(base, sec="0"))) == [
        "result.sec: integer vs string"]
    # only pi_get_time gets the allowance
    assert sp.compare(reply("other", base), reply("other", moved)) == [
        "result.hour: value differs", "result.min: value differs", "result.sec: value differs"]


def test_code_compares_type_first():
    assert sp.compare(reply("test", 0, code=0), reply("test", 0, code=False)) == ["code: integer vs boolean"]
    assert sp.compare(reply("test", 0, code=0), reply("test", 0, code=0.0)) == ["code: integer vs number"]
    assert sp.compare(reply("test", 0, code=1.5), reply("test", 0, code=2.5)) == ["code: value differs"]
    assert sp.compare(reply("test", 0, code=0), reply("test", 0, code=0)) == []


def test_timestamp_values_that_differ_still_match():
    assert sp.compare(reply("test", 0, ts="1.0"), reply("test", 0, ts="999.9")) == []


def test_timestamp_presence_is_ignored():
    b = reply("test", 0)
    del b["Timestamp"]
    assert sp.compare(reply("test", 0), b) == []


def test_missing_member_gives_its_path():
    a = reply("pi_get_time", {"year": 2026, "time_zone": "UTC"})
    b = reply("pi_get_time", {"year": 2026})
    assert sp.compare(a, b) == ["result.time_zone: string vs missing"]


def test_extra_member_gives_its_path():
    a = reply("pi_get_time", {"year": 2026})
    b = reply("pi_get_time", {"year": 2026, "time_zone": "UTC"})
    assert sp.compare(a, b) == ["result.time_zone: missing vs string"]


def test_reordered_member_gives_a_diff():
    a = reply("pi_get_time", {"year": 2026, "mon": 12})
    b = reply("pi_get_time", {"mon": 12, "year": 2026})
    assert sp.compare(a, b) == ["result: order year,mon vs mon,year"]


def test_reordered_top_level_member_gives_a_diff():
    a = reply("test", 0)
    b = {"jsonrpc": "2.0", "Timestamp": "1", "method": "test", "result": 0, "id": 1, "code": 0}
    assert sp.compare(a, b) == ["(top): order jsonrpc,method,result,code,id vs jsonrpc,method,result,id,code"]


def test_type_change_gives_its_path():
    a = reply("pi_get_time", {"year": 2026})
    b = reply("pi_get_time", {"year": "2026"})
    assert sp.compare(a, b) == ["result.year: integer vs string"]


def test_bool_is_not_an_integer():
    assert sp.compare(reply("need_reboot", False), reply("need_reboot", 0)) == ["result: boolean vs integer"]


def test_different_code_gives_the_codes():
    a = reply("get_power_supply", error="not supported", code=210)
    b = reply("get_power_supply", error="not supported", code=0)
    assert sp.compare(a, b) == ["code: 210 vs 0"]


def test_result_versus_error_reports_both_members():
    a = reply("get_power_supply", error="not supported", code=210)
    b = reply("get_power_supply", result=None, code=210)
    out = sp.compare(a, b)
    assert "error: string vs missing" in out
    assert "result: missing vs null" in out


def test_method_and_id_compare_by_value_without_printing_it():
    out = sp.compare(reply("test", 0, id=7), reply("tset", 0, id=8))
    assert out == ["method: value differs", "id: value differs"]


def test_arrays_compare_by_element():
    assert sp.compare(reply("x", [1, "a"]), reply("x", [1, "a"])) == []
    assert sp.compare(reply("x", [1, "a"]), reply("x", [2, "b"])) == ["result[0]: value differs", "result[1]: value differs"]
    assert sp.compare(reply("x", [1, "a"]), reply("x", [1, 2])) == ["result[1]: string vs integer"]
    assert sp.compare(reply("x", [1]), reply("x", [1, 2])) == ["result[1]: missing vs integer"]


def test_compare_never_returns_a_value():
    a = reply("pi_get_time", {"ssid": "HOMENET-ALPHA", "lat": 51.4791, "n": [{"psk": "hunter2zz"}]}, id=4242)
    b = reply("pi_get_time", {"lat": "51.4791x", "ssid": 17, "n": [{"psk": 3}], "x": "LEAKYVAL"}, id=4343)
    out = " ".join(sp.compare(a, b))
    for value in ("HOMENET-ALPHA", "51.4791", "hunter2zz", "LEAKYVAL", "4242", "4343"):
        assert value not in out


def test_value_diffs_never_return_a_value():
    a = reply("get_x", {"ssid": "HOMENET-ALPHA", "lat": 51.4791, "n": [{"psk": "hunter2zz"}]}, id=4242, error=None)
    b = reply("get_x", {"ssid": "HOMENET-BRAVO", "lat": 51.4792, "n": [{"psk": "hunter3zz"}]}, id=4343)
    out = sp.compare(a, b)
    assert len(out) == 4, out
    text = " ".join(out)
    for value in ("HOMENET", "51.479", "hunter", "4242", "4343"):
        assert value not in text


# --- the probe set ---------------------------------------------------------------------------------------------------

def test_probe_methods_come_from_the_classification():
    want = sorted(k for k, v in json.loads(CLASSIFICATION.read_text())["methods"].items() if v.get("probe"))
    assert sp.probe_methods(CLASSIFICATION) == want
    assert "test_connection" in want


def test_wrong_classification_version_is_refused(tmp_path):
    p = tmp_path / "c.json"
    p.write_text(json.dumps({"version": 2, "methods": {"test": {"probe": True}}}))
    with pytest.raises(SystemExit):
        sp.probe_methods(p)


# --- the whole flow with two fakes -----------------------------------------------------------------------------------

class Fake:
    """A line server. `answers` maps a method to a reply dict (its id is replaced by the request's), a raw line (str) sent
    as is, or None for no reply. `greeting` lines go out on connect; `before` lines go out before every reply."""

    def __init__(self, answers, greeting=(), before=()):
        self.answers = answers
        self.greeting = list(greeting)
        self.before = list(before)
        self.requests = []
        self.listener = socket.socket()
        self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen()
        self.port = self.listener.getsockname()[1]
        self.conns = []
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                c, _ = self.listener.accept()
            except OSError:
                return
            self.conns.append(c)
            threading.Thread(target=self._serve, args=(c,), daemon=True).start()

    def _send(self, c, line):
        c.sendall(line.encode() + b"\r\n")

    def _serve(self, c):
        try:
            for line in self.greeting:
                self._send(c, line)
            for raw in c.makefile("rb"):
                assert raw.endswith(b"\r\n")
                req = json.loads(raw)
                self.requests.append(req)
                ans = self.answers.get(req["method"])
                for b in self.before:
                    self._send(c, b)
                if ans is None:
                    continue
                if isinstance(ans, str):
                    self._send(c, ans)
                    continue
                r = dict(ans)
                r["id"] = req["id"]
                self._send(c, json.dumps(r))
        except (OSError, ValueError):
            pass

    def close(self):
        try:
            self.listener.shutdown(socket.SHUT_RDWR)  # on Linux, close alone leaves the thread in accept() serving
        except OSError:
            pass  # macOS refuses this on a listening socket, where close is enough
        self.listener.close()
        for c in self.conns:
            c.close()


def stock_answers():
    return {
        "test_connection": reply("test_connection", "server connected!"),
        "test": reply("test", 0),
        "pi_get_time": reply("pi_get_time", {"year": 2026, "mon": 12, "day": 10, "hour": 21, "min": 3, "sec": 7,
                                             "time_zone": "Europe/London\n"}),
        "need_reboot": reply("need_reboot", False),
        "get_power_supply": reply("get_power_supply", error="not supported", code=210),
    }


VERSION_GREETING = json.dumps({"Event": "Version", "Timestamp": "1.0", "server": "SECRETVERSION-9"})
PI_STATUS = json.dumps({"Event": "PiStatus", "Timestamp": "2.0", "temp": 42.125, "ssid": "EVENTSSID-77"})


@pytest.fixture
def fakes():
    made = []

    def make(stock, freestar, **kw):
        s = Fake(stock, greeting=[VERSION_GREETING], before=[PI_STATUS])
        f = Fake(freestar, **kw)
        made.extend([s, f])
        return s, f

    yield make
    for f in made:
        f.close()


def run(capsys, stock, freestar, *extra):
    rc = sp.main(["--host", "127.0.0.1", "--stock-port", str(stock.port), "--freestar-port", str(freestar.port),
                  "--freestar-plain", "--timeout", "1", *extra])
    out = capsys.readouterr()
    return rc, out.out, out.err


def test_identical_servers_match_every_probe_method(fakes, capsys):
    s, f = fakes(stock_answers(), stock_answers())
    rc, out, err = run(capsys, s, f)
    lines = out.splitlines()
    assert lines == [f"{m}: match" for m in sp.probe_methods(CLASSIFICATION)]
    assert rc == 0
    # the same request went to both sides, one per probe method, as a stock line
    assert sorted(r["method"] for r in s.requests) == sorted(r["method"] for r in f.requests) == sp.probe_methods(
        CLASSIFICATION)


def test_timestamps_that_differ_match_end_to_end(fakes, capsys):
    other = {m: dict(r, Timestamp="77777.7") for m, r in stock_answers().items()}
    s, f = fakes(stock_answers(), other)
    rc, out, _ = run(capsys, s, f)
    assert rc == 0
    assert all(line.endswith(": match") for line in out.splitlines())


def test_each_kind_of_difference_is_a_diff_line_and_fails(fakes, capsys):
    fr = stock_answers()
    t = dict(fr["pi_get_time"])
    t["result"] = {k: v for k, v in t["result"].items() if k != "time_zone"}  # missing member
    fr["pi_get_time"] = t
    fr["test_connection"] = {"jsonrpc": "2.0", "Timestamp": "1", "method": "test_connection",
                             "result": "server connected!", "id": 0, "code": 0}  # reordered
    fr["need_reboot"] = reply("need_reboot", "no")  # type change
    fr["get_power_supply"] = reply("get_power_supply", error="not supported", code=0)  # code
    s, f = fakes(stock_answers(), fr)
    rc, out, _ = run(capsys, s, f)
    lines = dict(line.split(": ", 1) for line in out.splitlines())
    assert lines["test"] == "match"
    assert lines["pi_get_time"] == "diff result.time_zone: string vs missing"
    assert lines["test_connection"] == "diff (top): order jsonrpc,method,result,code,id vs jsonrpc,method,result,id,code"
    assert lines["need_reboot"] == "diff result: boolean vs string"
    assert lines["get_power_supply"] == "diff code: 210 vs 0"
    assert rc != 0


def test_one_line_per_method_even_with_several_diffs(fakes, capsys):
    fr = stock_answers()
    fr["pi_get_time"] = reply("pi_get_time", {"year": "x", "mon": "y"}, code=207)
    s, f = fakes(stock_answers(), fr)
    rc, out, _ = run(capsys, s, f)
    mine = [line for line in out.splitlines() if line.startswith("pi_get_time:")]
    assert len(mine) == 1
    assert "code: 0 vs 207" in mine[0] and "result.year: integer vs string" in mine[0]
    assert rc != 0


def test_no_reply_is_reported_and_fails_without_hanging(fakes, capsys):
    fr = stock_answers()
    fr["test"] = None
    s, f = fakes(stock_answers(), fr)
    rc, out, _ = run(capsys, s, f)
    assert "test: error freestar: no reply" in out.splitlines()
    assert rc != 0


def test_unreachable_side_fails_cleanly(fakes, capsys):
    s, f = fakes(stock_answers(), stock_answers())
    f.close()
    rc, out, err = run(capsys, s, f)
    assert rc != 0
    assert "freestar" in (out + err)


SECRETS = ("HOMENET-ALPHA", "51.4791", "-0.0015", "hunter2zz", "Europe/London", "SECRETVERSION-9", "EVENTSSID-77",
           "42.125", "GARBAGE-SECRET", "server connected!", "not supported", "DEADBEEFTZ")


def test_no_output_line_contains_a_value_from_either_body(fakes, capsys):
    st = stock_answers()
    st["pi_get_time"] = reply("pi_get_time", {"year": 2026, "lat": 51.4791, "lon": -0.0015, "ssid": "HOMENET-ALPHA",
                                              "time_zone": "Europe/London\n"})
    fr = stock_answers()
    fr["pi_get_time"] = reply("pi_get_time", {"lat": "51.4791", "ssid": ["hunter2zz"], "time_zone": "DEADBEEFTZ"},
                              code=207)
    fr["test"] = "not json at all GARBAGE-SECRET {"
    fr["need_reboot"] = reply("need_reboot", "HOMENET-ALPHA")
    s, f = fakes(st, fr, greeting=[VERSION_GREETING], before=[PI_STATUS, "GARBAGE-SECRET line"])
    rc, out, err = run(capsys, s, f)
    assert rc != 0
    assert out.splitlines(), "expected one line per method"
    for value in SECRETS:
        assert value not in out, value
        assert value not in err, value


def test_help_documents_the_tunnel_and_the_false_pass(capsys):
    with pytest.raises(SystemExit) as e:
        sp.main(["--help"])
    assert e.value.code == 0
    text = capsys.readouterr().out
    assert "ssh -L 14700:127.0.0.1:4700" in text
    assert "to_stock" in text and "freestar-system" in text


def test_key_is_required_without_freestar_plain(capsys):
    with pytest.raises(SystemExit) as e:
        sp.main(["--host", "127.0.0.1", "--stock-port", "1"])
    assert e.value.code != 0
