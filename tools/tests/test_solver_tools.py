"""The star-database tile builder (tools/solver/build_tiles.py): tiling, catalogue lines and the tile index. No network."""
import json
import math
import random
from pathlib import Path

import pytest

astropy_healpix = pytest.importorskip("astropy_healpix")
import astropy.units as u  # noqa: E402

from solver import build_tiles as bt  # noqa: E402

HP = astropy_healpix.HEALPix(nside=8, order="nested")


def angular_sep(ra1, dec1, ra2, dec2):
    d1, d2 = math.radians(dec1), math.radians(dec2)
    h = math.sin((d2 - d1) / 2) ** 2 + math.cos(d1) * math.cos(d2) * math.sin(math.radians(ra2 - ra1) / 2) ** 2
    return math.degrees(2 * math.asin(min(1.0, math.sqrt(h))))


def test_tile_for_known_positions():
    for ra, dec in ((0.0, 90.0), (270.0, -24.0)):
        pix = int(HP.lonlat_to_healpix(ra * u.deg, dec * u.deg))
        assert bt.tile_for(ra, dec) == "n8-%04d" % pix


def test_tile_center_contains_its_pixel():
    rng = random.Random(4)
    for _ in range(50):
        ra = rng.uniform(0.0, 360.0)
        dec = math.degrees(math.asin(rng.uniform(-1.0, 1.0)))
        cra, cdec = bt.tile_center(bt.tile_for(ra, dec))
        assert isinstance(cra, float) and isinstance(cdec, float)
        assert angular_sep(ra, dec, cra, cdec) + 0.75 <= bt.TILE_RADIUS_DEG


def test_tile_radius_covers_every_pixel_corner():
    """No pixel's corner is farther from its center than radius - half field, so every in-pixel field fits the cone."""
    worst = 0.0
    for pix in range(HP.npix):
        cra, cdec = bt.tile_center("n8-%04d" % pix)
        lon, lat = HP.boundaries_lonlat([pix], step=4)
        for blon, blat in zip(lon.deg[0], lat.deg[0]):
            worst = max(worst, angular_sep(cra, cdec, float(blon), float(blat)))
    assert worst + 0.75 <= bt.TILE_RADIUS_DEG


def test_tyc_line_format():
    row = {"phot_g_mean_mag": 8.07911, "ra": 267.0, "dec": -28.0, "pmra": 0.0, "pmdec": 0.0}
    assert bt.write_tyc_lines([row]) == [" |1 1 1| | | |8.07911| | |267.0|-28.0| | |0.0|0.0"]


def test_positions_are_moved_back_from_gaia_2016_to_the_epoch_cedar_solve_assumes():
    """cedar-solve reads tyc_main positions as 1991.25 and propagates proper motion forward to the present; Gaia's
    are 2016.0, so each position is moved back by 24.75 years of proper motion first (pmra includes cos(dec))."""
    row = {"phot_g_mean_mag": 9.0, "ra": 100.0, "dec": 60.0, "pmra": 1000.0, "pmdec": -500.0}
    fields = bt.write_tyc_lines([row])[0].split("|")
    dt = 2016.0 - 1991.25
    assert float(fields[8]) == pytest.approx(100.0 - 1000.0 / 0.5 / 3.6e6 * dt, abs=1e-9)
    assert float(fields[9]) == pytest.approx(60.0 + 500.0 / 3.6e6 * dt, abs=1e-9)
    assert fields[12] == "1000.0" and fields[13] == "-500.0"  # the proper motions themselves are kept


def test_the_moved_right_ascension_stays_in_0_to_360():
    row = {"phot_g_mean_mag": 9.0, "ra": 0.00001, "dec": 0.0, "pmra": 5000.0, "pmdec": 0.0}
    assert 0.0 <= float(bt.write_tyc_lines([row])[0].split("|")[8]) < 360.0


def test_tyc_line_float32_magnitude_keeps_its_short_form():
    np = pytest.importorskip("numpy")
    row = {"phot_g_mean_mag": np.float32(8.07911), "ra": np.float64(1.5), "dec": np.float64(-2.5), "pmra": 0.0, "pmdec": 0.0}
    assert bt.write_tyc_lines([row])[0].split("|")[5] == "8.07911"


