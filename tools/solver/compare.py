"""Compares freestar-solve with astrometry.net on the frames the Seestar saved.

    python -m solver.compare fetch --host H --out SCRATCH
    python -m solver.compare reference --frames SCRATCH/frames [--out FILE] [--solved-only] [--cache DIR]
    python -m solver.compare run --host H --frames-dir ON_UNIT_DIR --scratch SCRATCH
    python -m solver.compare report --scratch SCRATCH

Privacy: the frames carry the site position in SITELAT and SITELONG. fetch blanks those cards in every copy; nothing
here reads, prints or logs their values. Header RA/DEC and solved positions go only to files in SCRATCH and to
astrometry.net's position hint, never to the terminal: the report prints counts, statistics and separations. See README.md.
"""
import argparse
import json
import math
import os
import shlex
import statistics
import subprocess
import sys
import tempfile
import time
from collections import Counter
from pathlib import Path

from solver.build_tiles import angular_sep_deg

MYWORKS = "/boot/Image/MyWorks"
FREESTAR_SOLVE = "/usr/lib/freestar/freestar-solve"
SITE_KEYS = (b"SITELAT", b"SITELONG")
CARD = 80
BLOCK = 2880
GOOD_ARCSEC = 10.0
FALSE_ARCSEC = 60.0
DIR_MARK = "#freestar-dir "


# --- FITS headers -----------------------------------------------------------------------------------------------------


def _cards(header_bytes: bytes):
    """(offset, keyword) of each 80-byte card up to and including END."""
    for off in range(0, len(header_bytes) - CARD + 1, CARD):
        key = header_bytes[off : off + 8].rstrip()
        yield off, key
        if key == b"END":
            return


def blank_site_cards(header_bytes: bytes) -> bytes:
    """The header with the value (and comment) of every SITELAT and SITELONG card replaced by spaces. The keyword and
    '= ' stay, every card keeps its 80 bytes, and nothing after the END card is touched."""
    out = bytearray(header_bytes)
    for off, key in _cards(header_bytes):
        if key in SITE_KEYS:
            out[off + 10 : off + CARD] = b" " * (CARD - 10)
    return bytes(out)


def read_header(path: Path) -> bytes:
    """The primary header's blocks, up to the block holding END."""
    raw = bytearray()
    with open(path, "rb") as f:
        while True:
            block = f.read(BLOCK)
            if len(block) < BLOCK:
                raise ValueError(f"{Path(path).name}: no END card")
            start = len(raw)
            raw += block
            if any(key == b"END" for off, key in _cards(bytes(raw)) if off >= start):
                return bytes(raw)


def blank_file(path: Path) -> None:
    """Blanks the site cards of a FITS file in place; the file keeps its size and modification time."""
    st = os.stat(path)
    header = read_header(path)
    blanked = blank_site_cards(header)
    if blanked != header:
        with open(path, "r+b") as f:
            f.write(blanked)
        os.utime(path, ns=(st.st_atime_ns, st.st_mtime_ns))


def _real(card: bytes):
    value = card[10:].split(b"/", 1)[0].strip()
    try:
        return float(value)
    except ValueError:
        return None


def read_ra_dec(header_bytes: bytes):
    """(RA, DEC) in degrees from the header, None for a missing one. Only these two cards' values are decoded."""
    ra = dec = None
    for off, key in _cards(header_bytes):
        if key == b"RA":
            ra = _real(header_bytes[off : off + CARD])
        elif key == b"DEC":
            dec = _real(header_bytes[off : off + CARD])
    return ra, dec


# --- Keys and statistics ----------------------------------------------------------------------------------------------


def sep_arcsec(ra1: float, dec1: float, ra2: float, dec2: float) -> float:
    return angular_sep_deg(ra1, dec1, ra2, dec2) * 3600.0


def frame_keys(pairs) -> dict:
    """{(folder, basename): key}: the basename, or folder/basename when the basename appears in more than one folder.
    freestar-solve reports basenames only, so every result is matched through this."""
    pairs = list(pairs)
    names = Counter(name for _, name in set(pairs))
    return {(d, n): (f"{d}/{n}" if names[n] > 1 and d else n) for d, n in pairs}


