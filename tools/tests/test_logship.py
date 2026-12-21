# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar-logship: the journal is posted to a VictoriaLogs server on the LAN, whose address lives in a file on p5 (never in the repo).
The script is run against a fake server; the unit shows when it starts."""
import importlib.util
import json
import queue
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

from test_stock_world import LIB, UNITS

spec = importlib.util.spec_from_file_location("logship", LIB / "logship.py")
logship = importlib.util.module_from_spec(spec)
spec.loader.exec_module(logship)


def entry(msg="hello", unit="freestar-front.service", cursor="c1", us="1797864965123456", prio="6"):
    return {"__CURSOR": cursor, "__REALTIME_TIMESTAMP": us, "_SYSTEMD_UNIT": unit, "MESSAGE": msg, "PRIORITY": prio}


class Server:
    """Records each POST; the first `fail` of them answer 503."""

    def __init__(self, fail=0):
        self.posts, self.fail = [], fail
        outer = self

        class H(BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers["Content-Length"])).decode()
                if outer.fail > 0:
                    outer.fail -= 1
                    self.send_response(503)
                else:
                    outer.posts.append((self.path, body.splitlines()))
                    self.send_response(200)
                self.end_headers()

            def log_message(self, *a):
                pass

        self.httpd = HTTPServer(("127.0.0.1", 0), H)
        self.url = f"http://127.0.0.1:{self.httpd.server_port}"
        threading.Thread(target=self.httpd.serve_forever, daemon=True).start()

    def close(self):
        self.httpd.shutdown()


def feed(*entries):
    q = queue.Queue()
    for e in entries:
        q.put(json.dumps(e))
    q.put(None)
    return q


def test_an_entry_becomes_a_record_with_its_unit_message_priority_and_a_nanosecond_time():
    r = logship.convert(entry())
    assert r == {"_time": "1797864965123456000", "_msg": "hello", "app": "freestar", "unit": "freestar-front.service", "priority": "6"}


def test_an_entry_with_no_unit_is_named_by_its_syslog_identifier_and_a_binary_message_is_decoded():
    e = {"__CURSOR": "c", "__REALTIME_TIMESTAMP": "1", "SYSLOG_IDENTIFIER": "kernel", "MESSAGE": [104, 105, 255]}
    r = logship.convert(e)
    assert r["unit"] == "kernel" and r["_msg"].startswith("hi")


def test_an_entry_with_no_message_is_skipped():
    assert logship.convert({"__CURSOR": "c", "__REALTIME_TIMESTAMP": "1", "_SYSTEMD_UNIT": "x"}) is None


def test_batches_are_posted_to_the_jsonline_endpoint_and_the_cursor_is_saved_after_each(tmp_path):
    s = Server()
    cur = tmp_path / "cursor"
    logship.run(feed(*[entry(f"m{i}", cursor=f"c{i}") for i in range(5)]), s.url, cur, batch=2, wait=0.05, retry=0.01)
    s.close()
    assert [len(b) for _, b in s.posts] == [2, 2, 1]
    path = s.posts[0][0]
    assert path.startswith("/insert/jsonline?") and "_stream_fields=app,unit" in path and "_msg_field=_msg" in path and "_time_field=_time" in path
    assert json.loads(s.posts[2][1][0])["_msg"] == "m4"
    assert cur.read_text() == "c4"


def test_a_failed_post_is_retried_with_the_same_lines_and_the_cursor_waits_for_it(tmp_path):
    s = Server(fail=2)
    cur = tmp_path / "cursor"
    logship.run(feed(entry("a", cursor="c1"), entry("b", cursor="c2")), s.url, cur, batch=10, wait=0.05, retry=0.01)
    s.close()
    assert len(s.posts) == 1 and [json.loads(x)["_msg"] for x in s.posts[0][1]] == ["a", "b"]
    assert cur.read_text() == "c2"


class Stop(Exception):
    pass


def test_an_unreachable_server_is_retried_ever_more_slowly_up_to_a_limit_and_never_raises(tmp_path, monkeypatch):
    delays = []

    def sleep(s):
        delays.append(s)
        if len(delays) == 6:
            raise Stop

    monkeypatch.setattr(logship.time, "sleep", sleep)
    cur = tmp_path / "cursor"
    try:
        # nothing listens on port 9: every post is refused at once
        logship.run(feed(entry("a", cursor="c1")), "http://127.0.0.1:9", cur, batch=10, wait=0.05, retry=1.0, retry_max=5.0)
    except Stop:
        pass
    assert delays == [1.0, 2.0, 4.0, 5.0, 5.0, 5.0]
    assert not cur.exists(), "nothing was taken, so the place is not moved"


def test_a_cursor_that_cannot_be_saved_does_not_stop_the_shipping(tmp_path):
    s = Server()
    logship.run(feed(entry("a", cursor="c1"), entry("b", cursor="c2")), s.url, tmp_path / "no-such-dir" / "cursor", batch=1, wait=0.05, retry=0.01)
    s.close()
    assert [len(b) for _, b in s.posts] == [1, 1]


def test_skipped_entries_still_move_the_cursor(tmp_path):
    s = Server()
    cur = tmp_path / "cursor"
    skipped = {"__CURSOR": "c9", "__REALTIME_TIMESTAMP": "1", "_SYSTEMD_UNIT": "x"}
    logship.run(feed(entry("a", cursor="c1"), skipped), s.url, cur, batch=10, wait=0.05, retry=0.01)
    s.close()
    assert cur.read_text() == "c9"


def test_the_command_resumes_after_the_saved_cursor_and_starts_at_this_boot_without_one(tmp_path):
    cur = tmp_path / "cursor"
    # -f alone shows only the last 10 entries, so the start of the boot would never be sent
    assert logship.journal_command(cur) == ["journalctl", "-o", "json", "-f", "-n", "all", "--no-pager", "-b"]
    cur.write_text("s=abc;i=1")
    assert logship.journal_command(cur)[-1] == "--after-cursor=s=abc;i=1"


def test_the_unit_waits_for_the_address_file_and_the_network_and_the_image_enables_it():
    s = (UNITS / "freestar-logship.service").read_text()
    assert "ConditionPathExists=/home/pi/freestar/logship.url" in s
    assert "ExecStart=/usr/lib/freestar/logship.py" in s
    assert "Restart=always" in s and "home-pi.mount" in s


def test_the_unit_can_never_hold_anything_else_up_and_cannot_crowd_the_imager():
    s = (UNITS / "freestar-logship.service").read_text()
    # no network dependency (the scope is often an access point with no server to reach), and nothing is ordered after it
    assert "network-online" not in s and "\nRequires=network" not in s and "\nBefore=" not in s
    assert "Nice=" in s and "MemoryMax=" in s and "IOSchedulingClass=idle" in s
    for other in UNITS.glob("*.service"):
        if other.name == "freestar-logship.service":
            continue
        assert "logship" not in other.read_text(), f"{other.name} must not depend on the log shipper"
    assert "freestar-logship.service" in (UNITS.parent.parent.parent.parent / "build.sh").read_text()
