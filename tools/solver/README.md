# Solver tools

`build_tiles.py` builds the star-database tiles that `freestar-solve` (`daemons/solver`) loads. Each tile is a
cedar-solve database (`<id>.npz`) built from Gaia DR3 stars brighter than G 12, and it is listed in `tiles.json`
(the format `daemons/solver/src/tiles.rs` reads). The tiles and the Gaia data are build outputs: never commit them.

## Running

cedar-solve 0.5.1 needs `numpy<2` and `Pillow<9`. On 2026-12-10 neither installed on Python 3.13 (Pillow 8.4's setup.py
fails, and numpy 1.26 has no cp313 wheels). 3.11 works, and 3.12 has not been tried. The `solver` extra therefore
installs cedar-solve and numpy only under Python 3.11. To keep the project's own `.venv` out of it, build in a separate
3.11 environment:

    cd tools
    UV_PROJECT_ENVIRONMENT=/some/scratch/venv311 uv run --python 3.11 --extra solver \
        python -m solver.build_tiles --out OUT_DIR --tile n8-0451
    # or: --frames-index frames.json   (a JSON list of {"ra_deg": ..., "dec_deg": ...})

The tests need no network and no cedar-solve:
`uv run --extra dev --extra solver pytest tests/test_solver_tools.py`.

## Tiling

- HEALPix nside 8, nested order: 768 pixels. Tile id `n8-NNNN`, the pixel number in 4 digits.
- Each tile is a cone around the pixel centre with radius 8.5°. The largest nside-8 circumradius is 7.473°, measured
  over all 768 pixels (the pixels near latitude ±41.8° are stretched). Add the 0.75° half-diagonal of the field and a
  margin, and every field whose centre lies in a pixel fits inside that pixel's cone.
  `test_tile_radius_covers_every_pixel_corner` checks this.
- `--frames-index` builds each distinct tile that holds a listed position.

## Per tile

1. Query Gaia DR3 through astroquery (`launch_job_async`, which avoids the 2000-row cap that synchronous jobs have) for
   every star brighter than G 12 within 8.5° of the tile centre. On 2026-12-10 the archive answered HTTP 500 after about
   70 s to the brief's `CONTAINS(POINT(ra, dec), CIRCLE(ra0, dec0, r))` cone query for every radius tried from 2° to
   8.5°, and even 1° took 23 to 37 s (the archive was showing a maintenance notice, so it may have been degraded).
   Either way, the range query below returns the same set of stars. So the builder sends one primary-key range query for
   each nside-8 pixel the cone overlaps, usually 8 to 13 of them: `SELECT source_id, ra, dec, phot_g_mean_mag, pmra,
   pmdec FROM gaiadr3.gaia_source WHERE source_id BETWEEN lo AND hi AND phot_g_mean_mag < 12`. This works because Gaia's
   `source_id // 2**35` is the level-12 nested HEALPix index, so one nside-8 pixel is one contiguous range. The builder
   then keeps only the stars within 8.5° (`in_cone`), which gives the same set the cone query would return. Only sky
   regions are sent. A pixel that returns exactly 2000 rows is refused as possibly truncated, and an empty tile is
   refused.
2. Write the stars in cedar-solve's `tyc_main.dat` line format:
   `" |a b c| | | |G| | |ra|dec| | |pmra|pmdec"`.
   - `a b c` is a unique uint16 triple: `a` = tile number + 1, `b` = row // 65535 + 1, `c` = row % 65535 + 1. Base
     65535 keeps every value at or below 65535. With base 65536, `c` would reach 65536 and wrap to 0 in tetra3's
     uint16 id array.
   - A missing (masked or NaN) proper motion is written as `0.0`. The star is kept, and it can never become a NaN
     position.
3. Run `Tetra3.generate_database(max_fov=1.4, min_fov=0.6, star_catalog=<path>, save_as=<OUT>/<id>.npz)`.

### How the catalogue path is passed

cedar-solve 0.5.1's `Tetra3._build_catalog_path` accepts either a bare name (`'tyc_main'`, which is looked up in the
package directory) or a full path. With a full path, it takes the catalogue type from the file name. So the builder
writes `tyc_main.dat` into a per-tile temporary directory and passes that full path. Nothing is written into
site-packages.

`save_as` is passed as a `pathlib.Path`. Passed as a `str`, cedar-solve would save the file inside its own package
`data/` directory.

### Epoch

