# SPDX-License-Identifier: GPL-3.0-or-later
"""The discovery daemon's real wire output against the seestar-spec catalog.

Runs the built daemon on loopback with fixture sources and validates the reply against the vendored
CC0 schemas in daemons/discovery/spec/ (the copy is never edited: a mismatch is fixed in our
builders, or reported to the spec's maintainers)."""
import json
import shutil
import socket
import subprocess
import time
from pathlib import Path

import pytest

from tests.udp_ready import wait_until_bound
import yaml
from jsonschema import Draft202012Validator
from referencing import Registry, Resource
from referencing.jsonschema import DRAFT202012

REPO = Path(__file__).resolve().parent.parent.parent
CRATE = REPO / "daemons" / "discovery"
SPEC = CRATE / "spec" / "catalog"
MODELS = REPO / "os" / "overlay" / "usr" / "lib" / "freestar" / "models.json"

pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="needs cargo")


def registry():
    reg = Registry()
    for f in SPEC.rglob("*.yaml"):
        reg = reg.with_resource(f.as_uri(), Resource.from_contents(
            yaml.safe_load(f.read_text()), default_specification=DRAFT202012))
    return reg


REG = registry()


def validate(instance, file, pointer):
    schema = {"$ref": f"{(SPEC / file).as_uri()}#{pointer}"}
    Draft202012Validator(schema, registry=REG).validate(instance)


@pytest.fixture(scope="module")
def binary():
    r = subprocess.run(["cargo", "build", "--quiet", "--offline"], cwd=CRATE, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return CRATE / "target" / "debug" / "freestar-discovery"


def run_and_scan(binary, tmp, payload, xml="<setting2><imager></imager></setting2>"):
    hdr = "  sl  local_address rem_address   st\n"
    for n, b in {"license": '{"sn":"AB12CD34"}', "ap": "ssid=S50_AB12CD34\nwpa_key_mgmt=WPA-PSK\n",
                 "mac": "aa:bb:cc:dd:ee:ff\n", "xml": xml, "tcp": hdr, "tcp6": hdr,
                 "dt": "ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)\0"}.items():
        (tmp / n).write_text(b)
    shutil.copy(MODELS, tmp / "models.json")
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    p = subprocess.Popen([str(binary), "--listen", f"127.0.0.1:{port}", "--license", str(tmp / "license"),
                          "--ap-conf", str(tmp / "ap"), "--bssid", str(tmp / "mac"), "--settings", str(tmp / "xml"),
                          "--tcp", str(tmp / "tcp"), "--tcp6", str(tmp / "tcp6"), "--device-tree", str(tmp / "dt"),
                          "--models", str(tmp / "models.json")], stderr=subprocess.DEVNULL)
    try:
        wait_until_bound(port)
        c = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        c.settimeout(1.0)
        c.sendto(payload, ("127.0.0.1", port))
        data, _ = c.recvfrom(65535)
        return data
    finally:
        p.terminate()
        p.wait(5)


def test_scan_reply_matches_the_catalog(binary, tmp_path):
    data = run_and_scan(binary, tmp_path, b'{"id":7,"method":"scan_iscope","params":""}\r\n')
    reply = json.loads(data)
    validate(reply["result"], "discovery/schemas/ScanIscopeResult.yaml", "")
    validate(reply, "discovery/methods/scan_iscope.yaml", "/reply_success")


def test_dispatcher_error_replies_match_the_catalog(binary, tmp_path):
    for payload, code in ((b'{"method":"scan_iscope"}\n', 200), (b'{"id":3,"method":5}\n', 100)):
        reply = json.loads(run_and_scan(binary, tmp_path, payload))
        assert reply["code"] == code and reply["id"] is None and "method" not in reply and "result" not in reply
        validate(reply, "discovery/methods/scan_iscope.yaml", "/reply_error")