@pytest.mark.parametrize("missing", [None, float("nan")])
def test_tyc_line_missing_proper_motion_is_zero(missing):
    row = {"phot_g_mean_mag": 9.5, "ra": 10.0, "dec": 20.0, "pmra": missing, "pmdec": missing}
    fields = bt.write_tyc_lines([row])[0].split("|")
    assert fields[12] == "0.0" and fields[13] == "0.0"


def test_tyc_line_masked_proper_motion_is_zero():
    np = pytest.importorskip("numpy")
    row = {"phot_g_mean_mag": 9.5, "ra": 10.0, "dec": 20.0, "pmra": np.ma.masked, "pmdec": np.ma.masked}
    fields = bt.write_tyc_lines([row])[0].split("|")
    assert fields[12] == "0.0" and fields[13] == "0.0"


def test_tile_number_sets_first_id_field():
    row = {"phot_g_mean_mag": 9.5, "ra": 10.0, "dec": 20.0, "pmra": 1.0, "pmdec": 2.0}
    assert bt.write_tyc_lines([row], tile_number=767)[0].split("|")[1] == "768 1 1"


def test_ids_unique():
    row = {"phot_g_mean_mag": 9.5, "ra": 10.0, "dec": 20.0, "pmra": 1.0, "pmdec": 2.0}
    lines = bt.write_tyc_lines([row] * 70_000, tile_number=767)
    triples = [tuple(int(x) for x in line.split("|")[1].split()) for line in lines]
    assert len(set(triples)) == 70_000
    assert all(1 <= v <= 65535 for t in triples for v in t)


def test_gaia_pixel_query_text():
    """One nside-8 pixel as a source_id range (Gaia source_id // 2**35 is the level-12 nested HEALPix index)."""
    step = 2**35 * 4**9
    assert bt.gaia_pixel_query(451) == (
        "SELECT source_id, ra, dec, phot_g_mean_mag, pmra, pmdec FROM gaiadr3.gaia_source "
        f"WHERE source_id BETWEEN {451 * step} AND {452 * step - 1} AND phot_g_mean_mag < 12"
    )


def test_cone_pixels_cover_the_cone():
    rng = random.Random(8)
    for tile in ("n8-0451", "n8-0000", "n8-0618", "n8-0767"):
        ra0, dec0 = bt.tile_center(tile)
        pixels = set(bt.cone_pixels(ra0, dec0))
        assert bt.tile_number(tile) in pixels
        # Points sampled inside the cone (rejection sampling on the sphere) all fall in a listed pixel.
        hits = 0
        while hits < 300:
            ra = rng.uniform(0.0, 360.0)
            dec = math.degrees(math.asin(rng.uniform(-1.0, 1.0)))
            if angular_sep(ra, dec, ra0, dec0) <= bt.TILE_RADIUS_DEG:
                hits += 1
                assert bt.tile_number(bt.tile_for(ra, dec)) in pixels


def test_in_cone_keeps_only_rows_inside_the_radius():
    rows = [
        {"ra": 270.0, "dec": -24.0},
        {"ra": 270.0, "dec": -24.0 + bt.TILE_RADIUS_DEG - 0.01},
        {"ra": 270.0, "dec": -24.0 + bt.TILE_RADIUS_DEG + 0.01},
        {"ra": 90.0, "dec": 24.0},
    ]
    assert bt.in_cone(rows, 270.0, -24.0) == rows[:2]


def test_tiles_for_frames_dedupes():
    frames = [{"ra_deg": 270.6, "dec_deg": -23.0}, {"ra_deg": 270.7, "dec_deg": -23.1}, {"ra_deg": 10.0, "dec_deg": 41.0}]
    assert bt.tiles_for_frames(frames) == sorted({bt.tile_for(270.6, -23.0), bt.tile_for(10.0, 41.0)})


def test_tile_id_round_trip_and_rejects_bad_ids():
    assert bt.tile_number("n8-0123") == 123
    for bad in ("n8-123", "n8-0768", "n16-0001", "x"):
        with pytest.raises(ValueError):
            bt.tile_number(bad)