cedar-solve treats `tyc_main` positions as epoch 1991.25 and propagates proper motion to the current date. Gaia DR3
positions are epoch 2016.0, so the builder moves each position back by 24.75 years of its proper motion before writing
it (`_at_tyc_epoch`; Gaia's `pmra` already includes cos(dec)), and cedar-solve's forward propagation then lands on the
present. Tiles built before 2026-12-11 (`n8-0009`, `n8-0017`, `n8-0276`) were written without this and carry the
25-year excess: under an arcsecond for most stars brighter than G 12, about 4′ for Barnard's star.

## Outputs in `--out`

- `<id>.npz`: the cedar-solve database.
- `tiles.json`: version 1, catalog `Gaia DR3`, mag_limit 12, fov 0.6 to 1.4°, and one entry per tile
  (`id, ra_deg, dec_deg, radius_deg, file`). A rebuilt tile replaces its own entry, and other entries are kept.
- `GAIA-ATTRIBUTION.txt`: the Gaia DR3 credit (CC BY-SA 3.0 IGO). It ships with the tiles.

## Comparison harness

`compare.py` checks `freestar-solve` against astrometry.net on the frames the Seestar saved. It runs on the Mac.

    cd tools
    uv run --extra solver python -m solver.compare fetch --host H --out SCRATCH
    UV_PROJECT_ENVIRONMENT=/some/scratch/venv311 uv run --python 3.11 --extra solver \
        python -m solver.build_tiles --out SCRATCH/tiles --frames-index SCRATCH/frames-index.json
    uv run --extra solver python -m solver.compare reference --frames SCRATCH/frames
    uv run --extra solver python -m solver.compare run --host H --frames-dir /boot/Image/MyWorks --scratch SCRATCH
    uv run --extra solver python -m solver.compare report --scratch SCRATCH

SCRATCH holds real frames and positions: keep it outside git (the session scratchpad, for example).

### Setup

Nothing beyond the `solver` extra. astrometry.net comes from the PyPI package
[`astrometry`](https://github.com/neuromorphicsystems/astrometry) (4.3.0, GPL-3.0, astrometry.net's solver with
prebuilt wheels, Python 3.11 to 3.13), and star extraction from `sep`. Homebrew's `astrometry-net` is not used: on an
Intel Mac it builds its dependencies from source and upgrades shared packages.

The index files are series 4100 scales 7 to 10 (`index-4107.fits` to `index-4110.fits`, quads of about 22 to 85
arcmin, 334 MB). The package downloads them from data.astrometry.net into `CACHE/4100/` the first time. `--cache`
picks the directory, and the default is `freestar-astrometry-cache` in the system temporary directory. Keep the
cache out of the repo.

### Commands

- `fetch --host H --out SCRATCH`: copies `/boot/Image/MyWorks/*/*.fit` (only the `.fit` files one folder down) to
  `SCRATCH/frames/<folder>/` with `rsync -a -e ssh`. It then blanks the `SITELAT` and `SITELONG` cards in every copy:
  the value and comment become spaces, the keyword and `= ` stay, every card keeps its 80 bytes, so the file stays
  valid FITS. The blanking also runs after a failed copy, on whatever arrived. A copy it cannot blank (cut off before `END`, unreadable) is deleted and counted by error class; one that can be neither blanked nor deleted stops the command. It keeps each file's modification
  time, so a second `fetch` copies only new frames. Finally it writes `SCRATCH/frames-index.json`: one
  `{"file", "ra_deg", "dec_deg"}` per frame that has both `RA` and `DEC` (the `--frames-index` input of
  `build_tiles.py`, which ignores `file`).
- `reference --frames DIR [--out FILE] [--solved-only] [--cache CACHE]`: solves each frame in `DIR` and in its
  folders with astrometry.net. Stars come from `sep`, which is independent of freestar-solve's own extractor:
  - the raw Bayer frame is binned 2×2 into superpixels;
  - the background is subtracted, and sources are extracted at 5σ;
  - the 100 brightest are kept, at `2c + 0.5` in original 0-based pixels.

  The solver gets:
  - `SizeHint`: 0.6 to 0.85° across the 1080-pixel width, which is 2.0 to 2.83″ per pixel;
  - `PositionHint`: the frame's own `RA`/`DEC`, radius 5°;
  - a 60 s limit per frame (`logodds_callback`).

  A frame without `RA`/`DEC` is not run and counts as unsolved. A frame that fails (truncated, not a 2-D image, a `sep` overflow, a solver error) is recorded as not solved, logged with its number and the exception class only, and tallied at the end. `FILE` is written even when the run stops early, with the frames done so far. The reference position is the image centre,
  `((W - 1) / 2, (H - 1) / 2)` in 0-based pixels. The match's WCS treats the star positions it was given as 1-based
  FITS pixels: matched stars project back onto the 0-based positions with origin 1. So the centre is evaluated with
  `all_pix2world(..., 1)`. On fixture frame 1, astrometry.net and freestar-solve then agree to 1.9″. The command
  writes `{key: {"ra_deg", "dec_deg"} | null}` to `FILE` (default: `expected.json` beside `DIR`), and prints for each
  frame only its number, whether it solved and the time. `--solved-only` leaves out the unsolved frames. That is the
  form `daemons/solver/tests/end_to_end.rs` reads from `frames/expected.json`, where a `null` entry would fail the
  test.
- `run --host H --frames-dir ON_UNIT_DIR --scratch SCRATCH`: over ssh, runs `/usr/lib/freestar/freestar-solve` once
  on `ON_UNIT_DIR/*.fit` and once for each folder below it, on the original frames in place. freestar-solve only reads
  them, and its output carries no header values. The JSON lines, each tagged with its folder as `dir`, go to
  `SCRATCH/freestar.jsonl`, and stderr goes to `SCRATCH/freestar-stderr.txt`. freestar-solve's own exit codes 1 and 2
  are normal (some frames unsolved). Only an ssh failure stops the command.
- `report --scratch SCRATCH [--expected FILE]`: prints counts and statistics only, with no positions and no file
  names:
  - frames, astrometry.net solves, Freestar solves;
  - solves within 10″, between 10″ and 1′, and false (more than 1′ from astrometry.net);
  - Freestar solves where astrometry.net found nothing;
  - astrometry.net solves Freestar missed, and Freestar failures counted by `reason`;
  - the separation from astrometry.net (median, max);
  - `t_solve_ms` (median, 95th percentile, max) over the solves;
  - `t_load_ms` over the results that loaded a tile;
  - the header `RA`/`DEC` against the Freestar solve, in arcmin (median, max).

#### Keys

`freestar-solve` reports only a frame's basename. Results are matched by basename. If a basename appears in more than
one folder, the key is `folder/basename` for each of those frames. `fetch` (the index), `reference` and `run` use the
same rule.

The tests (`tests/test_solver_tools.py`) build their FITS headers in code and use fake runners, so nothing touches the
unit or the network.
