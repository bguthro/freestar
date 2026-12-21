"""Builds Freestar's plate-solver star-database tiles from Gaia DR3.

    python -m solver.build_tiles --out DIR (--frames-index FILE | --tile ID ...)

Per tile: query Gaia DR3 (G < 12) in an 8.5-degree cone, write the stars in cedar-solve's tyc_main.dat line format, run
cedar-solve's Tetra3.generate_database on it, and record the tile in DIR/tiles.json. See README.md.
"""
import argparse
import json
import math
import re
import sys
import tempfile
import time
from pathlib import Path

NSIDE = 8
TILE_RADIUS_DEG = 8.5  # worst nside-8 circumradius 7.473 deg (measured) + 0.75 field half-diagonal + margin
MAG_LIMIT = 12.0
FOV_MIN_DEG = 0.6
FOV_MAX_DEG = 1.4
CATALOG = "Gaia DR3"
INDEX_VERSION = 1

GAIA_ATTRIBUTION = (
    "This work has made use of data from the European Space Agency (ESA) mission Gaia "
    "(https://www.cosmos.esa.int/gaia), processed by the Gaia Data Processing and Analysis Consortium (DPAC). "
    "Gaia DR3, licensed CC BY-SA 3.0 IGO.\n"
)

class TileBuildError(Exception):
    """A tile cannot be built (a refused or empty Gaia answer, too many rows, cedar-solve missing). `main` prints it and
    exits 1; library callers can catch it."""


_TILE_ID = re.compile(r"^n8-(\d{4})$")
_HEALPIX = None


def _healpix():
    global _HEALPIX
    if _HEALPIX is None:
        from astropy_healpix import HEALPix

        _HEALPIX = HEALPix(nside=NSIDE, order="nested")
    return _HEALPIX


def tile_number(tile_id: str) -> int:
    m = _TILE_ID.match(tile_id)
    if not m or int(m.group(1)) >= 12 * NSIDE * NSIDE:
        raise ValueError(f"not a tile id: {tile_id!r} (expected n8-0000 .. n8-0767)")
    return int(m.group(1))


def tile_for(ra: float, dec: float) -> str:
    """The id of the nside-8 nested HEALPix pixel holding (ra, dec), in degrees."""
    import astropy.units as u

    return "n8-%04d" % int(_healpix().lonlat_to_healpix(ra * u.deg, dec * u.deg))


def tile_center(tile_id: str) -> tuple[float, float]:
    """The pixel center (ra, dec) in degrees, as plain floats."""
    lon, lat = _healpix().healpix_to_lonlat(tile_number(tile_id))
    return float(lon.deg), float(lat.deg)


def _num(value) -> str:
    """str() of the value as given (keeps float32 magnitudes short), 0.0 for missing, masked or NaN."""
    if value is None or getattr(value, "mask", False) is True or type(value).__name__ == "MaskedConstant":
        return "0.0"
    try:
        if math.isnan(float(value)):
            return "0.0"
    except (TypeError, ValueError):
        return "0.0"
    return str(value)


GAIA_EPOCH = 2016.0
TYC_EPOCH = 1991.25  # the epoch cedar-solve reads tyc_main positions at, before it propagates proper motion forward


def _at_tyc_epoch(row) -> tuple:
    """(ra, dec) in degrees at TYC_EPOCH. Gaia's positions are at GAIA_EPOCH and cedar-solve propagates proper motion
    forward from TYC_EPOCH to the present, so the position is first moved back by the difference. Gaia's `pmra`
    already includes cos(dec). A missing proper motion leaves the position as it is."""
    ra, dec = float(row["ra"]), float(row["dec"])
    pmra, pmdec = float(_num(row["pmra"])), float(_num(row["pmdec"]))
    dt = GAIA_EPOCH - TYC_EPOCH
    cos_dec = math.cos(math.radians(dec))
    if pmra and cos_dec > 1e-6:
        ra = (ra - pmra / cos_dec / 3.6e6 * dt) % 360.0
    dec = max(-90.0, min(90.0, dec - pmdec / 3.6e6 * dt))
    return ra, dec


