#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""The app's "Interface mode": the USB-C port as a device ("file") or as a host for an Ethernet adapter ("net").

In "net" the port is a host, and the charger chip powers it from the battery only while an adapter is there: an empty port is
powered for PROBE seconds every RETRY, and never while outside power is on it (the chip cannot charge while it powers the port).
Design: docs/superpowers/specs/2027-01-01-usb-host-role-design.md. Evidence: docs/validation/usb-ethernet.md.
"""
import fcntl
import glob
import json
import mmap
import os
import signal
import socket
import struct
import sys
import tempfile
import time

PROBE, RETRY = 5, 30
STORE = "/home/pi/freestar/typec_mode"
SOCKET = "/run/freestar-usbnet/control.sock"


class Hardware:
    """The unit: dwc3's role file, the PHY's ID pull-up (GRF) and the bq25890 charger on i2c-0."""

    def role(self, role):
        with open("/sys/kernel/debug/ffd00000.dwc3/mode", "w") as f:
            f.write(role)

    def idpullup(self, on):
        # GRF 0xfe010230 bit 11, write mask in bit 27. The PHY driver leaves it on, and the port then reads as a device.
        with open("/dev/mem", "r+b", buffering=0) as f, mmap.mmap(f.fileno(), 0x1000, offset=0xFE010000) as m:
            m[0x230:0x234] = struct.pack("<I", 0x08000000 | (0x800 if on else 0))

    def _register(self, reg, value=None):
        fd = os.open("/dev/i2c-0", os.O_RDWR)
        try:
            fcntl.ioctl(fd, 0x0706, 0x6A)  # I2C_SLAVE_FORCE: the kernel charger driver owns the address
            if value is None:
                os.write(fd, bytes([reg]))
                return os.read(fd, 1)[0]
            os.write(fd, bytes([reg, value]))
        finally:
            os.close(fd)

    def boost(self, on):
        old = self._register(0x03)
        new = old | 0x20 if on else old & ~0x20  # OTG_CONFIG: 5 V out of the port
        if new != old:
            self._register(0x03, new)

    def external_power(self):
        return self._register(0x0B) >> 5 not in (0, 7)  # VBUS_STAT: 0 none, 7 our own boost

    def boost_fault(self):
        return bool(self._register(0x0C) & 0x40)

    def device(self):
        return any(":" not in p for p in glob.glob("/sys/bus/usb/devices/[0-9]*-[0-9]*"))


class Switch:
    def __init__(self, hw, store):
        self.hw, self.store = hw, store
        self.mode, self.powered, self.seen, self.next_try = "file", False, None, 0
        try:
            with open(store) as f:
                stored = f.read().strip()
        except OSError:
            stored = "file"
        if stored == "net":  # "file" at boot is the port as the kernel left it: touch nothing
            self._apply("net")

    def _apply(self, mode):
        if mode == "net":
            self.hw.idpullup(False)
            self.hw.role("host")
        else:
            self._power(False)
            self.hw.role("device")
            self.hw.idpullup(True)
        self.mode, self.next_try = mode, 0

    def set(self, mode):
        self._apply(mode)
        fd, tmp = tempfile.mkstemp(dir=os.path.dirname(self.store))
        os.write(fd, mode.encode())
        os.fsync(fd)
        os.close(fd)
        os.replace(tmp, self.store)

    def _power(self, on):
        self.hw.boost(on)
        self.powered, self.seen = on, None

    def tick(self, now):
        if self.mode != "net":
            return
        self.hw.idpullup(False)
        if not self.powered:
            if now >= self.next_try and not self.hw.external_power():
                self._power(True)
                self.seen = now
            return
        if self.hw.device():
            self.seen = now
        if self.hw.boost_fault() or now - self.seen > PROBE:
            self._power(False)
            self.next_try = now + RETRY
        else:
            self.hw.boost(True)


def answer(switch, line):
    """One request of the front's, as freestar-alpaca takes them."""
    try:
        request = json.loads(line)
        method = request.get("method")
    except (ValueError, AttributeError):
        return {"jsonrpc": "2.0", "code": 100, "error": "bad request"}
    reply = {"jsonrpc": "2.0", "method": method, "code": 0, "events": [], "id": request.get("id")}
    params = request.get("params")
    mode = params.get("typec_mode") if isinstance(params, dict) else None
    if method == "get_setting":
        reply["result"] = {"typec_mode": switch.mode}
    elif method != "set_setting":
        reply.update(code=103, error="method not found")
    elif mode not in ("file", "net"):
        reply.update(code=106, error="expected file or net")
    else:
        try:
            switch.set(mode)
            reply["result"] = 0
            print(f"freestar-usbnet: mode {mode}", flush=True)
        except OSError as e:
            reply.update(code=207, error="fail to operate")
            print(f"freestar-usbnet: cannot set {mode}: {e}", flush=True)
    return reply


def main():
    hw = Hardware()
    hw.boost(False)  # the chip keeps its setting across a restart of ours
    if "--off" in sys.argv:
        return
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    switch = Switch(hw, STORE)
    server = socket.socket(socket.AF_UNIX)
    if os.path.exists(SOCKET):
        os.unlink(SOCKET)
    server.bind(SOCKET)
    os.chmod(SOCKET, 0o660)
    server.listen()
    server.settimeout(1)
    while True:
        try:
            client, _ = server.accept()
        except socket.timeout:
            pass
        else:
            with client:
                client.settimeout(2)
                try:
                    line = client.makefile("r").readline(4096)
                    client.sendall((json.dumps(answer(switch, line)) + "\r\n").encode())
                except (OSError, UnicodeError):
                    pass
        try:
            switch.tick(time.monotonic())
        except OSError as e:
            print(f"freestar-usbnet: {e}", flush=True)
            time.sleep(5)


if __name__ == "__main__":
    main()
