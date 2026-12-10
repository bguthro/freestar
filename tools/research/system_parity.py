# SPDX-License-Identifier: GPL-3.0-or-later
"""Parity harness: the stock imager's reply shapes against Freestar's, for every method marked `"probe": true` in
daemons/system/classification.json.

Each probe method is sent as the same plain request, `{"id":N,"method":M}` + CRLF, to both sides:

  stock     plain JSON lines to --stock-host:--stock-port (default 127.0.0.1), which in use is an SSH tunnel to the
            unit's loopback 4700. The stock imager treats loopback as verified, so no handshake is needed. The harness
            does not open the tunnel; open it first in another terminal:

                ssh -L 14700:127.0.0.1:4700 pi@<unit>

  freestar  --host:--freestar-port (default 4700), through freestar-front: get_verify_str, verify_client signed
            (SHA-1, PKCS#1 v1.5) with the compatibility private key given as --key, then rpc1 records through
            seestar_alp's device/rpc_crypto.py, imported from --alp (default ~/dev/seestar_alp/device) and never copied
            here. Needs the `cryptography` package. --freestar-plain skips the handshake (a test flag).

It prints one line per method: `<method>: match`, or `<method>: diff <path>: <stock> vs <freestar>` (several diffs on
one line, joined by "; "), or `<method>: error <side>: <what>`. Every member compares by type first (so 0, 0.0 and
false all differ), then scalars by value, reported as `<path>: value differs`: `code`, `method`, `id`, `error` and
results alike. The exceptions: `Timestamp` is ignored, and `pi_get_time`'s `hour`, `min` and `sec` compare by type only,
since the two calls are a moment apart (`year`, `mon`, `day` and `time_zone` compare by value). Member order matters.
It never prints a body or a value from either side (integer codes excepted), nor anything from the key file. Exit status: 0 when every method
matches, 1 when any differs or fails, 2 when it could not start.

A clean run proves parity only if the front really routed the probes to freestar-system. If freestar-system is down, or
front.json's "to_stock" names a probe method or its group, the front sends the probe to stock and the harness compares
stock with stock. Before trusting a clean run, check that freestar-system is active and that "to_stock" is empty.

Example (with the tunnel open):

    cd tools && uv run --extra dev python -m research.system_parity --host <unit> --stock-port 14700 --key <pem>
"""
import argparse
import base64
import json
import socket
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
CLASSIFICATION = REPO / "daemons" / "system" / "classification.json"
DEFAULT_ALP = Path.home() / "dev" / "seestar_alp" / "device"
IGNORED = "Timestamp"
# Paths compared by type only, by method: the two calls are a moment apart, so the clock may have moved (by type rather
# than within a tolerance, which would break across midnight).
BY_TYPE_ONLY = {"pi_get_time": ("result.hour", "result.min", "result.sec")}


# --- the pure comparison ---------------------------------------------------------------------------------------------

def type_name(v):
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "boolean"
    if isinstance(v, int):
        return "integer"
    if isinstance(v, float):
        return "number"
    if isinstance(v, str):
        return "string"
    if isinstance(v, list):
        return "array"
    if isinstance(v, dict):
        return "object"
    return "unknown"


def _is_code(v):
    return isinstance(v, int) and not isinstance(v, bool)


def _key(path, k):
    return f"{path}.{k}" if path else k


def _walk(a, b, path, out, by_type):
    ta, tb = type_name(a), type_name(b)
    if ta != tb:
        out.append(f"{path or '(top)'}: {ta} vs {tb}")
        return
    if ta == "object":
        ka = [k for k in a if k != IGNORED]
        kb = [k for k in b if k != IGNORED]
        common_a = [k for k in ka if k in b]
        common_b = [k for k in kb if k in a]
        if common_a != common_b:
            out.append(f"{path or '(top)'}: order {','.join(common_a)} vs {','.join(common_b)}")
        for k in ka:
            p = _key(path, k)
            if k not in b:
                out.append(f"{p}: {type_name(a[k])} vs missing")
            elif not path and k == "code" and _is_code(a[k]) and _is_code(b[k]):
                # codes are the one value printed: they hold nothing private
                if a[k] != b[k]:
                    out.append(f"code: {a[k]} vs {b[k]}")
            else:
                _walk(a[k], b[k], p, out, by_type)
        for k in kb:
            if k not in a:
                out.append(f"{_key(path, k)}: missing vs {type_name(b[k])}")
    elif ta == "array":
        for i in range(max(len(a), len(b))):
            p = f"{path}[{i}]"
            if i >= len(a):
                out.append(f"{p}: missing vs {type_name(b[i])}")
            elif i >= len(b):
                out.append(f"{p}: {type_name(a[i])} vs missing")
            else:
                _walk(a[i], b[i], p, out, by_type)
    elif path not in by_type and a != b:
        # same type (so 0 vs false or 0 vs 0.0 never gets here), different value: never print it
        out.append(f"{path or '(top)'}: value differs")


