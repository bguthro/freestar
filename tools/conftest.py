import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))


import signal

import pytest


@pytest.fixture(autouse=True)
def _restore_termination_signal_handlers():
    """Some tests run code that deliberately ignores SIGTERM and SIGHUP in this process (a teardown guard). Child processes
    inherit an ignored signal across exec, so without this a later test's daemon could never be stopped by SIGTERM."""
    saved = {s: signal.getsignal(s) for s in (signal.SIGTERM, signal.SIGHUP)}
    yield
    for s, h in saved.items():
        signal.signal(s, h)
