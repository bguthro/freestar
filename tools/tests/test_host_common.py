# SPDX-License-Identifier: GPL-3.0-or-later
"""validation/drivers/host/common.py: the ssh helpers the host-side driver scripts share, with subprocess faked. Scope (needs a seestar_alp checkout) is not covered."""
import importlib.util
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

SRC = Path(__file__).resolve().parents[1] / "validation" / "drivers" / "host" / "common.py"


@pytest.fixture
def c(monkeypatch):
    monkeypatch.setenv("SEESTAR_HOST", "unit.test")
    monkeypatch.setenv("SEESTAR_SSH_USER", "pi")
    spec = importlib.util.spec_from_file_location("host_common", SRC)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def test_the_unit_comes_from_the_environment(c):
    assert c.HOST == "unit.test" and c.SSH == "pi@unit.test"
    assert c.DEVICE_DIR.name == "device" and c.REMOTE_DIR == "/tmp/seestar-validation-host"


def test_a_script_that_acts_on_the_scope_refuses_to_run_without_yes(c):
    with pytest.raises(SystemExit) as e:
        c.require_yes(["script.py"], "moves the focuser")
    assert "moves the focuser" in str(e.value) and "--yes" in str(e.value)
    c.require_yes(["script.py", "--yes"], "moves the focuser")


def test_push_makes_the_remote_directory_then_copies_the_named_device_scripts(c, monkeypatch):
    calls = []
    monkeypatch.setattr(c.subprocess, "run", lambda argv, **kw: (calls.append((argv, kw)), SimpleNamespace(stdout="", stderr="", returncode=0))[1])
    c.push("a.sh", "b.sh")
    assert calls[0][0] == ["ssh", "pi@unit.test", f"mkdir -p {c.REMOTE_DIR}"]
    scp = calls[1]
    assert scp[0][:2] == ["scp", "-q"] and scp[0][-1] == f"pi@unit.test:{c.REMOTE_DIR}/"
    assert [Path(p).name for p in scp[0][2:-1]] == ["a.sh", "b.sh"] and scp[1]["check"] is True


def test_cleanup_removes_only_the_hosts_own_directory(c, monkeypatch):
    calls = []
    monkeypatch.setattr(c.subprocess, "run", lambda argv, **kw: (calls.append(argv), SimpleNamespace())[1])
    c.cleanup()
    assert calls == [["ssh", "pi@unit.test", "rm -rf /tmp/seestar-validation-host"]]
    assert "seestar-validation " not in calls[0][2], "the conformance scripts' directory is left alone"


class FakeProc:
    def __init__(self, argv, **kw):
        self.argv, self.returncode = argv, 0
        self.out, self.err = "line1\nline2\n", ""

    def communicate(self):
        return self.out, self.err


def test_sampler_runs_the_device_script_under_sudo_and_returns_its_lines(c, monkeypatch):
    made = []
    monkeypatch.setattr(c.subprocess, "Popen", lambda argv, **kw: made.append(FakeProc(argv, **kw)) or made[-1])
    monkeypatch.setattr(c.time, "sleep", lambda s: None)
    s = c.Sampler("sample.sh 5")
    assert made[0].argv == ["ssh", "pi@unit.test", f"sudo -n {c.REMOTE_DIR}/sample.sh 5"]
    assert s.stop() == ["line1", "line2"]


def test_a_failing_sampler_reports_its_exit_and_stderr_but_still_returns_what_it_printed(c, monkeypatch, capsys):
    p = FakeProc([])
    p.returncode, p.err = 3, " no sudo \n"
    monkeypatch.setattr(c.subprocess, "Popen", lambda argv, **kw: p)
    monkeypatch.setattr(c.time, "sleep", lambda s: None)
    assert c.Sampler("x").stop() == ["line1", "line2"]
    assert "sampler exited 3: no sudo" in capsys.readouterr().err


def test_scope_needs_the_seestar_alp_checkout(c, monkeypatch):
    monkeypatch.delenv("SEESTAR_ALP", raising=False)
    with pytest.raises(SystemExit) as e:
        c.Scope()
    assert "SEESTAR_ALP" in str(e.value)