def test_update_index_merges_by_id(tmp_path):
    bt.update_index(tmp_path, "n8-0001")
    bt.update_index(tmp_path, "n8-0002")
    bt.update_index(tmp_path, "n8-0001")
    index = json.loads((tmp_path / "tiles.json").read_text())
    assert index["version"] == 1
    assert index["catalog"] == "Gaia DR3"
    assert index["mag_limit"] == 12.0
    assert index["fov_min_deg"] == 0.6 and index["fov_max_deg"] == 1.4
    assert [t["id"] for t in index["tiles"]] == ["n8-0001", "n8-0002"]
    t = index["tiles"][0]
    assert (t["ra_deg"], t["dec_deg"]) == bt.tile_center("n8-0001")
    assert t["radius_deg"] == bt.TILE_RADIUS_DEG == 8.5 and t["file"] == "n8-0001.npz"


def test_attribution_written(tmp_path):
    bt.write_attribution(tmp_path)
    text = (tmp_path / "GAIA-ATTRIBUTION.txt").read_text()
    assert "Gaia DR3, licensed CC BY-SA 3.0 IGO." in text
    assert "European Space Agency (ESA) mission Gaia" in text


# --- The comparison harness (tools/solver/compare.py). Synthetic headers only; nothing touches the unit. -------------

from solver import compare as cmp  # noqa: E402


def _card(key, value=None):
    text = key.ljust(8) if value is None else f"{key.ljust(8)}= {value}"
    return text.ljust(80).encode("ascii")


def _header(cards):
    raw = b"".join(_card(*c) for c in cards) + _card("END")
    return raw + b" " * (-len(raw) % 2880)


SITE_HEADER = [
    ("SIMPLE", "T"),
    ("BITPIX", "16"),
    ("NAXIS", "2"),
    ("NAXIS1", "1080"),
    ("NAXIS2", "1920"),
    ("SITELAT", "12.3456 / site latitude"),
    ("SITELONG", "-98.7654"),
    ("RA", "271.1"),
    ("DEC", "-23.0"),
    ("EXPTIME", "10"),
]


def test_blank_site_cards_keeps_length_and_drops_values():
    raw = _header(SITE_HEADER)
    out = cmp.blank_site_cards(raw)
    assert len(out) == len(raw)
    assert b"12.3456" not in out and b"98.7654" not in out
    cards = [out[i : i + 80] for i in range(0, len(out), 80)]
    old = [raw[i : i + 80] for i in range(0, len(raw), 80)]
    for before, after in zip(old, cards):
        if before[:8].strip() in (b"SITELAT", b"SITELONG"):
            assert after[:10] == before[:10] and after[10:] == b" " * 70
        else:
            assert after == before


def test_blank_site_cards_stops_at_end():
    """Bytes after the END card (data) are never touched, even if they look like a site card."""
    raw = _header(SITE_HEADER) + _card("SITELAT", "1.5") + b"\0" * 2800
    out = cmp.blank_site_cards(raw)
    assert out[-2880:] == raw[-2880:]


def test_blank_file_rewrites_header_in_place(tmp_path):
    path = tmp_path / "a.fit"
    data = bytes(range(256)) * 20
    path.write_bytes(_header(SITE_HEADER) + data)
    cmp.blank_file(path)
    out = path.read_bytes()
    assert b"12.3456" not in out and out.endswith(data) and len(out) == 2880 + len(data)
    assert cmp.read_ra_dec(cmp.read_header(path)) == (271.1, -23.0)


def test_read_ra_dec_missing():
    assert cmp.read_ra_dec(_header([("SIMPLE", "T")])) == (None, None)


def test_sep_arcsec():
    assert cmp.sep_arcsec(10.0, 20.0, 10.0, 20.0) == 0.0
    assert cmp.sep_arcsec(10.0, 20.0, 10.0, 20.0 + 1 / 60) == pytest.approx(60.0)


def test_frame_keys_use_folder_only_on_collision():
    keys = cmp.frame_keys([("Unknown", "a.fit"), ("Unknown_sub", "a.fit"), ("Unknown", "b.fit"), ("", "c.fit")])
    assert keys == {
        ("Unknown", "a.fit"): "Unknown/a.fit",
        ("Unknown_sub", "a.fit"): "Unknown_sub/a.fit",
        ("Unknown", "b.fit"): "b.fit",
        ("", "c.fit"): "c.fit",
    }


