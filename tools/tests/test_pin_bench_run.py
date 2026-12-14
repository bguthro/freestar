# SPDX-License-Identifier: GPL-3.0-or-later
"""validation/pin_bench.py: how it runs the solver and how main() sets up and cleans up the load processes, with subprocess faked."""
import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation"))
import pin_bench as pb  # noqa: E402

SOLVED = json.dumps({"ok": True, "t_extract_ms": 10, "t_solve_ms": 5}) + "\n" + json.dumps({"ok": False}) + "\n"


class Done:
    stdout = SOLVED


def test_run_pins_with_taskset_only_when_asked_and_adds_up_the_rounds(monkeypatch):
    cmds = []
    monkeypatch.setattr(pb.subprocess, "run", lambda cmd, **kw: (cmds.append(cmd), Done())[1])
    assert pb.run("1,2", ["a.fits", "b.fits"], 2, None) == [15, 15]
    assert cmds[0] == [pb.SOLVE, "--hint", "1,2", "a.fits", "b.fits"]
    cmds.clear()
    assert pb.run("1,2", ["a.fits"], 1, 3) == [15]
    assert cmds[0][:3] == ["taskset", "-c", "3"] and cmds[0][3] == pb.SOLVE


class FakeProc:
    started, killed = [], []

    def __init__(self, cmd):
        self.cmd = cmd
        FakeProc.started.append(cmd)

    def kill(self):
        FakeProc.killed.append(self.cmd)

    def wait(self):
        pass


def setup(monkeypatch, run=None):
    FakeProc.started, FakeProc.killed = [], []
    monkeypatch.setattr(pb.os, "cpu_count", lambda: 4)
    monkeypatch.setattr(pb.subprocess, "Popen", FakeProc)
    monkeypatch.setattr(pb.subprocess, "run", run or (lambda cmd, **kw: Done()))


def test_main_prints_four_conditions_and_loads_every_other_core_then_stops_the_load(monkeypatch, capsys):
    setup(monkeypatch)
    pb.main(["1,2", "f.fits", "--rounds", "2", "--core", "1"])
    lines = [json.loads(l) for l in capsys.readouterr().out.splitlines()]
    assert [(l["load"], l["pinned"]) for l in lines] == [(False, None), (False, 1), (True, None), (True, 1)]
    assert all(l["n"] == 2 and l["median_ms"] == 15 for l in lines)
    assert sorted(c[2] for c in FakeProc.started) == ["0", "2", "3"], "a load on each core but the pinned one"
    assert len(FakeProc.killed) == 3


def test_main_stops_the_load_even_when_the_solver_fails(monkeypatch):
    setup(monkeypatch)
    # the two idle conditions succeed; the loaded ones then fail with the load running
    calls = {"n": 0}

    def flaky(cmd, **kw):
        calls["n"] += 1
        if calls["n"] > 2:
            raise RuntimeError("solver crashed")
        return Done()

    monkeypatch.setattr(pb.subprocess, "run", flaky)
    with pytest.raises(RuntimeError):
        pb.main(["1,2", "f.fits", "--rounds", "1"])
    assert len(FakeProc.killed) == len(FakeProc.started) == 3


def test_main_without_a_hint_and_frame_prints_the_usage():
    with pytest.raises(SystemExit) as e:
        pb.main(["only-a-hint"])
    assert "pin_bench.py HINT" in str(e.value)


def test_summarize_reports_median_p95_and_max_of_the_samples():
    out = pb.summarize(list(range(1, 101)))
    assert out == {"n": 100, "median_ms": 50.5, "p95_ms": 95, "max_ms": 100}
    assert pb.summarize([]) == {"n": 0}