def compare(stock_reply, freestar_reply):
    """The differences between two replies: `<path>: <stock type> vs <freestar type>`, `<path>: value differs`, or
    `code: <stock> vs <freestar>`, never any other value. An empty list means the replies match."""
    out = []
    method = stock_reply.get("method") if isinstance(stock_reply, dict) else None
    _walk(stock_reply, freestar_reply, "", out, BY_TYPE_ONLY.get(method, ()))
    return out


def probe_methods(path=CLASSIFICATION):
    """The methods marked `"probe": true`, sorted. Exits when the file is not classification version 1."""
    doc = json.loads(Path(path).read_text())
    if doc.get("version") != 1:
        raise SystemExit(f"{path}: classification version is not 1")
    return sorted(m for m, v in doc["methods"].items() if v.get("probe"))


# --- the line protocol -----------------------------------------------------------------------------------------------

class SideError(Exception):
    """A failure on one side, with a message that never holds a value from a body."""


class Side:
    def __init__(self, name, host, port, timeout):
        self.name = name
        self.timeout = timeout
        self.session = None  # an rpc_crypto.RpcSession once the handshake asks for message crypto
        self.buf = b""
        try:
            self.sock = socket.create_connection((host, port), timeout=timeout)
        except OSError as e:
            raise SideError(f"cannot connect ({type(e).__name__})") from None

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass

    def send(self, obj, encrypt=True):
        line = json.dumps(obj, separators=(",", ":"))
        if encrypt and self.session is not None:
            line = self.session.encrypt(line)
        try:
            self.sock.sendall(line.encode() + b"\r\n")
        except OSError as e:
            raise SideError(f"send failed ({type(e).__name__})") from None

    def _line(self, deadline):
        while b"\n" not in self.buf:
            left = deadline - time.monotonic()
            if left <= 0:
                raise SideError("no reply")
            self.sock.settimeout(left)
            try:
                chunk = self.sock.recv(65536)
            except socket.timeout:
                raise SideError("no reply") from None
            except OSError as e:
                raise SideError(f"connection lost ({type(e).__name__})") from None
            if not chunk:
                raise SideError("connection closed")
            self.buf += chunk
        line, self.buf = self.buf.split(b"\n", 1)
        return line.rstrip(b"\r").decode("utf-8", "replace")

    def reply(self, rid):
        """The next reply carrying id `rid`; events, greetings, other ids and lines that do not parse are skipped."""
        deadline = time.monotonic() + self.timeout
        while True:
            line = self._line(deadline)
            if line.startswith("rpc1:"):
                if self.session is None:
                    continue
                try:
                    line = self.session.decrypt(line)
                except Exception:
                    continue
            try:
                v = json.loads(line)
            except ValueError:
                continue
            if not isinstance(v, dict):
                continue
            if v.get("Event") == "Alert" and v.get("code") == 429:
                raise SideError("refused: connection limit (code 429; close the app or another client)")
            if "Event" in v:
                continue
            if v.get("id") == rid and not isinstance(rid, bool):
                return v


def _import_rpc_crypto(alp):
    alp = str(alp)
    sys.path.insert(0, alp)
    try:
        import rpc_crypto  # seestar_alp's device/rpc_crypto.py, as tools/tests/test_front_interop.py imports it
    finally:
        sys.path.remove(alp)
    return rpc_crypto


