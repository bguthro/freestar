#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Posts the journal to a VictoriaLogs server on the LAN, so a crash or a reboot cannot take the evidence with the unit.

The server's address is the one line in /home/pi/freestar/logship.url (http://host:port); the unit does not start without that file, and the
address is never in the repo. Everything in the journal is sent as it is (the owner's own server, no scrubbing). The place in the journal is
saved only after the server has taken a batch, so an outage or a restart loses nothing and sends nothing twice (a batch cut off mid-post may be
sent again, which VictoriaLogs shows as a duplicate line). Python standard library only: the unit has no curl."""
import json
import os
import queue
import subprocess
import sys
import threading
import time
import urllib.request

URL_FILE = os.environ.get("LOGSHIP_URL_FILE", "/home/pi/freestar/logship.url")
CURSOR_FILE = os.environ.get("LOGSHIP_CURSOR_FILE", "/home/pi/freestar/logship.cursor")
QUERY = "_stream_fields=app,unit&_msg_field=_msg&_time_field=_time"


def convert(e):
    """One journal entry (journalctl -o json) as a VictoriaLogs record, or None when it has no text."""
    msg = e.get("MESSAGE")
    if isinstance(msg, list):  # journald gives a message that is not UTF-8 as a list of bytes
        msg = bytes(msg).decode("utf-8", "replace")
    if not isinstance(msg, str) or not msg:
        return None
    return {
        "_time": str(int(e["__REALTIME_TIMESTAMP"]) * 1000),  # microseconds to nanoseconds
        "_msg": msg,
        "app": "freestar",
        "unit": e.get("_SYSTEMD_UNIT") or e.get("SYSLOG_IDENTIFIER") or "?",
        "priority": e.get("PRIORITY", "6"),
    }


def post(url, records):
    body = "\n".join(json.dumps(r) for r in records).encode()
    req = urllib.request.Request(f"{url}/insert/jsonline?{QUERY}", data=body, headers={"Content-Type": "application/stream+json"})
    urllib.request.urlopen(req, timeout=10).close()  # a non-2xx answer raises


def save(path, cursor):
    tmp = f"{path}.tmp"
    with open(tmp, "w") as f:
        f.write(cursor)
    os.replace(tmp, path)


def run(lines, url, cursor_path, batch=200, wait=2.0, retry=5.0, retry_max=60.0):
    """Posts what `lines` (a queue of journal JSON lines, None at the end) delivers: when `batch` records are waiting or `wait` seconds pass quietly.
    An unreachable server is a soft failure: the same lines go again, ever more slowly (up to `retry_max` s), and nothing else is held up."""
    records, cursor, saved = [], None, None

    def flush():
        nonlocal records, saved
        delay = retry
        while records:
            try:
                post(url, records)
                break
            except Exception as err:  # the server is down or refused: the same lines go again
                print(f"logship: {err}; trying again in {delay:g} s", file=sys.stderr, flush=True)
                time.sleep(delay)
                delay = min(delay * 2, retry_max)
        records = []
        if cursor and cursor != saved:
            try:
                save(cursor_path, cursor)
                saved = cursor
            except OSError as err:  # p5 full or read-only: keep shipping, a restart may then send some lines again
                print(f"logship: cannot save the place: {err}", file=sys.stderr, flush=True)

    while True:
        try:
            line = lines.get(timeout=wait)
        except queue.Empty:
            flush()
            continue
        if line is None:
            flush()
            return
        try:
            e = json.loads(line)
        except ValueError:
            continue
        cursor = e.get("__CURSOR", cursor)
        r = convert(e)
        if r:
            records.append(r)
        if len(records) >= batch:
            flush()


def journal_command(cursor_path):
    cmd = ["journalctl", "-o", "json", "-f", "-n", "all", "--no-pager"]
    try:
        cursor = open(cursor_path).read().strip()
    except OSError:
        cursor = ""
    return cmd + ([f"--after-cursor={cursor}"] if cursor else ["-b"])


def main():
    url = open(URL_FILE).read().strip().rstrip("/")
    proc = subprocess.Popen(journal_command(CURSOR_FILE), stdout=subprocess.PIPE, text=True, errors="replace")
    lines = queue.Queue(maxsize=1000)  # a full queue holds journalctl back: the journal keeps the rest

    def read():
        for line in proc.stdout:
            lines.put(line)
        lines.put(None)

    threading.Thread(target=read, daemon=True).start()
    run(lines, url, CURSOR_FILE)
    if proc.wait() != 0 and os.path.exists(CURSOR_FILE):
        os.remove(CURSOR_FILE)  # a saved place the journal no longer has would fail every start: begin at this boot
    sys.exit(1)  # journalctl -f never ends on its own: systemd starts it again


if __name__ == "__main__":
    main()