def _stats(values, with_p95=False) -> dict:
    values = sorted(values)
    out = {"n": len(values), "median": statistics.median(values) if values else None, "max": values[-1] if values else None}
    if with_p95:
        out["p95"] = values[max(0, math.ceil(0.95 * len(values)) - 1)] if values else None
    return out


def summarise(expected: dict, freestar: dict, header: dict) -> dict:
    """Counts and statistics only: never a position or a file name.

    expected: {key: {"ra_deg", "dec_deg"} | None} (astrometry.net); freestar: {key: freestar-solve line};
    header: {key: {"ra_deg", "dec_deg"}} (the frame's own RA/DEC)."""
    within = between = false = without_ref = missed = 0
    seps = []
    for key, ref in expected.items():
        got = freestar.get(key)
        if ref is not None and not (got and got.get("ok")):
            missed += 1
    for key, got in freestar.items():
        if not got.get("ok"):
            continue
        ref = expected.get(key)
        if ref is None:
            without_ref += 1
            continue
        s = sep_arcsec(got["ra_deg"], got["dec_deg"], ref["ra_deg"], ref["dec_deg"])
        seps.append(s)
        if s <= GOOD_ARCSEC:
            within += 1
        elif s > FALSE_ARCSEC:
            false += 1
        else:
            between += 1
    solved = [g for g in freestar.values() if g.get("ok")]
    header_seps = [
        sep_arcsec(g["ra_deg"], g["dec_deg"], header[k]["ra_deg"], header[k]["dec_deg"]) / 60.0
        for k, g in freestar.items()
        if g.get("ok") and k in header
    ]
    return {
        "frames": len(set(expected) | set(freestar)),
        "reference_solves": sum(1 for r in expected.values() if r is not None),
        "freestar_results": len(freestar),
        "freestar_solves": len(solved),
        "within_10_arcsec": within,
        "between_10_arcsec_and_1_arcmin": between,
        "false_solves": false,
        "freestar_solves_without_reference": without_ref,
        "missed_reference_solves": missed,
        "freestar_failures": dict(sorted(Counter(g.get("reason") for g in freestar.values() if not g.get("ok")).items())),
        "solve_vs_reference_arcsec": _stats(seps),
        "t_solve_ms": _stats([g["t_solve_ms"] for g in solved], with_p95=True),
        "t_load_ms": _stats([g["t_load_ms"] for g in freestar.values() if g.get("t_load_ms", 0) > 0]),
        "header_vs_solve_arcmin": _stats(header_seps),
    }


# --- fetch ------------------------------------------------------------------------------------------------------------


def _local_frames(frames_dir: Path) -> list:
    """(folder, basename, path) of every .fit directly in frames_dir or one folder down, sorted."""
    frames_dir = Path(frames_dir)
    found = [("", p.name, p) for p in frames_dir.glob("*.fit")]
    found += [(p.parent.name, p.name, p) for p in frames_dir.glob("*/*.fit")]
    return sorted(found)


def blank_all(frames_dir: Path, log=print) -> None:
    """Blanks the site cards of every frame in frames_dir. A copy that cannot be blanked (cut off before END,
    unreadable) is deleted, so no copy keeps its site values; one that cannot even be deleted stops the run."""
    blanked, deleted, stuck = 0, Counter(), 0
    for _, _, path in _local_frames(frames_dir):
        try:
            blank_file(path)
            blanked += 1
        except Exception as e:
            try:
                path.unlink()
                deleted[type(e).__name__] += 1
            except OSError:
                stuck += 1
    tally = ", ".join(f"{k} {v}" for k, v in sorted(deleted.items()))
    note = f"; deleted {sum(deleted.values())} copies that could not be blanked: {tally}" if deleted else ""
    log(f"blanked the site cards in {blanked} frames{note}")
    if stuck:
        raise SystemExit(f"{stuck} copies could be neither blanked nor deleted under {frames_dir}; remove them by hand")


