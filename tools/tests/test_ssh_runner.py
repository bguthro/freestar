# SPDX-License-Identifier: GPL-3.0-or-later
"""freestar_recovery.ssh.SSHRunner: the ssh command line it builds and how each mode captures output, with subprocess faked."""
from types import SimpleNamespace

from freestar_recovery import ssh as s


class Fake:
    def __init__(self, rc=0, out=b"out", err=b"err"):
        self.calls = []
        self.rc, self.out, self.err = rc, out, err

    def __call__(self, argv, **kw):
        self.calls.append((argv, kw))
        return SimpleNamespace(returncode=self.rc, stdout=self.out, stderr=self.err)


def runner(monkeypatch, **kw):
    fake = Fake(**kw)
    monkeypatch.setattr(s.subprocess, "run", fake)
    return s.SSHRunner("unit.local", "pi"), fake


def test_the_command_line_is_ssh_options_user_host_then_the_arguments_after_a_double_dash(monkeypatch):
    r, fake = runner(monkeypatch)
    res = r.run(["ls", "-l"])
    assert fake.calls[0][0] == ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", "pi@unit.local", "--", "ls", "-l"]
    assert (res.returncode, res.stdout, res.stderr) == (0, b"out", b"err")


def test_a_failing_command_keeps_its_return_code_and_stderr(monkeypatch):
    r, _ = runner(monkeypatch, rc=255, out=None, err=b"refused")
    res = r.run(["true"])
    assert (res.returncode, res.stdout, res.stderr) == (255, b"", b"refused")


def test_binary_out_streams_stdout_to_the_file_and_returns_no_stdout(monkeypatch, tmp_path):
    r, fake = runner(monkeypatch)
    dest = tmp_path / "dump.bin"
    res = r.run(["dd", "if=/dev/x"], binary_out=dest)
    assert res.stdout == b"" and res.stderr == b"err" and dest.exists()
    assert fake.calls[0][1]["stdout"].name == str(dest)


def test_stdin_file_is_sent_as_the_standard_input(monkeypatch, tmp_path):
    r, fake = runner(monkeypatch)
    src = tmp_path / "in.bin"
    src.write_bytes(b"payload")
    res = r.run(["cat"], stdin_file=src)
    assert fake.calls[0][1]["stdin"].name == str(src) and res.stdout == b"out"


def test_without_capture_nothing_is_returned_and_the_output_goes_to_the_terminal(monkeypatch):
    r, fake = runner(monkeypatch)
    res = r.run(["reboot"], capture=False)
    assert fake.calls[0][1] == {} and (res.stdout, res.stderr) == (b"", b"")


def test_custom_options_replace_the_defaults(monkeypatch):
    fake = Fake()
    monkeypatch.setattr(s.subprocess, "run", fake)
    s.SSHRunner("h", "u", ["-p", "2222"]).run(["x"])
    assert fake.calls[0][0][:4] == ["ssh", "-p", "2222", "u@h"]


def test_binary_out_returns_the_remote_exit_status(monkeypatch, tmp_path):
    r, _ = runner(monkeypatch, rc=3)
    assert r.run(["dd"], binary_out=tmp_path / "d.bin").returncode == 3
