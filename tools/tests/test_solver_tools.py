"""The star-database tile builder (tools/solver/build_tiles.py): tiling, catalogue lines and the tile index. No network."""
import json
import math
import random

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


def test_tile_centre_contains_its_pixel():
    rng = random.Random(4)
    for _ in range(50):
        ra = rng.uniform(0.0, 360.0)
        dec = math.degrees(math.asin(rng.uniform(-1.0, 1.0)))
        cra, cdec = bt.tile_centre(bt.tile_for(ra, dec))
        assert isinstance(cra, float) and isinstance(cdec, float)
        assert angular_sep(ra, dec, cra, cdec) + 0.75 <= bt.TILE_RADIUS_DEG


def test_tile_radius_covers_every_pixel_corner():
    """No pixel's corner is farther from its centre than radius - half field, so every in-pixel field fits the cone."""
    worst = 0.0
    for pix in range(HP.npix):
        cra, cdec = bt.tile_centre("n8-%04d" % pix)
        lon, lat = HP.boundaries_lonlat([pix], step=4)
        for blon, blat in zip(lon.deg[0], lat.deg[0]):
            worst = max(worst, angular_sep(cra, cdec, float(blon), float(blat)))
    assert worst + 0.75 <= bt.TILE_RADIUS_DEG


def test_tyc_line_format():
    row = {
        "phot_g_mean_mag": 8.07911,
        "ra": 267.0510735915775,
        "dec": -28.762904290296667,
        "pmra": 2.462211139278065,
        "pmdec": 1.8364138721434595,
    }
    assert bt.write_tyc_lines([row]) == [
        " |1 1 1| | | |8.07911| | |267.0510735915775|-28.762904290296667| | |2.462211139278065|1.8364138721434595"
    ]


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
        ra0, dec0 = bt.tile_centre(tile)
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
    assert (t["ra_deg"], t["dec_deg"]) == bt.tile_centre("n8-0001")
    assert t["radius_deg"] == bt.TILE_RADIUS_DEG == 8.5 and t["file"] == "n8-0001.npz"


def test_attribution_written(tmp_path):
    bt.write_attribution(tmp_path)
    text = (tmp_path / "GAIA-ATTRIBUTION.txt").read_text()
    assert "Gaia DR3, licensed CC BY-SA 3.0 IGO." in text
    assert "European Space Agency (ESA) mission Gaia" in text