def fetch(host: str, out: Path, runner=subprocess.run, source: str = MYWORKS, log=print) -> None:
    """Copies SOURCE/*/*.fit to OUT/frames/<folder>/, blanks the site cards in every copy (also after a failed copy),
    and writes OUT/frames-index.json: [{"file": key, "ra_deg", "dec_deg"}] for every frame with both values."""
    out = Path(out)
    frames = out / "frames"
    frames.mkdir(parents=True, exist_ok=True)
    cmd = [
        "rsync", "-a", "-e", "ssh",
        "--include=/*/", "--include=/*/*.fit", "--exclude=*",
        f"{host}:{source.rstrip('/')}/", f"{frames}/",
    ]  # fmt: skip
    try:
        result = runner(cmd)
    finally:
        blank_all(frames, log=log)
    if result.returncode != 0:
        raise SystemExit(f"rsync exited {result.returncode}")
    local = _local_frames(frames)
    keys = frame_keys((d, n) for d, n, _ in local)
    index = []
    for d, n, path in local:
        ra, dec = read_ra_dec(read_header(path))
        if ra is not None and dec is not None:
            index.append({"file": keys[(d, n)], "ra_deg": ra, "dec_deg": dec})
    (out / "frames-index.json").write_text(json.dumps(index, indent=1) + "\n")
    log(f"{len(local)} frames, {len(index)} with RA/DEC; wrote {out / 'frames-index.json'}")


# --- reference (astrometry.net) ---------------------------------------------------------------------------------------

FIELD_WIDTH_DEG = (0.6, 0.85)  # the frame's 1080-pixel width
POSITION_RADIUS_DEG = 5.0
INDEX_SCALES = {7, 8, 9, 10}  # series 4100 index files 4107-4110: quads of about 22 to 85 arcmin
STAR_LIMIT = 100
DETECT_SIGMA = 5.0
CPU_LIMIT_S = 60.0
DEFAULT_CACHE = Path(tempfile.gettempdir()) / "freestar-astrometry-cache"


def arcsec_per_pixel_range(width_px: int = 1080):
    """(lower, upper) original-pixel scale for a field FIELD_WIDTH_DEG wide."""
    return FIELD_WIDTH_DEG[0] * 3600 / width_px, FIELD_WIDTH_DEG[1] * 3600 / width_px


def extract_stars(image, limit: int = STAR_LIMIT) -> list:
    """The brightest `limit` sources as (x, y) in original 0-based pixels, brightest first. The raw Bayer frame is
    binned 2x2 into superpixels (one per colour quad), background-subtracted with sep and extracted at DETECT_SIGMA;
    a superpixel centroid c maps to 2c + 0.5 in original pixels. Independent of freestar-solve's own extractor."""
    import numpy as np
    import sep

    h, w = image.shape[0] // 2 * 2, image.shape[1] // 2 * 2
    a = np.asarray(image[:h, :w], dtype=np.float64)
    binned = np.ascontiguousarray(a[0::2, 0::2] + a[0::2, 1::2] + a[1::2, 0::2] + a[1::2, 1::2])
    bkg = sep.Background(binned)
    data = binned - bkg
    objects = sep.extract(data, DETECT_SIGMA, err=bkg.globalrms)
    order = np.argsort(objects["flux"])[::-1][:limit]
    return [(2 * float(objects["x"][i]) + 0.5, 2 * float(objects["y"][i]) + 0.5) for i in order]


