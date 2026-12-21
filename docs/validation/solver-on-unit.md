# Plate solver on the unit (stage 2)

OBSERVED 2026-12-11 on release `0.3.1-223-ge345e81` (Freestar boot), with the harness in `tools/solver/compare.py`.
Design: `docs/superpowers/specs/2026-12-11-solver-design.md`. Plan: `docs/superpowers/plans/2026-12-11-solver.md`.

## What was solved

Every frame the Seestar had saved in `/boot/Image/MyWorks`: 611 single 10 s sub-frames (1080 × 1920, IRCUT), plus one file that
appeared before the second run and is not a frame. They come from three high-galactic-latitude fields. Most of them come from one
sparse field. None is in the Milky Way.

- `freestar-solve` ran on the unit, on the original frames in place. It only reads them, and its output holds no header values.
- The reference is astrometry.net: the PyPI `astrometry` package 4.3.0, index series 4100 scales 7 to 10, with stars from `sep`.
  It ran on the Mac on copies whose `SITELAT`/`SITELONG` cards were blanked.
- Tiles: Gaia DR3 G < 12, HEALPix nside 8, radius 8.5°.
  - `n8-0009` covers 591 frames, `n8-0017` covers 10 and `n8-0276` covers 10.
  - Two of the frames counted under `n8-0276` sit in pixel `n8-0273`. Tile selection picks `n8-0276`, whose cone holds them.

## Results

| | extractor sigma 3 (release 223) | extractor sigma 2 (commit 7896b9d) |
|---|---|---|
| astrometry.net solves | 594 | 594 |
| Freestar solves | 418 | 600 |
| within 10″ of astrometry.net | 416 (70 %) | **589 (99.2 %)** |
| 10″ to 1′ | 1 | 1 |
| false solves (> 1′) | 0 | **0** |
| Freestar solves with no reference | 1 | 10 |
| failures | too_few_matches 147, too_few_stars 41, bad_fits 4, no_match 1 | too_few_matches 5, too_few_stars 2, bad_fits 5 |
| warm `t_solve_ms` median / p95 / max | 1.7 / 4.3 / 7.2 | 4.2 / 6.7 / 13.8 |
| `t_extract_ms` median | 65 | 65 |
| tile load (`t_load_ms`), once per tile | about 3.7 s (max 4.5 s) | about 3.7 s (max 4.5 s) |

The sigma 2 column was first measured with a cross-built binary run from `/home/pi`. Release `0.3.1-236-ge616ff6` (installed 2026-12-11,
self-confirmed) carries sigma 2, and the same harness run on the installed `freestar-solve` gave the same counts: 600 solved, 589 within 10″,
1 between 10″ and 1′, 0 false, 10 without a reference, median 1.02″ against the reference, warm solve median 4 ms, tile load about 3.8 s.

`freestar-solved` (loopback 4750, JSON lines) was run on the unit the same day from `/home/pi`: the first request 3.4 s (tile load), then about
183 ms a request round trip including the frame read; `/etc/passwd`, a `..` path, a non-string frame and a missing frame were refused.

Release `0.3.1-242-g2639606` (deployed 2026-12-11, self-confirmed, adds `hint_sep_deg`) was tested on the unit: the installed `freestar-solved` service solved six frames (first request 3.4 s with the tile load, then 187 to 196 ms a round trip) and refused the same four bad requests; the harness gave the same counts as before (600 solved, 589 within 10″, 0 false, median 1.02″, warm solve median 4.1 ms). `hint_sep_deg` over the 600 solves: median 0.377°, largest 1.112°.

- **Gate G3** asks for at least 95 % of astrometry.net's solves within 10″ and no false solve. Sigma 3 failed it. Sigma 2 passes, with
  the verification thresholds unchanged: at least 10 matched stars, and a mismatch probability of at most 1e-6. Most sigma 3 failures had
  7 to 9 matches because too few stars were found. Lowering the match minimum to 8 also reached 546, but sigma 2 kept the stricter test.
- **Gate G4** asks for a median warm solve under 1 s. It passes: star extraction plus matching is about 70 ms. Loading a tile takes
  about 3.7 s, once per process and per tile.
- **Solves with no reference.** The 10 frames that Freestar solved and astrometry.net did not all lie 21 to 24′ from the header
  pointing. That is the same offset as every solved frame. They are most likely real solves that the reference missed.
- **Header against solve.** The header `RA`/`DEC` is 22.6′ from the solved center (median, max 67′). It is the commanded pointing, not
  the true center.
- **The `bad_fits` frames** also failed astrometry.net's reader (`ValueError`). They are cut off or are not single images.

## Running it

- The astrometry.net reference must run each frame in its own process with a hard time limit (`timeout 120`). The first run, one
  process for all frames, stopped making progress for about 8 hours and was killed. Run per frame, 6 at a time, all 611 frames took
  about 25 minutes, and no frame hit the limit.
- One tile build (`n8-0273`) ran for almost 7 hours in cedar-solve's pattern generation, against about 15 minutes for the others. It was
  killed, and it is not needed: `n8-0276` covers its frames.

## Still open

Night test 2 keeps open: single frames in a dense Milky Way field, 2 s frames, and seeded versus blind timing. A whole-sky tile budget is
deferred (`docs/research/deferred.md`).

## Solving without a tile: stock's astrometry.net, release 0.3.1-552 (2026-12-17)

A frame with no star tile for its sky is solved by `solve-field` from stock's root, read in place at `/run/freestar/stock-world`
(index files `4107` to `4112`, 334 MB, already on the unit; nothing copied). Freestar's own extractor finds the stars and hands
them over as a star table; the answer is read from `solve-field`'s output.

Proof on the unit: ten saved sub-frames (every 60th of `MyWorks`) were solved with `freestar-solve --astrometry` against a tile
index that does not cover them, and compared with the tile solve of the same frame. Results hold only separations and times.

| Result | Count | Detail |
|---|---|---|
| Solved by astrometry.net | 8 | within 0.5 to 1.4 arcsec of the tile solve; 8.2 to 8.4 s each (15 s for the first, index cold) |
| Not solvable by either | 2 | `bad_fits` and `no_hint` frames, which fail before any solver |

No scratch files were left in stock's `/tmp`. Not yet seen: the same through the stack daemon during a goto (host-tested with a
fake `solve-field`) and under a clear sky.

### Speed: 8 s to 0.8 s, release 0.3.1-554 (2026-12-17)

The first release (552) took 8.3 s per solve. Timed on the unit with real star tables from saved frames, `solve-field`'s own line
removal and uniformising took almost all of it, and they exist for star lists taken from raw images; ours is already extracted
and ordered. Five frames, per variant: default 8.0 to 8.2 s; `--no-remove-lines` 4.4 s; `--uniformize 0` 4.4 s; both 0.7 s; all five
solved in every variant. Release 554 passes both options.

Rerun of the comparison on twelve saved frames (every 50th of `MyWorks`), forced through the fallback and compared with the tile
solve: 11 solved, 1 unsolvable by any solver (`no_hint`, no position in the header). Separation from the tile solve: min 0.4,
median 1.0, max 1.8 arcsec. Whole tool run (process start, extraction, solve): median 0.84 s, max 1.58 s. No scratch files left.