def _ok(ra, dec, t_solve=500.0, t_load=0.0):
    return {"ok": True, "ra_deg": ra, "dec_deg": dec, "t_solve_ms": t_solve, "t_load_ms": t_load}


def test_summarise_counts_false_solves():
    expected = {"good": {"ra_deg": 100.0, "dec_deg": 10.0}, "false": {"ra_deg": 100.0, "dec_deg": 10.0}, "noref": None}
    freestar = {
        "good": _ok(100.0, 10.0 + 5 / 3600, t_load=900.0),
        "false": _ok(100.0, 10.0 + 2 / 60),
        "noref": _ok(50.0, 50.0),
    }
    s = cmp.summarise(expected, freestar, {})
    assert s["frames"] == 3
    assert s["reference_solves"] == 2
    assert s["freestar_solves"] == 3
    assert s["within_10_arcsec"] == 1
    assert s["false_solves"] == 1
    assert s["between_10_arcsec_and_1_arcmin"] == 0
    assert s["freestar_solves_without_reference"] == 1


def test_summarise_failures_by_reason_and_timing():
    expected = {"a": {"ra_deg": 1.0, "dec_deg": 1.0}, "b": {"ra_deg": 2.0, "dec_deg": 2.0}, "c": None}
    freestar = {
        "a": _ok(1.0, 1.0, t_solve=100.0, t_load=800.0),
        "b": {"ok": False, "reason": "no_match", "t_solve_ms": 4000.0, "t_load_ms": 0.0},
        "c": {"ok": False, "reason": "too_few_stars", "t_solve_ms": 0.0, "t_load_ms": 0.0},
    }
    header = {"a": {"ra_deg": 1.0, "dec_deg": 1.0 + 0.5 / 60}}
    s = cmp.summarise(expected, freestar, header)
    assert s["missed_reference_solves"] == 1
    assert s["freestar_failures"] == {"no_match": 1, "too_few_stars": 1}
    assert s["t_solve_ms"]["median"] == 100.0 and s["t_solve_ms"]["n"] == 1
    assert s["t_load_ms"]["median"] == 800.0
    assert s["header_vs_solve_arcmin"]["median"] == pytest.approx(0.5, rel=1e-6)
    assert s["header_vs_solve_arcmin"]["max"] == pytest.approx(0.5, rel=1e-6)


def _floats(obj):
    if isinstance(obj, float):
        yield obj
    elif isinstance(obj, dict):
        for k, v in obj.items():
            yield from _floats(k)
            yield from _floats(v)
    elif isinstance(obj, (list, tuple)):
        for v in obj:
            yield from _floats(v)


def test_report_has_no_coordinates():
    expected = {f"f{i}": {"ra_deg": 12.3456 + i, "dec_deg": -45.678 + i} for i in range(5)}
    freestar = {f"f{i}": _ok(12.3456 + i, -45.678 + i + 1 / 3600) for i in range(5)}
    header = {f"f{i}": {"ra_deg": 12.4 + i, "dec_deg": -45.6 + i} for i in range(5)}
    s = cmp.summarise(expected, freestar, header)
    coords = {v for d in (expected, header) for e in d.values() for v in e.values()}
    coords |= {f[k] for f in freestar.values() for k in ("ra_deg", "dec_deg")}
    assert not coords & set(_floats(s))
    text = json.dumps(s)
    assert not any(f"f{i}" in text for i in range(5))  # no file names either


def test_size_hint_from_field_width():
    lo, hi = cmp.arcsec_per_pixel_range(1080)
    assert lo == pytest.approx(0.6 * 3600 / 1080) and hi == pytest.approx(0.85 * 3600 / 1080)


