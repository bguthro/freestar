# SPDX-License-Identifier: GPL-3.0-or-later
"""tests/udp_ready.py: wait until a daemon has bound its UDP port, instead of sleeping and hoping."""
import socket
import threading
import time

import pytest

from tests.udp_ready import wait_until_bound


def free_port():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def test_it_returns_once_something_binds_the_port_late():
    port, holder = free_port(), []

    def bind_later():
        time.sleep(0.4)
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.bind(("127.0.0.1", port))
        holder.append(s)

    t = threading.Thread(target=bind_later)
    t.start()
    t0 = time.monotonic()
    wait_until_bound(port, timeout=5.0)
    assert holder, "returned before the port was bound"
    assert 0.3 < time.monotonic() - t0 < 4.0
    t.join()
    holder[0].close()


def test_it_returns_at_once_when_already_bound():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 0))
    t0 = time.monotonic()
    wait_until_bound(s.getsockname()[1], timeout=5.0)
    assert time.monotonic() - t0 < 1.0
    s.close()


def test_it_raises_when_nothing_ever_binds_the_port():
    with pytest.raises(TimeoutError):
        wait_until_bound(free_port(), timeout=0.4)


def test_it_does_not_leave_the_port_taken_when_it_gives_up():
    port = free_port()
    with pytest.raises(TimeoutError):
        wait_until_bound(port, timeout=0.3)
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", port))  # still free for the real owner
    s.close()
