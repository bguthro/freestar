# SPDX-License-Identifier: GPL-3.0-or-later
"""Write Wi-Fi changes made under Freestar back to p5, in a form stock reads.

The host's wpa_supplicant (Debian 13) runs on a /run copy of p5's
/home/pi/wpa_supplicant.conf; its saves can add lines stock's older
wpa_supplicant rejects (2026-12-05: "mesh_fwding=1"). write_back() keeps
only keys stock understands, copies values byte for byte, and never drops a
network that p5 gained behind its back (ZWO's script editing p5 directly).
"""
from __future__ import annotations

import os
import sys
from pathlib import Path

GLOBALS = ("ctrl_interface", "update_config", "country", "ap_scan")
NETWORK = ("ssid", "scan_ssid", "bssid", "priority", "psk", "key_mgmt", "proto", "pairwise",
           "group", "auth_alg", "id_str", "disabled", "ieee80211w")

Net = dict  # key -> raw value, in file order


def parse(text: str) -> tuple[list[tuple[str, str]], list[Net]]:
    """(global key/values, networks), each value the raw text after '='."""
    g: list[tuple[str, str]] = []
    nets: list[Net] = []
    cur: Net | None = None
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if cur is None and line.replace(" ", "") == "network={":
            cur = {}
            continue
        if cur is not None and line == "}":
            nets.append(cur)
            cur = None
            continue
        if "=" not in line:
            continue
        k, v = line.split("=", 1)
        if cur is None:
            g.append((k.strip(), v))
        else:
            cur.setdefault(k.strip(), v)
    if cur is not None:  # unterminated block: keep what it had
        nets.append(cur)
    return g, nets


def render(g: list[tuple[str, str]], nets: list[Net]) -> str:
    out = [f"{k}={v}\n" for k, v in g if k in GLOBALS]
    for n in nets:
        out.append("\nnetwork={\n")
        out += [f"\t{k}={v}\n" for k, v in n.items() if k in NETWORK]
        out.append("}\n")
    return "".join(out)


def stock_form(text: str) -> str:
    return render(*parse(text))


def _put(path: Path, data: str, mode: int, owner: tuple[int, int] | None = None) -> None:
    tmp = path.with_name(f".{path.name}.tmp")
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, mode)
    with os.fdopen(fd, "w") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    os.chmod(tmp, mode)
    if owner is not None:  # stock's scripts edit it as pi: keep its owner
        os.chown(tmp, *owner)
    os.replace(tmp, path)


def write_back(run_copy: Path, p5_file: Path, base: Path, prev: Path) -> bool:
    """Bring p5 up to date with the /run copy. True if p5 was written."""
    new_g, new_n = parse(stock_form(Path(run_copy).read_text()))
    p5_text = Path(p5_file).read_text()
    base_text = Path(base).read_text() if Path(base).exists() else p5_text
    if stock_form(p5_text) != stock_form(base_text):
        # p5 changed since it was copied: keep every p5 network, add ours.
        p5_g, p5_n = parse(p5_text)
        have = {n.get("ssid") for n in p5_n}
        out = render(p5_g, p5_n + [n for n in new_n if n.get("ssid") not in have])
    else:
        out = render(new_g, new_n)
    if out == stock_form(p5_text):
        return False
    st = Path(p5_file).stat()
    mode = st.st_mode & 0o777
    Path(prev).parent.mkdir(parents=True, exist_ok=True)
    _put(Path(prev), p5_text, 0o600)
    _put(Path(p5_file), out, mode, (st.st_uid, st.st_gid))
    _put(Path(base), out, 0o600)
    return True


DEFAULTS = ("/run/freestar/wpa_supplicant.conf", "/home/pi/wpa_supplicant.conf",
            "/run/freestar/wpa_supplicant.conf.base",
            "/home/pi/freestar/wpa_supplicant.conf.prev")


def main(argv: list[str]) -> int:
    """wpa [RUN_COPY P5_FILE BASE PREV]"""
    paths = [Path(p) for p in (argv if len(argv) == 4 else DEFAULTS)]
    if not paths[0].exists():
        return 0
    if write_back(*paths):
        print(f"wrote Wi-Fi changes back to {paths[1]} (previous kept in {paths[3]})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