def test_extract_stars_finds_brightest_in_original_pixels():
    np = pytest.importorskip("numpy")
    pytest.importorskip("sep")
    rng = np.random.default_rng(1)
    img = rng.normal(1000.0, 10.0, (1920, 1080))
    yy, xx = np.mgrid[0:1920, 0:1080]
    spots = [(200.5, 300.5, 5000.0), (800.5, 1500.5, 20000.0), (540.5, 960.5, 10000.0)]
    for x, y, peak in spots:
        img += peak * np.exp(-((xx - x) ** 2 + (yy - y) ** 2) / (2 * 2.0**2))
    stars = cmp.extract_stars(img.astype(np.uint16), limit=2)
    assert len(stars) == 2
    assert stars[0] == pytest.approx((800.5, 1500.5), abs=0.3)
    assert stars[1] == pytest.approx((540.5, 960.5), abs=0.3)


def test_fetch_copies_blanks_and_indexes(tmp_path):
    def fake_rsync(cmd, **kw):
        import subprocess

        frames = tmp_path / "frames"
        for folder, name, ra in (("Unknown", "a.fit", "10.5"), ("Unknown_sub", "a.fit", "20.5"), ("Unknown", "b.fit", None)):
            (frames / folder).mkdir(parents=True, exist_ok=True)
            cards = SITE_HEADER[:7] + ([("RA", ra), ("DEC", "5.25")] if ra else [])
            (frames / folder / name).write_bytes(_header(cards) + b"\0" * 2880)
        return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

    runner_calls = []

    def run(cmd, **kw):
        runner_calls.append(cmd)
        return fake_rsync(cmd, **kw)

    cmp.fetch("scope", tmp_path, runner=run)
    (cmd,) = runner_calls
    assert cmd[0] == "rsync" and "-e" in cmd and "ssh" in cmd
    assert "scope:/boot/Image/MyWorks/" in cmd and cmd[-1] == f"{tmp_path / 'frames'}/"
    assert "--include=/*/" in cmd and "--include=/*/*.fit" in cmd and cmd[cmd.index("--include=/*/*.fit") + 1] == "--exclude=*"
    for f in (tmp_path / "frames").rglob("*.fit"):
        data = f.read_bytes()
        assert b"12.3456" not in data and b"98.7654" not in data
    index = json.loads((tmp_path / "frames-index.json").read_text())
    assert index == [
        {"file": "Unknown/a.fit", "ra_deg": 10.5, "dec_deg": 5.25},
        {"file": "Unknown_sub/a.fit", "ra_deg": 20.5, "dec_deg": 5.25},
    ]


def test_fetch_blanks_even_when_copy_fails(tmp_path):
    import subprocess

    def run(cmd, **kw):
        (tmp_path / "frames" / "Unknown").mkdir(parents=True)
        (tmp_path / "frames" / "Unknown" / "a.fit").write_bytes(_header(SITE_HEADER))
        return subprocess.CompletedProcess(cmd, 23, stdout="", stderr="")

    with pytest.raises(SystemExit):
        cmp.fetch("scope", tmp_path, runner=run)
    assert b"12.3456" not in (tmp_path / "frames" / "Unknown" / "a.fit").read_bytes()


def test_reference_writes_expected(tmp_path):
    frames = tmp_path / "frames"
    frames.mkdir()
    (frames / "a.fit").write_bytes(_header(SITE_HEADER))
    (frames / "b.fit").write_bytes(_header(SITE_HEADER))
    (frames / "c.fit").write_bytes(_header(SITE_HEADER[:5]))  # no RA/DEC: no hint, not run
    calls = []

    def solve(path, ra, dec):
        calls.append((path.name, ra, dec))
        return (1.25, 2.5) if path.name == "a.fit" else None

    out = tmp_path / "expected.json"
    lines = []
    results = cmp.reference(frames, out, solve=solve, log=lines.append)
    assert json.loads(out.read_text()) == {"a.fit": {"ra_deg": 1.25, "dec_deg": 2.5}, "b.fit": None, "c.fit": None}
    assert calls == [("a.fit", 271.1, -23.0), ("b.fit", 271.1, -23.0)]
    assert [s for s, _ in results] == [True, False]
    assert not any("271.1" in x or "1.25" in x or "a.fit" in x for x in lines)

    cmp.reference(frames, out, solve=solve, solved_only=True, log=lines.append)
    assert json.loads(out.read_text()) == {"a.fit": {"ra_deg": 1.25, "dec_deg": 2.5}}


