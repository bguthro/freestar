# Solver tile builder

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
positions are epoch 2016.0, so each star is moved by about 25 years too much proper motion. For most stars brighter than
G 12 this is under an arcsecond, which is well below the S50's 3.7″ pixel. It is larger for a few high-proper-motion
stars.

## Outputs in `--out`

- `<id>.npz`: the cedar-solve database.
- `tiles.json`: version 1, catalog `Gaia DR3`, mag_limit 12, fov 0.6 to 1.4°, and one entry per tile
  (`id, ra_deg, dec_deg, radius_deg, file`). A rebuilt tile replaces its own entry, and other entries are kept.
- `GAIA-ATTRIBUTION.txt`: the Gaia DR3 credit (CC BY-SA 3.0 IGO). It ships with the tiles.
