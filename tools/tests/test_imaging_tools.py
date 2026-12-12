"""tools/imaging/compare_stacks.py: the comparison of our stack against stock's."""
import json
import subprocess
import sys
from pathlib import Path

import pytest

np = pytest.importorskip("numpy")
pytest.importorskip("sep")

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from imaging import compare_stacks as cs  # noqa: E402

H, W = 160, 120


def write_rgb(path: Path, planes) -> Path:
    cards = [
        "SIMPLE  =                    T",
        "BITPIX  =                   16",
        "NAXIS   =                    3",
        f"NAXIS1  = {planes.shape[2]:>20}",
        f"NAXIS2  = {planes.shape[1]:>20}",
        f"NAXIS3  = {planes.shape[0]:>20}",
        "BZERO   =                32768",
        "STACKCNT=                    7",
        "END",
    ]
    head = "".join(f"{c:<80}" for c in cards).encode()
    head += b" " * (-len(head) % 2880)
    data = (np.clip(planes, 0, 65535).astype(np.int32) - 32768).astype(">i2").tobytes()
    data += b"\0" * (-len(data) % 2880)
    path.write_bytes(head + data)
    return path


def scene(seed=1, shift=(0.0, 0.0), noise=5.0, stars=None):
    rng = np.random.default_rng(seed)
    yy, xx = np.mgrid[0:H, 0:W]
    stars = stars if stars is not None else [(20 + 13 * i % 100, 15 + 29 * i % 140, 3000 + 150 * i) for i in range(20)]
    luma = np.zeros((H, W))
    for x, y, a in stars:
        luma += a * np.exp(-((xx - x - shift[0]) ** 2 + (yy - y - shift[1]) ** 2) / (2 * 1.6**2))
    return np.stack([1000 + 0.9 * luma, 1100 + luma, 900 + 0.8 * luma]) + rng.normal(0, noise, (3, H, W))


def test_a_stack_compared_with_a_near_copy_has_no_offset_and_matching_colour(tmp_path):
    a = write_rgb(tmp_path / "a.fit", scene(seed=1))
    b = write_rgb(tmp_path / "b.fit", scene(seed=2))
    r = cs.compare(a, b)
    assert r["comparable"] and r["shape"] == [3, H, W]
    assert r["matched"] >= 15
    assert abs(r["offset_px"]["dx"]) < 0.1 and abs(r["offset_px"]["dy"]) < 0.1
    assert 0.9 < r["snr_ratio"] < 1.1
    assert abs(r["ours"]["r_over_g"] - r["stock"]["r_over_g"]) < 0.01
    assert r["stack_count"] == {"ours": "7", "stock": "7"}


def test_a_shifted_copy_shows_the_shift(tmp_path):
    a = write_rgb(tmp_path / "a.fit", scene(seed=1, shift=(1.5, -1.0)))
    b = write_rgb(tmp_path / "b.fit", scene(seed=2))
    r = cs.compare(a, b)
    assert r["offset_px"]["dx"] == pytest.approx(1.5, abs=0.15)
    assert r["offset_px"]["dy"] == pytest.approx(-1.0, abs=0.15)


def test_a_noisier_stack_has_a_lower_snr_ratio_and_a_colour_cast_is_seen(tmp_path):
    ours = scene(seed=1, noise=20.0)
    ours[0] *= 1.2  # a red cast
    a = write_rgb(tmp_path / "a.fit", ours)
    b = write_rgb(tmp_path / "b.fit", scene(seed=2, noise=5.0))
    r = cs.compare(a, b)
    assert r["snr_ratio"] < 0.6
    assert r["ours"]["r_over_g"] > r["stock"]["r_over_g"] * 1.1


def test_a_different_shape_is_reported_not_compared(tmp_path):
    a = write_rgb(tmp_path / "a.fit", scene())
    b = write_rgb(tmp_path / "b.fit", scene()[:, :100, :])
    r = cs.compare(a, b)
    assert r == {"comparable": False, "reason": "shape", "ours": [3, H, W], "stock": [3, 100, W]}


def test_the_command_prints_json_and_a_bad_file_is_an_error(tmp_path):
    a = write_rgb(tmp_path / "a.fit", scene(seed=1))
    b = write_rgb(tmp_path / "b.fit", scene(seed=2))
    ok = subprocess.run([sys.executable, "-m", "imaging.compare_stacks", str(a), str(b)], cwd=TOOLS, capture_output=True, text=True)
    assert ok.returncode == 0 and json.loads(ok.stdout)["comparable"]
    (tmp_path / "bad.fit").write_bytes(b"nope")
    bad = subprocess.run([sys.executable, "-m", "imaging.compare_stacks", str(a), str(tmp_path / "bad.fit")], cwd=TOOLS, capture_output=True, text=True)
    assert bad.returncode == 1 and "error:" in bad.stderr


def test_align_finds_a_rotation_and_shift_among_outliers():
    rng = np.random.default_rng(3)
    xb = rng.uniform(100, 900, 60)
    yb = rng.uniform(100, 1700, 60)
    theta = np.radians(11.0)
    c, s = np.cos(theta), np.sin(theta)
    xa = c * xb - s * yb + 40.0
    ya = s * xb + c * yb - 25.0
    # Thirty stars in each list that the other does not have.
    xa = np.concatenate([xa, rng.uniform(0, 1000, 30)])
    ya = np.concatenate([ya, rng.uniform(0, 1800, 30)])
    xb = np.concatenate([xb, rng.uniform(0, 1000, 30)])
    yb = np.concatenate([yb, rng.uniform(0, 1800, 30)])
    fit = cs.align(xa, ya, xb, yb)
    assert fit is not None
    assert abs(fit["rotation_deg"] - 11.0) < 0.05
    assert abs(fit["shift_px"][0] - 40.0) < 0.5 and abs(fit["shift_px"][1] + 25.0) < 0.5
    assert fit["matched"] >= 55
    assert fit["residual_median_px"] < 0.05


def test_align_returns_none_when_there_are_too_few_stars():
    assert cs.align(np.array([1.0, 2.0]), np.array([1.0, 2.0]), np.array([1.0, 2.0]), np.array([1.0, 2.0])) is None


def test_a_rotated_stack_is_reported_with_its_rotation(tmp_path):
    rng = np.random.default_rng(5)
    theta = np.radians(9.0)
    cx, cy = (W - 1) / 2, (H - 1) / 2
    pts = [(rng.uniform(25, W - 25), rng.uniform(25, H - 25), 3000 + 200 * i) for i in range(25)]
    rotated = []
    for x, y, a in pts:
        u, v = x - cx, y - cy
        rotated.append((np.cos(theta) * u - np.sin(theta) * v + cx, np.sin(theta) * u + np.cos(theta) * v + cy, a))
    a, b = write_rgb(tmp_path / "a.fit", scene(1, stars=rotated)), write_rgb(tmp_path / "b.fit", scene(2, stars=pts))
    out = cs.compare(a, b)
    assert out["aligned"] is not None
    assert abs(abs(out["aligned"]["rotation_deg"]) - 9.0) < 0.3
    assert out["aligned"]["matched"] >= 15
