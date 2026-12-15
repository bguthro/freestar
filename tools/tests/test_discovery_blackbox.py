# SPDX-License-Identifier: GPL-3.0-or-later
"""The built freestar-discovery binary, driven over real UDP with the standard library only."""
import json
import shutil
import socket
import subprocess
import time
from pathlib import Path

import pytest

from tests.udp_ready import wait_until_bound

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "discovery"
MODELS = REPO / "os" / "overlay" / "usr" / "lib" / "freestar" / "models.json"

pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="needs cargo")

SCAN = b'{"id":7,"method":"scan_iscope","params":""}\r\n'
TCP_HDR = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n"


@pytest.fixture(scope="module")
def binary():
    r = subprocess.run(["cargo", "build", "--quiet", "--offline"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return CRATE / "target" / "debug" / "freestar-discovery"


def free_udp_port():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def start(binary, tmp, board="ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)\0", xml="<setting2><imager></imager></setting2>"):
    files = {
        "license": '{"sn":"AB12CD34"}',
        "ap": "ssid=S50_AB12CD34\nwpa_passphrase=topsecretpass\nwpa_key_mgmt=WPA-PSK\n",
        "mac": "AA:BB:CC:DD:EE:FF\n",
        "xml": xml,
        "tcp": TCP_HDR,
        "tcp6": TCP_HDR,
        "dt": board,
    }
    for n, b in files.items():
        (tmp / n).write_text(b)
    shutil.copy(MODELS, tmp / "models.json")
    port = free_udp_port()
    p = subprocess.Popen(
        [str(binary), "--listen", f"127.0.0.1:{port}", "--license", str(tmp / "license"), "--ap-conf", str(tmp / "ap"),
         "--bssid", str(tmp / "mac"), "--settings", str(tmp / "xml"), "--tcp", str(tmp / "tcp"),
         "--tcp6", str(tmp / "tcp6"), "--device-tree", str(tmp / "dt"), "--models", str(tmp / "models.json")],
        stderr=subprocess.DEVNULL)
    try:
        wait_until_bound(port)
    except TimeoutError:
        stop(p)
        raise
    return p, port


def scan(port, payload=SCAN, wait=1.0):
    c = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    c.settimeout(wait)
    c.sendto(payload, ("127.0.0.1", port))
    try:
        data, frm = c.recvfrom(65535)
    except socket.timeout:
        return None
    finally:
        c.close()
    assert frm[1] == port
    return data


def stop(p):
    p.terminate()
    try:
        p.wait(3)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait(5)


def test_reply_fields_order_and_values(binary, tmp_path):
    p, port = start(binary, tmp_path)
    try:
        data = scan(port)
        assert data is not None
        assert b"\n" not in data and data.endswith(b"}")
        v = json.loads(data)
        assert list(v) == ["jsonrpc", "Timestamp", "method", "result", "code", "id"]
        assert list(v["result"]) == ["sn", "product_model", "can_star_mode_sel_cam", "ssid", "serc", "bssid",
                                     "is_verified", "tcp_client_num", "connect_lock"]
        assert v["result"] == {"sn": "AB12CD34", "product_model": "Seestar S50", "can_star_mode_sel_cam": False,
                               "ssid": "S50_AB12CD34", "serc": "WPA-PSK", "bssid": "aa:bb:cc:dd:ee:ff",
                               "is_verified": True, "tcp_client_num": 0, "connect_lock": False}
        assert v["code"] == 0 and v["id"] == 7
        assert b"topsecretpass" not in data
    finally:
        stop(p)


def test_no_terminator_no_reply_and_unknown_method_silent(binary, tmp_path):
    p, port = start(binary, tmp_path)
    try:
        assert scan(port, SCAN.rstrip(b"\r\n"), wait=0.5) is None
        assert scan(port, b'{"id":1,"method":"get_device_state"}\n', wait=0.5) is None
        assert scan(port) is not None
    finally:
        stop(p)


def test_another_model_is_data_not_code(binary, tmp_path):
    p, port = start(binary, tmp_path, board="ZWO SeeStar S30P Board V0.1\0")
    try:
        r = json.loads(scan(port))["result"]
        assert (r["product_model"], r["can_star_mode_sel_cam"]) == ("Seestar S30P", True)
    finally:
        stop(p)


def test_unknown_board_omits_the_model_fields_but_still_answers(binary, tmp_path):
    p, port = start(binary, tmp_path, board="ZWO SeeStar S50v2 Board V0.1\0")
    try:
        r = json.loads(scan(port))["result"]
        assert "product_model" not in r and "can_star_mode_sel_cam" not in r and r["sn"] == "AB12CD34"
    finally:
        stop(p)


def test_lock_enabled_sends_the_md5_of_the_stored_password(binary, tmp_path):
    xml = "<setting2><imager><connect_lock><is_enable>true</is_enable><password>abc</password></connect_lock></imager></setting2>"
    p, port = start(binary, tmp_path, xml=xml)
    try:
        r = json.loads(scan(port))["result"]
        assert r["connect_lock"] is True and r["password"] == "900150983cd24fb0d6963f7d28e17f72"
    finally:
        stop(p)


def test_a_second_instance_never_shares_the_port(binary, tmp_path):
    p, port = start(binary, tmp_path)
    try:
        q = subprocess.Popen([str(binary), "--listen", f"127.0.0.1:{port}"], stderr=subprocess.DEVNULL)
        time.sleep(1.0)
        assert q.poll() is None, "it retries the bind, it does not exit or share"
        stop(q)
        assert scan(port) is not None
    finally:
        stop(p)
