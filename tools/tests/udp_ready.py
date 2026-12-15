# SPDX-License-Identifier: GPL-3.0-or-later
"""Waiting for a daemon's UDP port. UDP has no connection: a datagram sent before the daemon has bound its port is lost, so a test that
sleeps a fixed time and sends once fails whenever the daemon starts slowly (a loaded machine). This waits for the bind itself."""
import socket
import time


def wait_until_bound(port, host="127.0.0.1", timeout=10.0):
    """Returns when something holds the UDP port (our own bind attempt fails); TimeoutError if nothing does within `timeout` seconds.
    Works for a daemon that never replies, which a probe datagram would not."""
    end = time.monotonic() + timeout
    while True:
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            s.bind((host, port))
        except OSError:
            return
        finally:
            s.close()
        if time.monotonic() >= end:
            raise TimeoutError(f"nothing bound UDP {host}:{port} within {timeout} s")
        time.sleep(0.02)