def handshake(side, key_path, alp, next_id):
    """get_verify_str, verify_client signed with the private key, then rpc1 when the reply asks for it."""
    try:
        rpc_crypto = _import_rpc_crypto(alp)
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import padding
    except ImportError as e:
        raise SideError(f"handshake needs seestar_alp's rpc_crypto and cryptography ({type(e).__name__})") from None
    try:
        pem = Path(key_path).read_bytes()
        key = serialization.load_pem_private_key(pem, password=None)
    except Exception as e:
        raise SideError(f"cannot load the key ({type(e).__name__})") from None

    rid = next_id()
    side.send({"id": rid, "method": "get_verify_str"})
    r = side.reply(rid)
    challenge = (r.get("result") or {}).get("str") if isinstance(r.get("result"), dict) else None
    if not isinstance(challenge, str):
        raise SideError(f"handshake failed: get_verify_str (code {r.get('code') if _is_code(r.get('code')) else '?'})")
    sign = base64.b64encode(key.sign(challenge.encode(), padding.PKCS1v15(), hashes.SHA1())).decode()

    rid = next_id()
    side.send({"id": rid, "method": "verify_client", "params": {"sign": sign, "data": challenge}})
    r = side.reply(rid)
    code = r.get("code")
    if code != 0:
        raise SideError(f"handshake failed: verify_client (code {code if _is_code(code) else '?'})")
    result = r.get("result")
    if rpc_crypto.wants_message_crypto(result):
        try:
            side.session = rpc_crypto.RpcSession.from_envelope(pem, challenge, result["key_envelope"])
        except Exception as e:
            raise SideError(f"handshake failed: key envelope ({type(e).__name__})") from None


# --- the run ---------------------------------------------------------------------------------------------------------

def parse_args(argv):
    p = argparse.ArgumentParser(prog="system_parity", description=__doc__,
                                formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--host", required=True, help="the unit, reached on --freestar-port through freestar-front")
    p.add_argument("--stock-port", type=int, required=True,
                   help="local end of `ssh -L 14700:127.0.0.1:4700 pi@<unit>` (e.g. 14700)")
    p.add_argument("--stock-host", default="127.0.0.1", help="where the tunnel listens (default 127.0.0.1)")
    p.add_argument("--freestar-port", type=int, default=4700, help="default 4700")
    p.add_argument("--key", help="PEM file of the compatibility private key; required unless --freestar-plain")
    p.add_argument("--alp", default=str(DEFAULT_ALP), help="directory holding seestar_alp's rpc_crypto.py")
    p.add_argument("--classification", default=str(CLASSIFICATION), help="classification.json (version 1)")
    p.add_argument("--timeout", type=float, default=5.0, help="seconds to wait for each reply (default 5)")
    p.add_argument("--freestar-plain", action="store_true", help="test only: no handshake, plain lines to Freestar")
    a = p.parse_args(argv)
    if not a.freestar_plain and not a.key:
        p.error("--key is required unless --freestar-plain")
    return a


def main(argv=None):
    a = parse_args(argv)
    methods = probe_methods(a.classification)
    counter = iter(range(9001, 10**9))

    def next_id():
        return next(counter)

    sides = {}
    try:
        for name, host, port in (("stock", a.stock_host, a.stock_port), ("freestar", a.host, a.freestar_port)):
            try:
                sides[name] = Side(name, host, port, a.timeout)
            except SideError as e:
                print(f"{name}: {e}", file=sys.stderr)
                return 2
        if not a.freestar_plain:
            try:
                handshake(sides["freestar"], a.key, a.alp, next_id)
            except SideError as e:
                print(f"freestar: {e}", file=sys.stderr)
                return 2

        failed = False
        for m in methods:
            rid = next_id()  # the same request, id included, goes to both sides
            replies = {}
            for name in ("stock", "freestar"):
                side = sides[name]
                if side is None:
                    replies[name] = SideError("connection unusable")
                    continue
                try:
                    side.send({"id": rid, "method": m})
                    replies[name] = side.reply(rid)
                except SideError as e:
                    replies[name] = e
                    if str(e) != "no reply":  # the connection itself is gone
                        side.close()
                        sides[name] = None
            errors = [f"{n}: {r}" for n, r in replies.items() if isinstance(r, SideError)]
            if errors:
                print(f"{m}: error " + "; ".join(errors))
                failed = True
                continue
            diffs = compare(replies["stock"], replies["freestar"])
            if diffs:
                print(f"{m}: diff " + "; ".join(diffs))
                failed = True
            else:
                print(f"{m}: match")
        return 1 if failed else 0
    finally:
        for s in sides.values():
            if s is not None:
                s.close()


if __name__ == "__main__":
    sys.exit(main())
