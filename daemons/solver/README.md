# freestar-solver

Freestar's plate solver, `freestar-solve`: it reads frames the Seestar saved and solves them with
[olive-solve](https://github.com/mconsidine/olive-solve) (the `tetra3` crate, Apache-2.0), pinned to revision
`03a72e2b9d7b3e10dc40eab816640a4498b2245f`. It comes as a command and as a service (`freestar-solved`, below). Both only
read frames and never write to `/boot/Image/MyWorks`.

- Design: `docs/superpowers/specs/2026-12-11-solver-design.md`.
- Plan: `docs/superpowers/plans/2026-12-11-solver.md`.

Status: `freestar-solve` runs on the unit (`docs/validation/solver-on-unit.md`); the image installs it as
`/usr/lib/freestar/freestar-solve`. `freestar-solved` is installed and running on the unit (release 0.3.1-236).

## Command line

    freestar-solve [--tiles DIR] [--hint RA,DEC] [--annotate] [--max-stars N] FRAME...

- `--tiles DIR`: the tile directory (default `/boot/Image/freestar/solver/`).
- `--hint RA,DEC`: the field center in degrees (RA in [0, 360), Dec in [-90, 90]), used instead of the header's
  `RA`/`DEC` to choose the tile.
- `--annotate`: name the OpenNGC objects in the field (below).
- `--max-stars N`: the most extracted stars passed to the solver (default 60).
  As a library, `extract::Detections` holds one extraction of a frame (quality, the brightest `n` stars) for several users, and `Solver::solve_detected` solves with it; `solve_frame` makes its own.
- `-h`, `--help`: print the usage line. `--` ends the options, so a frame whose name starts with `-` can follow it.

Several frames in one call load each tile once; `t_load_ms` carries the load, `t_solve_ms` the solve alone.

## Output

One JSON line per frame on stdout.

- Solved: `ok` (`true`), `file`, `ra_deg`, `dec_deg`, `roll_deg`, `fov_deg`, `scale_arcsec_per_px`, `stars`,
  `matches`, `prob`, `rmse_arcsec`, `hint_sep_deg`, `tile`, `t_extract_ms`, `t_load_ms`, `t_solve_ms`, and `objects` with
  `--annotate` only.
- Not solved: `ok` (`false`), `file`, `reason`, `stars`, `tile` (`null` when no tile was chosen), `t_extract_ms`,
  `t_load_ms`, `t_solve_ms`.

`hint_sep_deg` is the distance from the hint to the solved center. It is not a verdict. On the 594 reference frames, whose hint is the
mount position in the header, the median is 0.38 degrees and the largest 1.11 (the field's half-diagonal is about 0.73), so a caller
that trusts its hint can treat a value past about 1.5 as a wrong hint; stock does the same with a threshold tied to the field of view.

A match is reported `ok` only after verification: not mirrored, at least 10 matched stars and a mismatch probability
at most 1e-6.

| `reason` | Meaning |
|---|---|
| `bad_fits` | not a readable, supported FITS file (truncated, `SIMPLE` not `T`, no `END` in the first 100 blocks, other `BITPIX`, ...); or, once `no_hint` and `no_tile` have passed, a frame under 64 pixels on either axis |
| `no_hint` | no `RA`/`DEC` in the header and no `--hint` |
| `no_tile` | no tile covers the position |
| `too_few_stars` | fewer than 8 stars extracted, or too few for the solver |
| `tile_load_failed` | the tile's database could not be loaded |
| `no_match` | the solver found no match |
| `timeout` | the solver gave up after 5 s |
| `too_few_matches` | a match with fewer than 10 matched stars, rejected |
| `improbable` | a match whose mismatch probability is above 1e-6, rejected |
| `mirrored` | a mirror-image match, rejected: the S50's optics do not mirror the sky |

Exit codes: 0 if every frame solved; 1 if any did not; 2 on a usage error, a missing or unreadable tile index, or any
`bad_fits` frame.

## Service: `freestar-solved`

    freestar-solved [--listen ADDR:PORT] [--tiles DIR] [--root DIR]...

The same solver, resident: the loaded tile stays in memory, so only the first frame on a field pays the tile load
(about 3.7 s on the unit). Listens on `127.0.0.1:4750` (loopback only), one JSON request per line, one JSON reply per
line, at most 4 connections and 4096 bytes a line. Unit: `freestar-solved.service`, started only when
`/boot/Image/freestar/solver/tiles.json` exists. Requests are served one at a time.

Request: `{"id": any, "frame": "/abs/path.fit", "hint": [ra, dec], "annotate": true, "max_stars": 60}`; only `frame` is
required. Reply: the line `freestar-solve` prints for that frame, plus the request's `id`. A request that cannot be
served gets `{"ok": false, "reason": R}` with R one of `bad_request`, `forbidden_path` (relative, `..`, outside the
roots, or a link leading out) or `no_such_frame`. The roots default to `/boot/Image/MyWorks` and `/home/pi`
(`--root`, repeatable, replaces them).

## Frames with no tile for their sky, and the whole sky

A frame whose sky has no tile is solved with stock's astrometry.net (`solve-field`, read in place from the stock root; `src/astrometry.rs`; its pixel scale is the one it measured) on
the stars Freestar extracted itself; it matched the tile solve to a median of 1.0 arcsec on 11 of 11 saved frames. Its roll is `180 - up` (what `solve-field` prints as `up is r degrees E of N`), the convention of the registration, measured 2026-12-22 on three real frames of one field; it is good to about one degree (the star pattern turned 0.5 to 1.2 degrees differently from it), which the stack's registration does not refine yet. `freestar-solve --blind` and
the `wide` flag of `solve_frame` search the whole sky instead of near the hint; the front's goto uses it when the mount does not know where it
points (proved on the sky 2026-12-18: a mount synced 6 hours wrong was recovered in 49 s). A frame with too few stars is extracted again without
the opening step. The fallback also tries that fuller list when the first one does not match (the opening step drops sharp faint stars). A failure names its reason (`too_few_stars`, `too_few_matches`, `improbable`, `mirrored`, ...), which the daemons use as metric
and trace labels. Evidence: `docs/validation/solver-on-unit.md`, `docs/validation/night-2026-12-18.md`.

`Solver::new_or_empty` is for a unit with no tiles at all: a missing `tiles.json` is an index with no tiles, so every frame is `no_tile` or goes to
astrometry.net; `freestar-stackd` starts with it. `freestar-solve` and `freestar-solved` still want an index.

## Tiles

The star tiles are not in the image. They live on the unit in `/boot/Image/freestar/solver/`: `tiles.json` (the
index, read by `src/tiles.rs`) and one `<id>.npz` per tile, with their Gaia DR3 attribution (CC BY-SA 3.0 IGO). They
are built on a workstation from Gaia DR3 by `tools/solver/build_tiles.py`; see `tools/solver/README.md`. Tiles and
Gaia data are never committed.

## Privacy

The frames carry the site position in `SITELAT` and `SITELONG`. Only `BAYERPAT`, `RA`, `DEC`, `FOCALLEN`, `XPIXSZ`
and `EXPTIME` are kept from the header; every other card is skipped without its value being read, so the site keys
never reach a struct, the output, a debug print or an error message. The tests build their FITS bytes in code, and
real frames used in tests stay outside git (`FREESTAR_SOLVER_FIXTURES`).

## FITS reading

`fits::read_frame` reads a 16-bit, two-axis primary image (`BITPIX` 16, `NAXIS` 2, `BSCALE` 1, `BZERO` 32768 or 0)
into row-major physical values, `pixels[y * width + x]`. Anything else is `Unsupported`; a short file is `Truncated`.

## Annotation

With `--annotate`, the OpenNGC objects (`data/openngc.csv`, tag `v20260501`, CC BY-SA 4.0; see
`data/OPENNGC-LICENSE.md`) within the tile's radius of the hint go to tetra3 as `target_sky_coord`. A solved frame's
report then carries `"objects": [{"name", "type", "ra_deg", "dec_deg", "x", "y"}]` with the ones that land inside the
frame, in original pixels; the list is empty when none does. Without `--annotate` there is no `objects` key.

## Building

- Host: `cargo test --locked`, `cargo clippy --all-targets -- -D warnings`.
- Unit (armhf): `os/build.sh` runs `cargo build --release --locked --target armv7-unknown-linux-gnueabihf` in its
  build container, with the persistent cargo cache, and installs the binary with mode 0755.

`generator` is a direct dependency pinned to `=0.8.5`: olive-solve pulls it in, and 0.8.13 needs Rust 1.95 (the
toolchain here is 1.94.1). olive-solve's build-dependencies (`pyo3-build-config`, `tonic-build`) are never built,
since `tetra3` has no `build.rs`; no `[patch]` is needed.

## Licenses

`freestar-solver` is GPL-3.0-or-later. olive-solve is Apache-2.0: its `LICENSE.md` and `NOTICE` are copied unmodified
from the pinned revision into `licenses/olive-solve-LICENSE.md` and `licenses/olive-solve-NOTICE`. The image installs
them, with `data/OPENNGC-LICENSE.md`, into `/usr/share/doc/freestar-solver/` (`LICENSE.md`, `NOTICE`,
`OPENNGC-LICENSE.md`, `HYG-LICENSE.md` for the star table `freestar-stackd` embeds, mode 0644).
