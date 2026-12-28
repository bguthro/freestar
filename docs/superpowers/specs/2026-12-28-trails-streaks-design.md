# Star trails and a streak picture from saved sub-frames (D31, two of its modes)

**Why.** The owner picked these two of the stacking modes on 2026-12-28. Comet stacking and the rest of D31 stay deferred.

## Approaches

1. **Two flags on the command `freestar-stack`** (picked). Works on saved frames, provable on the host, nothing changes in the live stack.
2. A mode in `freestar-stackd`. No app method is known that would ask for either, so nothing could start it.
3. A host script in `tools/`. Would repeat the FITS, calibration, debayer and registration code the command has.

## Design

`freestar-stack --trails`: the brightest value of every pixel over the frames, taken on the raw mosaic (after the dark and flat), then
debayered, color-balanced and gradient-subtracted. Nothing is solved or registered, so it needs no solver tiles. Stars trail only as far as
they moved on the sensor: full trails need frames taken with tracking off; frames from a tracked session show only field rotation and drift.

`freestar-stack --streaks`: the normal registered stack, but a pixel whose brightest sample stands more than 5 spreads above its stacked
value, in at least two colors, shows that sample. A warm pixel or a spike of noise lies in one color. Frames that the live stack's quality
gate would drop (smeared by a mount move) are left out, or their stars would be painted back. Satellites, planes and meteors come back over a clean sky. The stack's own clip is 3.5 spreads; over hundreds of
frames that would paint ordinary noise.

Both write `Trails_<n>_...fit` or `Streaks_<n>_...fit` with a `.jpg` and `_thn.jpg` beside it (the live stack's pictures).

`--hot FILE`: the unit's hot-pixel map (`calibration/hpc.bin`) fills those pixels in frames that have no dark. Without it or a dark, a hot
pixel is a dot in a trails picture and, as the registration moves it, a dotted line in a streak picture.

Sub-frames saved by Freestar carry no position, so `--streaks` needs `--hint RA,DEC`, as the plain stack does.

**Not done.** A way to capture untracked frames, comet stacking, anything in the app.
