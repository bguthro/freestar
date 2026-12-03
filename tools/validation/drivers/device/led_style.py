#!/usr/bin/env python3
"""On the scope: print the power-LED command last written (the driver fills the
buffer but read() returns 0, so `cat` shows nothing; docs/specs/drivers/pwrled_gpio.md)."""
import ctypes, os

libc = ctypes.CDLL(None)
fd = os.open("/dev/pwrled-misc", os.O_RDONLY)
buf = ctypes.create_string_buffer(21)
libc.read(fd, buf, 20)
os.close(fd)
print(buf.value.decode())