class AstrometrySolver:
    """astrometry.net through the `astrometry` package (PyPI), with series 4100 index files 4107-4110 cached in
    cache_dir (downloaded from data.astrometry.net when missing). Call it as solve(path, ra, dec) -> (ra, dec) | None:
    the sky position of the image center."""

    def __init__(self, cache_dir: Path = DEFAULT_CACHE):
        import astrometry

        self._astrometry = astrometry
        files = astrometry.series_4100.index_files(cache_directory=Path(cache_dir), scales=INDEX_SCALES)
        self._solver = astrometry.Solver(files)

    def __call__(self, path: Path, ra: float, dec: float):
        import numpy as np
        from astropy.io import fits

        am = self._astrometry
        with fits.open(path, memmap=False) as hdul:
            image = np.asarray(hdul[0].data)
        stars = extract_stars(image)
        if len(stars) < 4:
            return None
        height, width = image.shape
        lo, hi = arcsec_per_pixel_range(width)
        deadline = time.monotonic() + CPU_LIMIT_S
        solution = self._solver.solve(
            stars=stars,
            size_hint=am.SizeHint(lower_arcsec_per_pixel=lo, upper_arcsec_per_pixel=hi),
            position_hint=am.PositionHint(ra_deg=ra, dec_deg=dec, radius_deg=POSITION_RADIUS_DEG),
            solution_parameters=am.SolutionParameters(
                logodds_callback=lambda _: am.Action.STOP if time.monotonic() > deadline else am.Action.CONTINUE,
            ),
        )
        if not solution.has_match():
            return None
        # The package's WCS reads the star positions it was given as FITS (1-based) pixel coordinates: matched stars
        # project back onto our 0-based positions with origin 1 (median 0.67 px on a fixture frame, 1.47 px with
        # origin 0). So the 0-based image center is evaluated with origin 1.
        wcs = solution.best_match().astropy_wcs()
        ra_c, dec_c = wcs.all_pix2world([[(width - 1) / 2, (height - 1) / 2]], 1)[0]
        return float(ra_c) % 360.0, float(dec_c)


def reference(frames_dir: Path, out: Path, solve=None, cache_dir: Path = DEFAULT_CACHE, solved_only=False, log=print):
    """Solves each frame with astrometry.net (the frame's own RA/DEC as the position hint) and writes
    {key: {"ra_deg", "dec_deg"} | None} to OUT (with solved_only, the unsolved frames are left out). Returns
    [(solved, seconds)] for the frames it ran. Prints only frame numbers, outcomes and times."""
    local = _local_frames(frames_dir)
    keys = frame_keys((d, n) for d, n, _ in local)
    out = Path(out)
    if out.exists():  # a failed or interrupted rerun must not cost the last good reference
        out.replace(out.with_name(out.name + ".prev"))
    expected, results, skipped = {}, [], Counter()
    try:
        for i, (d, n, path) in enumerate(local, 1):
            key = keys[(d, n)]
            expected[key] = None
            t0 = time.monotonic()
            try:
                ra, dec = read_ra_dec(read_header(path))
                if ra is None or dec is None:
                    log(f"frame {i}/{len(local)}: no RA/DEC in the header, skipped")
                    continue
                if solve is None:
                    solve = AstrometrySolver(cache_dir)
                center = solve(path, ra, dec)
            except Exception as e:  # one odd frame (truncated, not 2-D, sep overflow, solver error) must not stop it
                # Only the class: a message may name the file.
                skipped[type(e).__name__] += 1
                log(f"frame {i}/{len(local)}: skipped ({type(e).__name__})")
                continue
            dt = time.monotonic() - t0
            if center is not None:
                expected[key] = {"ra_deg": center[0], "dec_deg": center[1]}
            results.append((center is not None, dt))
            log(f"frame {i}/{len(local)}: {'solved' if center is not None else 'not solved'} in {dt:.1f} s")
    finally:
        written = {k: v for k, v in expected.items() if v is not None} if solved_only else expected
        Path(out).write_text(json.dumps(written, indent=1) + "\n")
        if skipped:
            tally = ", ".join(f"{k} {v}" for k, v in sorted(skipped.items()))
            log(f"skipped {sum(skipped.values())} frames: {tally}")
        log(f"{sum(s for s, _ in results)} of {len(local)} frames solved; wrote {out}")
    return results


# --- run (freestar-solve on the unit) ---------------------------------------------------------------------------------


def remote_script(frames_dir: str) -> str:
    """Runs freestar-solve once on frames_dir/*.fit and once per folder below it, each run after a marker line naming
    its folder (freestar-solve reports basenames only). It only reads the frames."""
    d = shlex.quote(frames_dir.rstrip("/"))
    solve = shlex.quote(FREESTAR_SOLVE)
    return (
        f'[ -x {solve} ] || {{ echo "freestar-solve is not installed" >&2; exit 3; }}; '
        f'for d in {d}/ {d}/*/; do '
        f'set -- "$d"*.fit; [ -e "$1" ] || continue; '
        f'if [ "$d" = {d}/ ]; then echo "{DIR_MARK}"; else echo "{DIR_MARK}$(basename "$d")"; fi; '
        f'{solve} "$@"; '
        f'done; exit 0'
    )


