# SPDX-License-Identifier: GPL-3.0-or-later
"""P3 Task 9: Wi-Fi changes made under Freestar go back to p5 in stock's form."""
import os
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "os" / "update"))

from freestar_update import wpa  # noqa: E402

STOCK = ('ctrl_interface=DIR=/var/run/wpa_supplicant GROUP=netdev\nupdate_config=1\ncountry=US\n\n'
         'network={\n\tssid="home"\n\tpsk="pass word"\n\tkey_mgmt=WPA-PSK\n}\n')


def nets(text):
    return [n.get("ssid") for n in wpa.parse(text)[1]]


@pytest.mark.parametrize("name,src,want_in,want_out", [
    ("several networks",
     STOCK + 'network={\n\tssid="cabin"\n\tpsk="x"\n\tpriority=2\n}\n',
     ['ssid="home"', 'ssid="cabin"', "priority=2"], []),
    ("hex psk", 'network={\n\tssid="h"\n\tpsk=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n}\n',
     ["psk=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"], []),
    ("quoted = # }", 'network={\n\tssid="a=b#c}d"\n\tpsk="p}#=w"\n}\n',
     ['ssid="a=b#c}d"', 'psk="p}#=w"'], []),
    ("comments", '# made by ZWO\nupdate_config=1\nnetwork={\n\t# home\n\tssid="h"\n}\n',
     ['ssid="h"', "update_config=1"], ["#"]),
    ("mesh_fwding", 'ctrl_interface=/run/wpa\nupdate_config=1\nmesh_fwding=1\np2p_disabled=1\n'
     'network={\n\tssid="h"\n\tpsk="p"\n\tmesh_fwding=1\n}\n',
     ['ssid="h"', "ctrl_interface=/run/wpa"], ["mesh_fwding", "p2p_disabled"]),
    ("unknown global", 'bgscan="simple"\nnetwork={\n\tssid="h"\n}\n', ['ssid="h"'], ["bgscan"]),
])
def test_wpa_writeback_cases(name, src, want_in, want_out):
    out = wpa.stock_form(src)
    for s in want_in:
        assert s in out, (name, s)
    for s in want_out:
        assert s not in out, (name, s)
    assert len(wpa.parse(out)[1]) == len(wpa.parse(src)[1])  # no network dropped
    assert wpa.stock_form(out) == out  # stable


def setup(tmp_path, p5_text=STOCK):
    p5 = tmp_path / "home" / "wpa_supplicant.conf"
    p5.parent.mkdir()
    p5.write_text(p5_text)
    os.chmod(p5, 0o600)
    run = tmp_path / "run" / "wpa_supplicant.conf"
    run.parent.mkdir()
    run.write_text(p5_text)
    base = tmp_path / "run" / "wpa_supplicant.conf.base"
    base.write_text(p5_text)
    prev = tmp_path / "home" / "freestar" / "wpa_supplicant.conf.prev"
    return p5, run, base, prev


def test_writeback_is_atomic_and_keeps_prev(tmp_path):
    p5, run, base, prev = setup(tmp_path)
    run.write_text(STOCK + 'network={\n\tssid="new"\n\tpsk="n"\n}\nmesh_fwding=1\n')
    assert wpa.write_back(run, p5, base, prev) is True
    assert nets(p5.read_text()) == ['"home"', '"new"']
    assert "mesh_fwding" not in p5.read_text()
    assert prev.read_text() == STOCK
    assert base.read_text() == p5.read_text()
    assert p5.stat().st_mode & 0o777 == 0o600
    assert not list(p5.parent.glob(".*.tmp"))


def test_no_write_when_unchanged(tmp_path):
    p5, run, base, prev = setup(tmp_path)
    run.write_text(STOCK + "mesh_fwding=1\n")  # only what stock can't read changed
    st = p5.stat()
    assert wpa.write_back(run, p5, base, prev) is False
    assert p5.stat().st_mtime_ns == st.st_mtime_ns and not prev.exists()


def test_writeback_never_drops_a_p5_network(tmp_path):
    p5, run, base, prev = setup(tmp_path)
    # ZWO's script edits p5 directly after the boot-time copy (network X) ...
    p5.write_text(STOCK + 'network={\n\tssid="X"\n\tpsk="x"\n}\n')
    # ... while wpa_cli saves network Y to the /run copy.
    run.write_text(STOCK + 'network={\n\tssid="Y"\n\tpsk="y"\n}\n')
    wpa.write_back(run, p5, base, prev)
    assert sorted(nets(p5.read_text())) == ['"X"', '"Y"', '"home"']


def test_conflict_keeps_p5_version(tmp_path):
    p5, run, base, prev = setup(tmp_path)
    p5.write_text(STOCK.replace('"pass word"', '"from-p5"'))
    run.write_text(STOCK.replace('"pass word"', '"from-run"'))
    wpa.write_back(run, p5, base, prev)
    assert '"from-p5"' in p5.read_text() and '"from-run"' not in p5.read_text()


def test_deletion_under_freestar_propagates_when_p5_untouched(tmp_path):
    p5, run, base, prev = setup(tmp_path, STOCK + 'network={\n\tssid="old"\n}\n')
    run.write_text(STOCK)
    wpa.write_back(run, p5, base, prev)
    assert nets(p5.read_text()) == ['"home"']


def test_restart_recopies_p5(tmp_path):
    import subprocess
    p5, run, base, prev = setup(tmp_path)
    run.write_text(STOCK + 'network={\n\tssid="Y"\n}\n')
    env = dict(os.environ, SRC=str(p5), DST=str(run), PREV=str(prev),
               WRITEBACK=f"{sys.executable} -m freestar_update.wpa",
               PYTHONPATH=str(REPO / "os" / "update"))
    r = subprocess.run(["sh", str(REPO / "os/overlay/usr/lib/freestar/wpa-conf.sh")], env=env,
                       capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert nets(p5.read_text()) == ['"home"', '"Y"']   # written back first
    assert run.read_text() == p5.read_text()          # then a fresh copy
    assert base.read_text() == p5.read_text()
    assert run.stat().st_mode & 0o777 == 0o600


def test_writeback_keeps_the_owner(tmp_path, monkeypatch):
    # Final review I6: stock's scripts edit the file as pi.
    p5, run, base, prev = setup(tmp_path)
    run.write_text(STOCK + 'network={\n\tssid="new"\n}\n')
    st = p5.stat()
    owners = []
    monkeypatch.setattr(os, "chown", lambda path, uid, gid: owners.append((str(path), uid, gid)))
    wpa.write_back(run, p5, base, prev)
    assert any(o[1:] == (st.st_uid, st.st_gid) and "wpa_supplicant.conf" in o[0]
               and ".prev" not in o[0] for o in owners), owners
