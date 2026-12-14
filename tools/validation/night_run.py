#!/usr/bin/env python3
"""Night-run helper. Copy to the unit and run there with python3 (standard library only).

  night_run.py headers LABEL [N]        read N image headers (default 10) from stock's 4800 on loopback; print bytes 24-29 and pixel stats
  night_run.py stack EXPOSURE_MS FRAMES [RA,DEC|identity]   drive freestar-stackd's control socket until FRAMES are stacked, then stop
  night_run.py battery                  print the kernel battery gauge: percent, millivolts, status; exit 3 when at or below 5 percent
  night_run.py park                     send scope_park to stock's 4700 (stock must be running); run it at the end of every unattended run

`battery` reads /sys/class/power_supply/battery. Stock's `pi_status.battery_capacity` read 100 on every call on 2026-12-13 (the kernel had no charger
`temp`); that is fixed from release 0.3.1-319, but this stays the cross-check.

`stack` reads the gauge on every poll and stops the stack, exit 3, at or below 5 percent (the owner's choice; `--low-percent N`, 1 to 50, before the command changes it) or when the gauge cannot be read. Stock is stopped
while `stack` runs, so it cannot park: start stock again, then run `park`. Never use stock's own battery field for this decision.

`headers` is read-only: it sends begin_streaming and drops the payloads. `stack` needs freestar-camerad and freestar-stackd running
(stock stopped). The mount RA,DEC hint is public sky coordinates, never the observing site, and is of date as the mount reports it: stackd precesses it to J2000. Nothing here writes a site position.
"""
import array
import json
import socket
import struct
import sys
import time

W, H = 1920, 1080
LOW_PERCENT = 5
POWER = "/sys/class/power_supply/battery/"


def read_exact(s, n):
    b = bytearray()
    while len(b) < n:
        c = s.recv(min(65536, n - len(b)))
        if not c:
            raise EOFError("socket closed")
        b += c
    return bytes(b)


def headers(label, n):
    s = socket.create_connection(("127.0.0.1", 4800), timeout=30)
    s.sendall(b'{"id":1,"method":"begin_streaming"}\r\n')
    seen = 0
    while seen < n:
        h = read_exact(s, 80)
        size = struct.unpack(">I", h[6:10])[0]
        body = read_exact(s, size)
        if h[14] != 2:
            continue
        px = array.array("H")
        px.frombytes(body[: (len(body) // 2) * 2])
        sub = sorted(px[::997])
        print(json.dumps({"label": label, "w24_29": h[24:30].hex(), "median": sub[len(sub) // 2], "max": sub[-1]}), flush=True)
        seen += 1
    s.sendall(b'{"id":2,"method":"stop_streaming"}\r\n')
    s.close()


def call(method, params=None):
    s = socket.socket(socket.AF_UNIX)
    s.connect("/run/freestar/stack.sock")
    s.sendall((json.dumps({"id": 1, "method": method, "params": params or {}}) + "\n").encode())
    d = b""
    while not d.endswith(b"\n"):
        d += s.recv(65536)
    return json.loads(d)


def stack(exposure_ms, frames, hint):
    params = {"restart": True, "target_name": "NightRun", "exposure_ms": exposure_ms}
    if hint == "identity":
        params["register"] = "identity"
    elif hint:
        ra, dec = (float(x) for x in hint.split(","))
        params["ra_dec"] = [ra, dec]
    print("start", call("iscope_start_stack", params).get("code"), flush=True)
    t0 = time.time()
    low = False
    limit = frames * (exposure_ms / 1000 + 3) + 60
    while time.time() - t0 < limit:
        time.sleep(max(2, exposure_ms / 1000))
        b = read_battery()
        if is_low(b and b["percent"]):
            print("battery low or unreadable, stopping:", json.dumps(b), flush=True)
            low = True
            break
        st = call("get_stack_state")["result"]
        print(json.dumps({k: st.get(k) for k in ("stacked_frame", "dropped_frame", "frame_errcode", "state")}), flush=True)
        if (st.get("stacked_frame") or 0) >= frames:
            break
    print("stop", call("iscope_stop_stack").get("code"))
    print(json.dumps(call("get_stack_state")["result"]))
    if low:
        print("PARK NEEDED: start stock, then run: night_run.py park", flush=True)
        sys.exit(3)


def read_battery(d=POWER):
    """The kernel gauge, or None when it cannot be read."""
    try:
        r = {k: open(d + k).read().strip() for k in ("capacity", "voltage_now", "status")}
        return {"percent": int(r["capacity"]), "millivolts": int(r["voltage_now"]) // 1000, "status": r["status"]}
    except (OSError, ValueError):
        return None


def is_low(percent):
    return percent is None or percent <= LOW_PERCENT


def take_low_percent(a):
    """Removes `--low-percent N` from the arguments and sets the limit (1 to 50); exits on a bad value."""
    global LOW_PERCENT
    if "--low-percent" not in a:
        return a
    i = a.index("--low-percent")
    try:
        n = int(a[i + 1])
    except (IndexError, ValueError):
        sys.exit("--low-percent needs a whole number, 1 to 50")
    if not 1 <= n <= 50:
        sys.exit("--low-percent needs a whole number, 1 to 50")
    LOW_PERCENT = n
    return a[:i] + a[i + 2:]


def battery():
    b = read_battery()
    print(json.dumps(b))
    if is_low(b and b["percent"]):
        sys.exit(3)


def park():
    s = socket.create_connection(("127.0.0.1", 4700), timeout=10)
    s.settimeout(10)
    s.sendall(b'{"id":1,"method":"scope_park","params":{}}\r\n')
    d = b""
    try:
        while b"\r\n" not in d:
            c = s.recv(65536)
            if not c:
                break
            d += c
    except socket.timeout:
        pass
    print(d.decode(errors="replace").split("\r\n")[0][:300])


if __name__ == "__main__":
    a = take_low_percent(sys.argv[1:])
    if a[:1] == ["headers"] and len(a) >= 2:
        headers(a[1], int(a[2]) if len(a) > 2 else 10)
    elif a[:1] == ["battery"]:
        battery()
    elif a[:1] == ["park"]:
        park()
    elif a[:1] == ["stack"] and len(a) >= 3:
        stack(int(a[1]), int(a[2]), a[3] if len(a) > 3 else None)
    else:
        sys.exit(__doc__)
