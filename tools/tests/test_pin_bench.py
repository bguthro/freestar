"""pin_bench.py: parse freestar-solve output and summarize solve times. The harness itself runs on the unit."""
import importlib.util
import pathlib

PATH = pathlib.Path(__file__).resolve().parents[1] / "validation" / "pin_bench.py"


def load():
    spec = importlib.util.spec_from_file_location("pin_bench", PATH)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def test_times_are_extract_plus_solve_for_solved_frames_only():
    pb = load()
    text = "\n".join([
        '{"ok":true,"t_extract_ms":3.0,"t_load_ms":50.0,"t_solve_ms":12.5}',
        '{"ok":false,"reason":"no_match","t_extract_ms":2.0,"t_load_ms":0.0,"t_solve_ms":9.0}',
        "not json",
        '{"ok":true,"t_extract_ms":4.0,"t_load_ms":0.0,"t_solve_ms":6.0}',
    ])
    assert pb.times(text) == ([15.5, 10.0], 3)


def test_summary_has_median_p95_and_max():
    pb = load()
    s = pb.summarize([float(i) for i in range(1, 101)])
    assert s == {"n": 100, "median_ms": 50.5, "p95_ms": 95.0, "max_ms": 100.0}


def test_summary_of_nothing_is_empty():
    assert load().summarize([]) == {"n": 0}
