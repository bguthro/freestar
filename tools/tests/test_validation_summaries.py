"""Summary parsers of the on-device driver validation harness (tools/validation/drivers/host)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "validation" / "drivers" / "host"))
from focuser_move import trains  # noqa: E402
from long_exposure import summarise  # noqa: E402


def _r(t, rem, en="out/lo", dir="out/lo", step="out/lo", count=100, mode3=2):
    return {"t": t, "step": step, "dir": dir, "en": en, "mode3": mode3, "remaining3": rem,
            "period_ns": 1500000, "duty": 50, "count": count, "backlash": 0, "mode6": 1, "mode10": 1}


def test_trains_splits_moves_and_reports_end_state_and_release():
    recs = [_r(0.0, 0, en="out/hi", count=1563),
            _r(1.0, 100), _r(1.05, 50, step="out/hi"), _r(1.15, 0),
            _r(2.0, 0, en="out/hi"),
            _r(5.0, 97, dir="out/hi"), _r(5.15, 0, dir="out/hi"), _r(6.0, 0, dir="out/hi", en="out/hi")]
    ts = trains(recs)
    assert len(ts) == 2
    assert ts[0]["cfg"] == (1500000, 50, 100, 0) and ts[0]["dir"] == {"out/lo"}
    assert ts[0]["end_state"] == (2, 0, "out/lo") and ts[0]["en_release_s"] == 0.85
    assert ts[1]["dir"] == {"out/hi"} and ts[1]["en"] == {"out/lo"}


def test_trains_keeps_an_unfinished_train():
    ts = trains([_r(0.0, 100), _r(0.1, 40)])
    assert len(ts) == 1 and "end" not in ts[0]


def test_summarise_states_and_hrtimer_period():
    lines = ["1.0 master=lo xvs=hi pwm=off timer=none",
             "2.0 master=hi xvs=hi pwm=off timer=none",
             "2.3 master=hi xvs=hi pwm=on timer=7063305954754",
             "4.0 master=hi xvs=hi pwm=on timer=7063305954754",
             "7.0 master=hi xvs=hi pwm=on timer=7068138954754",
             "12.0 master=hi xvs=hi pwm=on timer=7072971954754",
             "13.0 master=hi xvs=hi pwm=off timer=none"]
    states, periods = summarise(lines)
    assert states == [("lo", "off", "no-timer"), ("hi", "off", "no-timer"),
                      ("hi", "on", "timer"), ("hi", "off", "no-timer")]
    assert periods == [4.833]
