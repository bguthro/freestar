# SPDX-License-Identifier: GPL-3.0-or-later
"""Stands in for freestar-camerad with saved sub-frames, so the live stack can be run on real stars indoors. Runs on the scope:

    python3 replay_camera.py SOCKET [--period SECONDS] FRAME.fit ...

Then `freestar-stackd --camera SOCKET --control OTHER.sock --album A_TEST_FOLDER`, beside the real service, which is not touched.
The frames are served in turn, again from the first after the last, one each period.
"""
import argparse
import array
import json
import socket
import sys
import threading
import time


def sensor_bytes(data):
    """A saved frame's pixels as the sensor gave them: the file is the sensor's frame turned clockwise, big-endian, offset by 32768."""
    cards = {}
    at = 0
    while "END" not in cards:
        block = data[at:at + 2880].decode("latin-1")
        at += 2880
        for i in range(0, 2880, 80):
            card = block[i:i + 80]
            cards[card[:8].strip()] = card[10:].split("/")[0].strip()
    width, height = int(cards["NAXIS1"]), int(cards["NAXIS2"])  # of the saved frame
    raw = bytearray(data[at:at + width * height * 2])
    raw[0::2] = raw[0::2].translate(bytes(b ^ 0x80 for b in range(256)))  # the offset is the top bit
    saved = array.array("H", bytes(raw))
    if sys.byteorder == "little":
        saved.byteswap()
    out = array.array("H")
    for y in range(width):
        out += saved[width - 1 - y::width]
    if sys.byteorder == "big":
        out.byteswap()
    return out.tobytes()


def serve(conn, frame, size, period):
    """One client: its request line, a header, then frames (`frame(i)`) until it hangs up, or `count` of them for a capture."""
    with conn:
        try:
            request = json.loads(conn.makefile("rb").readline())
            if request.get("cmd") == "capture":
                count = request.get("count", 1)
                conn.sendall((json.dumps({"ok": True, "count": count}) + "\n").encode() + b"".join(frame(i) for i in range(count)))
                return
            conn.sendall((json.dumps({"ok": True, "frame_bytes": size, "black_ok": True}) + "\n").encode())
            i = 0
            while True:
                time.sleep(period)
                conn.sendall(frame(i))
                i += 1
        except (OSError, ValueError):
            pass


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("socket")
    parser.add_argument("frames", nargs="+")
    parser.add_argument("--period", type=float, default=10.0)
    args = parser.parse_args(argv)
    frames = [sensor_bytes(open(p, "rb").read()) for p in args.frames]
    listener = socket.socket(socket.AF_UNIX)
    listener.bind(args.socket)
    listener.listen()
    print(f"{len(frames)} frames on {args.socket}", flush=True)
    while True:
        conn, _ = listener.accept()
        threading.Thread(target=serve, args=(conn, lambda i: frames[i % len(frames)], len(frames[0]), args.period), daemon=True).start()


if __name__ == "__main__":
    main(sys.argv[1:])