def run_remote(host: str, frames_dir: str, scratch: Path, runner=subprocess.run, log=print) -> None:
    """Runs freestar-solve over ssh and stores its lines, each tagged with its folder ("dir"), in
    SCRATCH/freestar.jsonl. Its stderr goes to SCRATCH/freestar-stderr.txt, not the terminal."""
    scratch = Path(scratch)
    scratch.mkdir(parents=True, exist_ok=True)
    result = runner(["ssh", host, remote_script(frames_dir)], capture_output=True, text=True)
    (scratch / "freestar-stderr.txt").write_text(result.stderr or "")
    if result.returncode != 0:
        raise SystemExit(f"ssh exited {result.returncode} (stderr in {scratch / 'freestar-stderr.txt'})")
    folder, lines = "", []
    for line in result.stdout.splitlines():
        if line.startswith(DIR_MARK):
            folder = line[len(DIR_MARK) :].strip()
        elif line.startswith("{"):
            item = json.loads(line)
            item["dir"] = folder
            lines.append(item)
    (scratch / "freestar.jsonl").write_text("".join(json.dumps(x) + "\n" for x in lines))
    log(f"{len(lines)} results, {sum(1 for x in lines if x.get('ok'))} solved; wrote {scratch / 'freestar.jsonl'}")


def load_freestar(path: Path) -> dict:
    items = [json.loads(x) for x in Path(path).read_text().splitlines() if x.strip()]
    keys = frame_keys((x.get("dir", ""), x["file"]) for x in items)
    return {keys[(x.get("dir", ""), x["file"])]: x for x in items}


# --- report -----------------------------------------------------------------------------------------------------------


def report(scratch: Path, expected_path: Path = None, log=print) -> dict:
    scratch = Path(scratch)
    expected = json.loads(Path(expected_path or scratch / "expected.json").read_text())
    freestar = load_freestar(scratch / "freestar.jsonl")
    index = scratch / "frames-index.json"
    header = {e["file"]: e for e in json.loads(index.read_text())} if index.exists() else {}
    summary = summarise(expected, freestar, header)
    log(json.dumps(summary, indent=1))
    return summary


def main(argv=None) -> int:
    p = argparse.ArgumentParser(prog="python -m solver.compare", description=__doc__.split("\n\n")[0])
    sub = p.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("fetch", help="copy the saved frames from the unit and blank their site cards")
    f.add_argument("--host", required=True)
    f.add_argument("--out", required=True, type=Path)
    f.add_argument("--source", default=MYWORKS, help=f"album directory on the unit (default {MYWORKS})")
    r = sub.add_parser("reference", help="solve the frames with astrometry.net")
    r.add_argument("--frames", required=True, type=Path)
    r.add_argument("--out", type=Path, help="default: FRAMES/../expected.json")
    r.add_argument("--solved-only", action="store_true", help="leave unsolved frames out (end_to_end.rs's format)")
    r.add_argument("--cache", type=Path, default=DEFAULT_CACHE, help="index file cache (default %(default)s)")
    u = sub.add_parser("run", help="run freestar-solve on the unit over ssh")
    u.add_argument("--host", required=True)
    u.add_argument("--frames-dir", required=True, help=f"on the unit, e.g. {MYWORKS}")
    u.add_argument("--scratch", required=True, type=Path)
    s = sub.add_parser("report", help="counts and statistics")
    s.add_argument("--scratch", required=True, type=Path)
    s.add_argument("--expected", type=Path, help="default: SCRATCH/expected.json")
    args = p.parse_args(argv)
    if args.cmd == "fetch":
        fetch(args.host, args.out, source=args.source)
    elif args.cmd == "reference":
        reference(
            args.frames,
            args.out or args.frames.resolve().parent / "expected.json",
            cache_dir=args.cache,
            solved_only=args.solved_only,
        )
    elif args.cmd == "run":
        run_remote(args.host, args.frames_dir, args.scratch)
    else:
        report(args.scratch, args.expected)
    return 0


if __name__ == "__main__":
    sys.exit(main())