def write_tyc_lines(rows, tile_number: int = 0) -> list[str]:
    """Rows (Gaia column names) as cedar-solve tyc_main.dat lines. Each row gets a unique uint16 id triple
    (tile_number + 1, row // 65535 + 1, row % 65535 + 1): base 65535, not 65536, so no value reaches 65536 and wraps
    to 0 in tetra3's uint16 id array. A missing proper motion is written as 0.0 so the star is kept
    and never turns into a NaN position."""
    lines = []
    for i, row in enumerate(rows):
        a, b, c = tile_number + 1, i // 65535 + 1, i % 65535 + 1
        ra, dec = _at_tyc_epoch(row)
        lines.append(
            f" |{a} {b} {c}| | | |{_num(row['phot_g_mean_mag'])}| | |{ra}|{dec}| | |"
            f"{_num(row['pmra'])}|{_num(row['pmdec'])}"
        )
    return lines


# Gaia DR3 source_id // 2**35 is the star's level-12 nested HEALPix index, so one nside-8 (level-3) pixel is one
# contiguous source_id range. A range query uses the archive's primary key; the equivalent CONTAINS(POINT, CIRCLE) cone
# query answered HTTP 500 after about 70 s for every cone of 2 to 8.5 degrees on 2026-12-10; both return the same stars.
_SOURCE_ID_PER_PIXEL = 2**35 * 4 ** (12 - 3)


def gaia_pixel_query(pixel: int) -> str:
    """The Gaia DR3 stars brighter than G 12 in one nside-8 nested pixel."""
    lo = pixel * _SOURCE_ID_PER_PIXEL
    hi = (pixel + 1) * _SOURCE_ID_PER_PIXEL - 1
    return (
        "SELECT source_id, ra, dec, phot_g_mean_mag, pmra, pmdec FROM gaiadr3.gaia_source "
        f"WHERE source_id BETWEEN {lo} AND {hi} AND phot_g_mean_mag < 12"
    )


def cone_pixels(ra0: float, dec0: float) -> list[int]:
    """Every nside-8 pixel that may hold a star within TILE_RADIUS_DEG of (ra0, dec0). cone_search_lonlat returns the
    pixels that overlap the disc (checked: no miss in 307,200 points sampled inside and on the edge of all 768 tiles'
    cones); the 0.5-degree widening is a margin on top, it costs only stars that in_cone drops."""
    import astropy.units as u

    hp = _healpix()
    pix = hp.cone_search_lonlat(ra0 * u.deg, dec0 * u.deg, radius=(TILE_RADIUS_DEG + 0.5) * u.deg)
    return sorted(int(p) for p in pix)


def angular_sep_deg(ra1: float, dec1: float, ra2: float, dec2: float) -> float:
    """Great-circle separation in degrees (haversine), the same formula as daemons/solver/src/tiles.rs."""
    d1, d2 = math.radians(dec1), math.radians(dec2)
    h = math.sin((d2 - d1) / 2) ** 2 + math.cos(d1) * math.cos(d2) * math.sin(math.radians(ra2 - ra1) / 2) ** 2
    return math.degrees(2 * math.asin(min(1.0, math.sqrt(h))))


def in_cone(rows, ra0: float, dec0: float) -> list:
    """The rows within TILE_RADIUS_DEG of (ra0, dec0)."""
    return [r for r in rows if angular_sep_deg(float(r["ra"]), float(r["dec"]), ra0, dec0) <= TILE_RADIUS_DEG]


def tiles_for_frames(frames) -> list[str]:
    return sorted({tile_for(float(f["ra_deg"]), float(f["dec_deg"])) for f in frames})


def update_index(out_dir: Path, tile_id: str) -> None:
    """Adds or replaces tile_id's entry in out_dir/tiles.json, keeping the others (sorted by id)."""
    path = Path(out_dir) / "tiles.json"
    tiles = {}
    if path.exists():
        old = json.loads(path.read_text())
        if old.get("version") != INDEX_VERSION:
            raise ValueError(f"{path}: version {old.get('version')!r}, expected {INDEX_VERSION}")
        tiles = {t["id"]: t for t in old.get("tiles", [])}
    ra, dec = tile_center(tile_id)
    tiles[tile_id] = {"id": tile_id, "ra_deg": ra, "dec_deg": dec, "radius_deg": TILE_RADIUS_DEG, "file": f"{tile_id}.npz"}
    index = {
        "version": INDEX_VERSION,
        "catalog": CATALOG,
        "mag_limit": MAG_LIMIT,
        "fov_min_deg": FOV_MIN_DEG,
        "fov_max_deg": FOV_MAX_DEG,
        "tiles": [tiles[k] for k in sorted(tiles)],
    }
    tmp = path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(index, indent=2) + "\n")
    tmp.replace(path)


