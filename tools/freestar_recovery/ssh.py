from __future__ import annotations

import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Protocol

DEFAULT_SSH_OPTS = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=8"]


@dataclass
class RunResult:
    returncode: int
    stdout: bytes
    stderr: bytes


class CommandRunner(Protocol):
    def run(
        self,
        argv: list[str],
        *,
        capture: bool = True,
        binary_out: Path | None = None,
        stdin_file: Path | None = None,
    ) -> RunResult: ...


class SSHRunner:
    def __init__(self, host: str, user: str, opts: list[str] = DEFAULT_SSH_OPTS):
        self.host = host
        self.user = user
        self.opts = list(opts)

    def run(
        self,
        argv: list[str],
        *,
        capture: bool = True,
        binary_out: Path | None = None,
        stdin_file: Path | None = None,
    ) -> RunResult:
        full = ["ssh", *self.opts, f"{self.user}@{self.host}", "--", *argv]
        if stdin_file is not None:
            with open(stdin_file, "rb") as f:
                p = subprocess.run(
                    full, stdin=f, stdout=subprocess.PIPE, stderr=subprocess.PIPE
                )
            return RunResult(p.returncode, p.stdout or b"", p.stderr or b"")
        if binary_out is not None:
            with open(binary_out, "wb") as f:
                p = subprocess.run(full, stdout=f, stderr=subprocess.PIPE)
            return RunResult(p.returncode, b"", p.stderr or b"")
        if capture:
            p = subprocess.run(full, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            return RunResult(p.returncode, p.stdout or b"", p.stderr or b"")
        p = subprocess.run(full)
        return RunResult(p.returncode, b"", b"")