def test_run_tags_lines_with_folder(tmp_path):
    import subprocess

    stdout = (
        "#freestar-dir Unknown\n"
        '{"ok": true, "file": "a.fit", "ra_deg": 1.0, "dec_deg": 2.0, "t_solve_ms": 5.0, "t_load_ms": 9.0}\n'
        "#freestar-dir Unknown_sub\n"
        '{"ok": false, "file": "a.fit", "reason": "no_match", "t_solve_ms": 5.0, "t_load_ms": 0.0}\n'
    )
    calls = []

    def run(cmd, **kw):
        calls.append(cmd)
        return subprocess.CompletedProcess(cmd, 0, stdout=stdout, stderr="")

    cmp.run_remote("scope", "/boot/Image/MyWorks", tmp_path, runner=run)
    (cmd,) = calls
    assert cmd[:2] == ["ssh", "scope"]
    assert "/usr/lib/freestar/freestar-solve" in cmd[-1] and "/boot/Image/MyWorks" in cmd[-1]
    lines = [json.loads(x) for x in (tmp_path / "freestar.jsonl").read_text().splitlines()]
    assert [(x["dir"], x["file"], x["ok"]) for x in lines] == [("Unknown", "a.fit", True), ("Unknown_sub", "a.fit", False)]
    assert cmp.load_freestar(tmp_path / "freestar.jsonl").keys() == {"Unknown/a.fit", "Unknown_sub/a.fit"}


def test_run_fails_on_ssh_error(tmp_path):
    import subprocess

    def run(cmd, **kw):
        return subprocess.CompletedProcess(cmd, 255, stdout="", stderr="")

    with pytest.raises(SystemExit):
        cmp.run_remote("scope", "/boot/Image/MyWorks", tmp_path, runner=run)


def test_reference_survives_bad_frames(tmp_path):
    """A truncated file, a solver exception: each is recorded as not solved and the rest still lands in the file."""
    frames = tmp_path / "frames"
    frames.mkdir()
    (frames / "a.fit").write_bytes(_header(SITE_HEADER))
    (frames / "b.fit").write_bytes(_header(SITE_HEADER)[:1000])  # truncated: no END card
    (frames / "c.fit").write_bytes(_header(SITE_HEADER))
    (frames / "d.fit").write_bytes(_header(SITE_HEADER))

    def solve(path, ra, dec):
        if path.name == "c.fit":
            raise RuntimeError("sep: internal pixel buffer full in c.fit")
        return (1.25, 2.5)

    out = tmp_path / "expected.json"
    lines = []
    results = cmp.reference(frames, out, solve=solve, log=lines.append)
    assert json.loads(out.read_text()) == {
        "a.fit": {"ra_deg": 1.25, "dec_deg": 2.5},
        "b.fit": None,
        "c.fit": None,
        "d.fit": {"ra_deg": 1.25, "dec_deg": 2.5},
    }
    assert sum(s for s, _ in results) == 2
    text = "\n".join(lines)
    assert "skipped 2 frames: RuntimeError 1, ValueError 1" in text
    assert "c.fit" not in text and "buffer" not in text and "271.1" not in text


def test_reference_writes_what_solved_before_an_interrupt(tmp_path):
    frames = tmp_path / "frames"
    frames.mkdir()
    for n in ("a.fit", "b.fit"):
        (frames / n).write_bytes(_header(SITE_HEADER))

    def solve(path, ra, dec):
        if path.name == "b.fit":
            raise KeyboardInterrupt
        return (1.25, 2.5)

    out = tmp_path / "expected.json"
    with pytest.raises(KeyboardInterrupt):
        cmp.reference(frames, out, solve=solve, solved_only=True, log=lambda _: None)
    assert json.loads(out.read_text()) == {"a.fit": {"ra_deg": 1.25, "dec_deg": 2.5}}


def test_reference_keeps_the_previous_expected_file(tmp_path):
    frames = tmp_path / "frames"
    frames.mkdir()
    (frames / "a.fit").write_bytes(_header(SITE_HEADER))
    out = tmp_path / "expected.json"
    out.write_text('{"good": {"ra_deg": 1.0, "dec_deg": 2.0}}\n')

    cmp.reference(frames, out, solve=lambda p, ra, dec: (3.0, 4.0), log=lambda _: None)

    assert json.loads(out.read_text()) == {"a.fit": {"ra_deg": 3.0, "dec_deg": 4.0}}
    assert json.loads((tmp_path / "expected.json.prev").read_text()) == {"good": {"ra_deg": 1.0, "dec_deg": 2.0}}