def write_attribution(out_dir: Path) -> None:
    (Path(out_dir) / "GAIA-ATTRIBUTION.txt").write_text(GAIA_ATTRIBUTION)


def query_gaia(ra0: float, dec0: float, log=print) -> list:
    """The Gaia DR3 stars brighter than G 12 within TILE_RADIUS_DEG of (ra0, dec0): one source_id range query per
    pixel the cone touches, then an exact cone cut here. Only sky regions are sent."""
    from astroquery.gaia import Gaia

    Gaia.ROW_LIMIT = -1
    rows = []
    for pixel in cone_pixels(ra0, dec0):
        for attempt in range(3):
            try:
                result = Gaia.launch_job_async(gaia_pixel_query(pixel)).get_results()
                break
            except OSError as e:  # the archive answers HTTP 500 on transient overload; requests' errors are OSErrors
                if attempt == 2:
                    raise
                log(f"pixel {pixel}: {type(e).__name__}, retrying")
                time.sleep(10)
        if len(result) == 2000:
            raise TileBuildError(f"pixel {pixel}: Gaia returned exactly 2000 rows; refusing a possibly truncated result")
        kept = in_cone(result, ra0, dec0)
        log(f"pixel {pixel}: {len(result)} stars, {len(kept)} in the cone")
        rows.extend(kept)
    return rows


def build_tile(out_dir: Path, tile_id: str, log=print) -> dict:
    """Queries Gaia, writes the catalogue, generates out_dir/<tile_id>.npz and records it. Returns build stats."""
    try:
        import tetra3
    except ImportError as e:
        raise TileBuildError(
            "cedar-solve (tetra3) is not installed; it needs Python 3.11 (see tools/solver/README.md)"
        ) from e

    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    number = tile_number(tile_id)
    ra0, dec0 = tile_center(tile_id)
    t0 = time.monotonic()
    rows = query_gaia(ra0, dec0, log=log)
    t_query = time.monotonic() - t0
    if not rows:
        raise TileBuildError(f"{tile_id}: Gaia returned no stars; refusing an empty tile")
    if len(rows) > 65535 * 65535 - 1:
        raise TileBuildError(f"{tile_id}: too many rows for uint16 ids")
    log(f"{tile_id}: center RA {ra0:.4f} Dec {dec0:.4f}, {len(rows)} Gaia stars in {t_query:.0f} s")

    with tempfile.TemporaryDirectory(prefix=f"freestar-{tile_id}-") as work:
        catalogue = Path(work) / "tyc_main.dat"
        catalogue.write_text("\n".join(write_tyc_lines(rows, tile_number=number)) + "\n")
        t1 = time.monotonic()
        t3 = tetra3.Tetra3(load_database=None)
        # A Path (not a str) is saved as given; a str would be saved inside the tetra3 package.
        t3.generate_database(
            max_fov=FOV_MAX_DEG,
            min_fov=FOV_MIN_DEG,
            star_catalog=str(catalogue),
            save_as=out_dir / f"{tile_id}.npz",
        )
        t_gen = time.monotonic() - t1

    update_index(out_dir, tile_id)
    write_attribution(out_dir)
    npz = out_dir / f"{tile_id}.npz"
    stats = {"tile": tile_id, "stars": len(rows), "bytes": npz.stat().st_size, "query_s": t_query, "generate_s": t_gen}
    log(f"{tile_id}: wrote {npz} ({stats['bytes']} bytes), generate {t_gen:.0f} s")
    return stats


def main(argv=None) -> int:
    p = argparse.ArgumentParser(prog="python -m solver.build_tiles", description=__doc__.split("\n\n")[0])
    p.add_argument("--out", required=True, type=Path, help="tile directory (tiles.json, <id>.npz)")
    g = p.add_mutually_exclusive_group(required=True)
    g.add_argument("--frames-index", type=Path, help='JSON list of {"ra_deg", "dec_deg"}; builds every tile they need')
    g.add_argument("--tile", nargs="+", help="tile ids (n8-NNNN)")
    args = p.parse_args(argv)
    if args.frames_index:
        tiles = tiles_for_frames(json.loads(args.frames_index.read_text()))
    else:
        for t in args.tile:
            tile_number(t)
        tiles = sorted(set(args.tile))
    try:
        for t in tiles:
            build_tile(args.out, t)
    except TileBuildError as e:
        print(f"build_tiles: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
