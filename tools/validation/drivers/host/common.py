"""Shared helpers for the host-side driver validation scripts.

Run these with a seestar_alp checkout's Python (it supplies the authenticated
JSON-RPC client), with SEESTAR_ALP pointing at that checkout:

    SEESTAR_ALP=/path/to/seestar_alp $SEESTAR_ALP/.venv-mcp/bin/python host/<script>.py --yes

SEESTAR_HOST (default seestar.local) and SEESTAR_SSH_USER (default pi) select
the unit. Do not run the seestar_alp server at the same time.
"""
import logging
import os
import subprocess
import sys
import time
from pathlib import Path

HOST = os.environ.get("SEESTAR_HOST", "seestar.local")
SSH = f"{os.environ.get('SEESTAR_SSH_USER', 'pi')}@{HOST}"
DEVICE_DIR = Path(__file__).resolve().parent.parent / "device"
# The host scripts' own directory on the scope. Not /tmp/seestar-validation:
# cleanup() removes this directory, and the conformance and swap scripts live
# in /tmp/seestar-validation during a session.
REMOTE_DIR = "/tmp/seestar-validation-host"


def require_yes(argv, what):
    if "--yes" not in argv:
        sys.exit(f"This {what}. Run only with the owner's explicit approval, then pass --yes.")


def ssh(cmd, **kw):
    return subprocess.run(["ssh", SSH, cmd], capture_output=True, text=True, **kw)


def push(*names):
    ssh(f"mkdir -p {REMOTE_DIR}")
    subprocess.run(["scp", "-q", *[str(DEVICE_DIR / n) for n in names], f"{SSH}:{REMOTE_DIR}/"],
                   check=True)


def cleanup():
    ssh(f"rm -rf {REMOTE_DIR}")


class Sampler:
    """Runs a device script under sudo in the background; .stop() returns its output lines."""

    def __init__(self, cmd):
        self.proc = subprocess.Popen(["ssh", SSH, f"sudo -n {REMOTE_DIR}/{cmd}"],
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        time.sleep(1.5)  # let it start before the action

    def stop(self):
        out, err = self.proc.communicate()
        if self.proc.returncode:
            print(f"sampler exited {self.proc.returncode}: {err.strip()}", file=sys.stderr)
        return out.splitlines()


class Scope:
    """Authenticated JSON-RPC session through seestar_alp's device class."""

    def __init__(self):
        alp = os.environ.get("SEESTAR_ALP")
        if not alp:
            sys.exit("set SEESTAR_ALP to a seestar_alp checkout")
        os.chdir(alp)  # seestar_alp reads device/config.toml relative to its checkout
        sys.path[:0] = [alp, os.path.join(alp, "device")]
        from device.seestar_device import Seestar
        logging.basicConfig(level=logging.ERROR)
        self.dev = Seestar(logging.getLogger("validation"), HOST, 4700, "s50", 1)
        self.dev.start_watch_thread()
        for _ in range(40):
            if self.dev.is_connected:
                break
            time.sleep(0.5)
        if not self.dev.is_connected:
            sys.exit(f"could not connect to {HOST}:4700")

    def rpc(self, method, params=None):
        msg = {"method": method}
        if params is not None:
            msg["params"] = params
        return self.dev.send_message_param_sync(msg)

    def result(self, method, params=None):
        return self.rpc(method, params).get("result")

    def close(self):
        self.dev.end_watch_thread()