def test_the_remote_script_fails_when_the_solver_is_missing_rather_than_exiting_0():
    script = cmp.remote_script("/boot/Image/MyWorks")
    assert f"[ -x {cmp.FREESTAR_SOLVE} ]" in script
    assert script.index("[ -x") < script.index("for d in")
    assert "exit 3" in script  # a nonzero ssh exit is what run_remote turns into an error


def test_fetch_deletes_copies_it_cannot_blank(tmp_path):
    import subprocess

    def run(cmd, **kw):
        d = tmp_path / "frames" / "Unknown"
        d.mkdir(parents=True)
        (d / "good.fit").write_bytes(_header(SITE_HEADER) + b"\0" * 2880)
        (d / "cut.fit").write_bytes(_header(SITE_HEADER)[:1000])  # cut off before END: cannot be blanked safely
        return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

    lines = []
    cmp.fetch("scope", tmp_path, runner=run, log=lines.append)
    left = sorted(p.name for p in (tmp_path / "frames").rglob("*.fit"))
    assert left == ["good.fit"]
    assert b"12.3456" not in (tmp_path / "frames" / "Unknown" / "good.fit").read_bytes()
    assert any("deleted 1" in x for x in lines)
    assert json.loads((tmp_path / "frames-index.json").read_text()) == [{"file": "good.fit", "ra_deg": 271.1, "dec_deg": -23.0}]


def _fake_gaia(monkeypatch, results):
    """An astroquery.gaia stand-in whose queries return `results` in turn (an Exception is raised instead)."""
    import sys
    import types

    calls = []

    class Job:
        def __init__(self, r):
            self.r = r

        def get_results(self):
            if isinstance(self.r, Exception):
                raise self.r
            return self.r

    class Gaia:
        ROW_LIMIT = 0

        @staticmethod
        def launch_job_async(query):
            calls.append(query)
            return Job(results.pop(0))

    pkg = types.ModuleType("astroquery")
    mod = types.ModuleType("astroquery.gaia")
    mod.Gaia = Gaia
    monkeypatch.setitem(sys.modules, "astroquery", pkg)
    monkeypatch.setitem(sys.modules, "astroquery.gaia", mod)
    monkeypatch.setattr(bt.time, "sleep", lambda s: None)
    monkeypatch.setattr(bt, "cone_pixels", lambda ra, dec: [5])
    return calls


def test_a_possibly_truncated_gaia_answer_is_a_tile_build_error_not_a_system_exit(monkeypatch):
    _fake_gaia(monkeypatch, [[{"ra": 0.0, "dec": 0.0}] * 2000])
    with pytest.raises(bt.TileBuildError, match="2000 rows"):
        bt.query_gaia(0.0, 0.0, log=lambda _: None)


def test_the_gaia_retry_covers_network_errors_only(monkeypatch):
    calls = _fake_gaia(monkeypatch, [OSError("HTTP 500"), OSError("HTTP 500"), []])
    assert bt.query_gaia(0.0, 0.0, log=lambda _: None) == []
    assert len(calls) == 3
    _fake_gaia(monkeypatch, [KeyError("a bug, not the network")])
    with pytest.raises(KeyError):
        bt.query_gaia(0.0, 0.0, log=lambda _: None)


def test_main_builds_each_named_tile_once_in_order_and_reports_a_build_error(monkeypatch, tmp_path, capsys):
    built = []
    monkeypatch.setattr(bt, "build_tile", lambda out, t, log=print: built.append(t))
    assert bt.main(["--out", str(tmp_path), "--tile", "n8-0009", "n8-0003", "n8-0009"]) == 0
    assert built == ["n8-0003", "n8-0009"]

    def boom(out, t, log=print):
        raise bt.TileBuildError(f"{t}: Gaia returned no stars")

    monkeypatch.setattr(bt, "build_tile", boom)
    assert bt.main(["--out", str(tmp_path), "--tile", "n8-0003"]) == 1
    assert "no stars" in capsys.readouterr().err
