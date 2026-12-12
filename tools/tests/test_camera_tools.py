"""tools/camera/compare_darks.py: statistics of a bias or dark FITS and the comparison of ours against stock's."""
import json
import subprocess
import sys
from pathlib import Path

import pytest

np = pytest.importorskip("numpy")

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from camera import compare_darks as cd  # noqa: E402


def write_fits(path: Path, pixels, bayer="GRBG") -> Path:
    """A 16-bit FITS with BZERO 32768, like stock's: stored value = pixel - 32768, big-endian."""
    h, w = pixels.shape
    cards = [
        "SIMPLE  =                    T",
        "BITPIX  =                   16",
        "NAXIS   =                    2",
        f"NAXIS1  = {w:>20}",
        f"NAXIS2  = {h:>20}",
        "BZERO   =                32768",
        "BSCALE  =                    1",
        f"BAYERPAT= '{bayer:<8}'",
        "END",
    ]
    header = "".join(f"{c:<80}" for c in cards).encode()
    header += b" " * (-len(header) % 2880)
    data = (pixels.astype(np.int32) - 32768).astype(">i2").tobytes()
    data += b"\0" * (-len(data) % 2880)
    path.write_bytes(header + data)
    return path


def noisy(seed=1, shape=(120, 200), level=466, sigma=3.0, hot=()):
    rng = np.random.default_rng(seed)
    frame = np.rint(rng.normal(level, sigma, shape)).astype(np.int64)
    for y, x in hot:
        frame[y, x] = 4000
    return np.clip(frame, 0, 65535).astype(np.uint16)


def test_stats_find_level_noise_and_planted_hot_pixels(tmp_path):
    p = write_fits(tmp_path / "a.fit", noisy(hot=[(5, 5), (60, 100), (110, 190)]))
    s = cd.stats(p)
    assert s["shape"] == [120, 200]
    assert abs(s["mean"] - 466) < 1.0
    assert abs(s["black_level"] - 466) <= 1
    assert 2.0 < s["robust_sigma"] < 4.0  # the plain std is pulled up by the hot pixels
    assert s["hot_pixels"] == 3
    assert s["bayer"] == "GRBG"


def test_equal_frames_compare_to_zero_differences(tmp_path):
    p = write_fits(tmp_path / "a.fit", noisy())
    c = cd.compare(p, p)
    assert c["comparable"] is True
    assert c["mean_diff"] == 0 and c["black_diff"] == 0 and c["noise_ratio"] == 1.0


def test_a_different_level_shows_in_the_difference(tmp_path):
    a = write_fits(tmp_path / "a.fit", noisy(level=466))
    b = write_fits(tmp_path / "b.fit", noisy(seed=2, level=480))
    c = cd.compare(a, b)
    assert abs(c["mean_diff"] + 14) < 1.0  # ours is about 14 below stock
    assert abs(c["black_diff"] + 14) <= 1


def test_a_frame_of_another_shape_is_reported_not_compared(tmp_path):
    a = write_fits(tmp_path / "a.fit", noisy(shape=(120, 200)))
    b = write_fits(tmp_path / "b.fit", noisy(shape=(100, 200)))
    c = cd.compare(a, b)
    assert c == {"comparable": False, "reason": "shape", "ours": [120, 200], "stock": [100, 200]}


def test_a_file_that_is_not_fits_is_an_error(tmp_path):
    p = tmp_path / "x.fit"
    p.write_bytes(b"not a fits file")
    with pytest.raises(cd.FitsError):
        cd.stats(p)


def test_cli_prints_json_and_exits_zero(tmp_path):
    a = write_fits(tmp_path / "a.fit", noisy())
    b = write_fits(tmp_path / "b.fit", noisy(seed=3))
    r = subprocess.run([sys.executable, "-m", "camera.compare_darks", str(a), str(b)], cwd=TOOLS, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    assert json.loads(r.stdout)["comparable"] is True


def test_cli_exits_one_on_a_bad_file(tmp_path):
    bad = tmp_path / "x.fit"
    bad.write_bytes(b"nope")
    r = subprocess.run([sys.executable, "-m", "camera.compare_darks", str(bad), str(bad)], cwd=TOOLS, capture_output=True, text=True)
    assert r.returncode == 1
