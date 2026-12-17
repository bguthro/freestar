# Solving with the stock astrometry.net index when there is no tile (design)

Approved by the owner 2026-12-17.

## Intent

A goto and a view plan centre on a target by plate-solving a frame. Freestar's own solver needs a Gaia tile for the patch of sky,
and the unit holds 10 of 768, so most gotos end `PlateSolve fail 251` and a plan item fails with it. Stock solves anywhere: it ships
astrometry.net and its index files (`index-4107` to `4112`, 334 MB) in its own root. That root is already mounted read-only at
`/run/freestar/stock-world` under a Freestar boot, so using it costs no disk and no download.

## Goals / non-goals

- Goal: a frame whose position is hinted but has no tile is solved with the stock `solve-field`, so a goto and a plan work anywhere.
- Goal: nothing changes where a tile exists (tested, fast, 589 of 594 saved frames).
- Non-goal: building tiles, any outside request (no Gaia queries), removing the tile solver, a blind (no-hint) solve.
- Anti-goal: copying or committing any stock file. The index and `solve-field` are read in place at runtime only.

## Approaches

1. **Run `solve-field` inside stock's root with `chroot` (chosen).** Tested on the unit: it starts and every library resolves.
2. Borrow stock's libraries into our process (`LD_LIBRARY_PATH`): risks a libc mismatch. Rejected.
3. Cross-build astrometry.net ourselves, or teach our solver the index format: a large job for no gain. Rejected.

## Design

- `daemons/solver/src/astrometry.rs`: `solve(stars, width, height, hint, scale, root)`. It writes our extracted stars as an `.xyls`
  table (1-based pixels, brightest first) into the root's `/tmp`, runs `solve-field` with `-w -e` (size), `-3 -4 -5` (hint,
  15 degree radius), `-L -H` (scale +-15 percent from the field width), `--cpulimit 20`, no plots, and reads the field centre and
  rotation from its output. A 30 s limit kills it. The scratch directory is removed afterwards.
- `Solver::solve_frame`: where it returns `no_tile` and `RunOptions.astrometry` is set, extract stars and call the above. Failure
  reasons stay the existing ones (`no_match` when `solve-field` finds nothing, `no_tile` when it is not there).
- `freestar-stackd` sets `astrometry` to stock's root when that path exists.
- The chroot needs root; the daemons run as root under systemd.

## Left to the builder

The exact arguments and output parsing, the 15 percent and 15 degree values (a proposal), the log lines (no coordinates).

## Proof

Host tests with a fake `solve-field`; then a timed real solve of a saved frame on the unit; a goto and a plan item on a clear night.
