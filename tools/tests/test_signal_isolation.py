"""A test that leaves SIGTERM or SIGHUP ignored must not hand that to the next test: child processes inherit an ignored
signal across exec, so a daemon or stub started later could never be stopped with SIGTERM (a suite once hung for 21 hours
on a stub that ignored it, and test daemons were left running for days). tests/conftest.py restores both after every test."""
import signal


def test_a_test_may_leave_sigterm_and_sighup_ignored():
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    signal.signal(signal.SIGHUP, signal.SIG_IGN)


def test_the_next_test_starts_with_the_handlers_it_would_have_had_alone():
    # runs right after the test above (file order)
    assert signal.getsignal(signal.SIGTERM) != signal.SIG_IGN
    assert signal.getsignal(signal.SIGHUP) != signal.SIG_IGN
