# SPDX-License-Identifier: GPL-3.0-or-later
"""tools/unit/replay_camera.py: saved frames served to freestar-stackd as the camera service would serve them."""
import importlib.util
import json
import socket
import struct
import tempfile
import threading
from pathlib import Path

spec = importlib.util.spec_from_file_location("replay_camera", Path(__file__).parents[1] / "unit" / "replay_camera.py")
replay = importlib.util.module_from_spec(spec)
spec.loader.exec_module(replay)


def fits(width, height, values):
    cards = ["SIMPLE  =                    T", "BITPIX  =                   16", "NAXIS   =                    2",
             f"NAXIS1  = {width:20}", f"NAXIS2  = {height:20}", "BZERO   =                32768", "END"]
    head = "".join(f"{c:<80}" for c in cards).ljust(2880).encode()
    data = b"".join(struct.pack(">h", v - 32768) for v in values)
    return head + data.ljust(2880, b"\0")


def test_a_saved_frame_is_turned_back_into_the_sensors():
    # the sensor is 3 wide, [[1, 2, 3], [4, 5, 60000]]; the saved frame is it turned clockwise, 2 wide
    saved = fits(2, 3, [4, 1, 5, 2, 60000, 3])
    assert replay.sensor_bytes(saved) == struct.pack("<6H", 1, 2, 3, 4, 5, 60000)


def test_a_stream_gets_the_header_and_then_the_frames_in_turn():
    frames = [b"\x01\x02" * 4, b"\x03\x04" * 4]
    client, server = socket.socketpair()
    t = threading.Thread(target=replay.serve, args=(server, lambda i: frames[i % 2], 8, 0.0), daemon=True)
    t.start()
    client.sendall(b'{"cmd":"stream","exposure_us":10000000,"gain":80}\n')
    r = client.makefile("rb")
    head = json.loads(r.readline())
    assert (head["ok"], head["frame_bytes"]) == (True, 8)
    assert [r.read(8) for _ in range(3)] == [frames[0], frames[1], frames[0]]
    r.close()
    client.close()
    t.join(5)
    assert not t.is_alive()
