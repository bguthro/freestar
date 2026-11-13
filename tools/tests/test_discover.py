import subprocess

from seestar_recovery.ssh import RunResult, SSHRunner


class FakeRunner:
    """Maps a command substring -> canned RunResult. Records calls."""

    def __init__(self, responses: dict[str, RunResult] | None = None):
        self.responses = responses or {}
        self.calls: list[list[str]] = []

    def run(self, argv, *, capture=True, binary_out=None):
        self.calls.append(list(argv))
        cmd = " ".join(argv)
        for needle, result in self.responses.items():
            if needle in cmd:
                return result
        return RunResult(127, b"", b"no canned response")


def test_sshrunner_builds_argv(monkeypatch):
    seen = {}

    def fake_run(argv, **kw):
        seen["argv"] = argv
        return subprocess.CompletedProcess(argv, 0, b"ok", b"")

    monkeypatch.setattr(subprocess, "run", fake_run)
    r = SSHRunner("seestar.local", "bguthro").run(["cat", "/proc/cmdline"])
    assert seen["argv"][:9] == [
        "ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8",
        "bguthro@seestar.local", "--", "cat", "/proc/cmdline",
    ]
    assert r.returncode == 0 and r.stdout == b"ok"
