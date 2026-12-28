# Mosaic under the hand-over (v1)

Date 2026-12-21. Written overnight on the owner's instruction ("build and test the mosaic implementation", then the backlog); the owner was asleep, so each
choice below is a ruling made for them, marked **Ruling**. Evidence for what stock does: `docs/validation/night-2026-12-21.md`, "Stock's mosaic, seen", and the
seestar-spec chapter `spec/control/mosaic.md`.

## Why

The app's Mosaic mode sends `iscope_start_view` with `mosaic {scale, angle, star_map_angle}`. Under the hand-over the front ignores it, so it is an ordinary
stack on one field. Stock enlarges and rotates a canvas, walks the mount over a planned path of positions (4 frames each), solves and rotates every frame onto the
canvas, and saves a stacked mosaic. Freestar should do the equivalent: a bigger picture than one frame.

## Goals and non-goals

Goals: when the app starts a star view with an enabled mosaic (`|scale| > 1.01` or `|angle| > 0.1`), the front plans the centers, visits each one (goto centered
by the solver, as every goto is), stacks a few frames there, and at the end writes one stacked mosaic FITS with a plate solution. Host-tested pieces, then seen on the sky.

Non-goals (deferred): stock's exact planner (`generatePatchF`) and its event fields (`mosaic_round`, `progress` on `Stack`); a live canvas that grows while it
runs; EQ-mode paths; the wide camera; blending beyond a plain average; the `Setting` event's `estimated_hours`.

## Approaches

1. **A generated view plan plus a compositor (chosen).** The front already runs plans (a goto then a stack per target, cancelled by stop, proved on the sky). The mosaic
   is a plan whose items are the centers; each center's stack is saved as usual with a plate solution; a compositor joins the saved stacks by their solutions.
   Smallest, reuses what is proven, and each piece is testable alone.
2. **One long stack onto a growing canvas inside the stack daemon**, like stock. Needs the stack daemon to hold a canvas, re-register against it and be driven by the
   planner. Much more code and risk; no tonight.
3. **Only the planner, and the user stitches by hand.** Not a mosaic feature.

## Design

**Planner** (`daemons/front/src/mosaic.rs`, pure). Input: target RA/Dec, `scale`, `angle`. The frame on the sky is 0.717 by 1.275 degrees (1080 by 1920 pixels at 2.39
arcsec). The canvas is that times `scale`, turned by `angle` (a position angle, degrees from north through east).
- **Ruling:** the grid is laid on the canvas in the sky's own orientation, not in stock's field-rotation frame. Each frame's footprint rotates with the alt-az
  mount's field rotation, so the pitch is chosen to cover the canvas whatever the rotation: both axes 0.5 degrees (a cell of that size sits inside the disk of radius
  0.358 degrees that every footprint contains). The centers span the canvas minus that radius, so the edges are covered.
  Changed 2026-12-28 (D75): that left a few percent of a corner uncovered, so the centers are now exactly the pitch apart, any slack going outward, with the same count.
- Centers are visited row by row, each row reversed from the last (shortest slews), starting at the center nearest the target. The target itself is the middle center when the lattice is odd.
- **Ruling:** 4 frames per center (stock's `per_position`), at the app's stack exposure (default 10 s), no more than the cap the app set.

**Orchestration** (front). `iscope_start_view` for a star with an enabled mosaic, hand-over on, replaces the single goto: the front answers it at once, builds a
`Plan` (one `Item` per center, an always-open window, `stack_cap` of 4 frames' time, target name `<name>_tile_<n>` so each center saves in its own folder) and runs it with the existing runner. While it runs the app's own
`iscope_start_stack` is answered 0 and does nothing (the plan stacks). A stop of the view or the stack ends the plan, as for a plan.

**Compositor** (`freestar-imaging`, `mosaic` module and a `freestar-mosaic` binary). Reads each center's newest `Stacked_*.fit` under `MyWorks/<name>_tile_*`,
takes the pose from the WCS cards (`CRVAL`, `CD`: roll and scale), picks a canvas pose (tangent point at the mean of the centers, the roll the app's angle, the scale of
the tiles) large enough for all the footprints, resamples every tile onto it (bilinear, from `register::sky_to_pixel`) and averages where tiles overlap (a pixel with
no tile stays 0). Writes `MyWorks/<name>_mosaic/Stacked_<n>_mosaic_<name>_..fit` with the canvas WCS, through the same FITS writer. The front runs it when the plan ends.

## Tests

Planner: lattice counts for scale 1.5 and 2, the span stays inside the canvas, the order is a serpentine, rotation by `angle` rotates the centers, a disabled mosaic plans nothing, parse
of the request. Compositor: a synthetic sky tile pair resamples to the same pixel values in the overlap, tiles with different rolls land in the right place, empty
canvas pixels stay 0, the written FITS reads back with a correct WCS. Front: a mosaic view start builds the plan and answers 0; a stack start while it runs answers 0 and sends nothing on; a stop ends it.

## What is left

Stock's events on the mosaic (progress), a mosaic Setting estimate, a JPG preview of the mosaic, a live canvas, EQ mode, and a check against the app itself: all in `docs/research/deferred.md`.

## Known limits of v1 (rulings)

- **Ruling:** tile folders are named by target and index only, so a second run of the same name after a larger one joins the stale tiles too. Cost if wrong: an odd mosaic; delete the old `_tile_` folders.
- **Ruling:** the exposure is 10 s (the app's default), not the app's setting: the setting is not in the view start. Cost: a mosaic always uses 10 s.
- **Ruling:** the plan runs only in the dark (the plan runner's own check, Sun below -6 degrees); in daylight each center fails with 207.
