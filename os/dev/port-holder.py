#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Throwaway probe, not a product: hold ports and log what touches them.

    port-holder.py LOG tcp:4030 tcp:4040 udp:4720 ...

Binds every listed port on 0.0.0.0 and writes one line per connection or datagram
(time, peer, the first 64 bytes as hex) to LOG. Accepted TCP connections are closed at
once, so a client that insists on the port sees it held but unhelpful. Written to find out
whether the stock guider and imager survive losing a port (docs/superpowers/plans/
2026-12-07-port-carving-probe.md). It answers nothing and parses nothing."""
import selectors
import socket
import sys
import time

log = open(sys.argv[1], "a", buffering=1)
sel = selectors.DefaultSelector()


def say(*a):
    print(time.strftime("%H:%M:%S"), *a, file=log)


for spec in sys.argv[2:]:
    kind, port = spec.split(":")
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM if kind == "tcp" else socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("0.0.0.0", int(port)))
    if kind == "tcp":
        s.listen(8)
    sel.register(s, selectors.EVENT_READ, (kind, int(port)))
    say("holding", spec)

while True:
    for key, _ in sel.select():
        kind, port = key.data
        if kind == "tcp":
            c, peer = key.fileobj.accept()
            say("tcp", port, "from", peer[0], peer[1])
            c.close()
        else:
            data, peer = key.fileobj.recvfrom(2048)
            say("udp", port, "from", peer[0], peer[1], data[:64].hex())
