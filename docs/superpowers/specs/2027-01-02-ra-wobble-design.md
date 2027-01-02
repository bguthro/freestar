# Cancelling the RA wobble from the stack's frames

**Why.** In EQ mode the S50's stars swing along RA by tens of arcseconds with a period near 10 minutes (seen on a unit, about 50 arcsec,
`validation/eq-night-2026-12-26.md`). At that size a 10 s frame drags them some 5 arcsec, about 2 pixels.

**Credit.** That the wave follows the gears (two turns of the RA motor, 598 s on an S50) and can be predicted from the main camera's own frames
is the work of Giovanni "iGio90" Rocca and the Seestar community, SeeBetterStar:
<https://github.com/iGio90/SeeBetterStar/blob/main/research/RESEARCH.md> (version of 2027-01-02, marked experimental; their guided night was on
an S50 Pro). The code here is our own.

## Approaches

1. **Fit a wave of the known period plus a steady drift to the stack's frames, and cancel its rate (picked).** Looks ahead, so it does not lag.
2. Correct the measured rate of the last few frames. No gear knowledge needed, but it lags a rate that changes within a minute.
3. Learn the wave's shape once and keep it against the motor angle (`scope_get_axle_coord`). Might spare the learning after each goto; whether the
   phase holds is not known.

## How

The stack daemon reports `sky` `{ra, moves, moving}`: where the last frame points in arcseconds of RA from the reference, the dither moves so far,
and whether one is under way. The front (`front/src/wobble.rs`) takes off what it has already corrected, fits drift and wave with an offset for each
stretch between moves, and every 2 s sends a guide pulse at a tenth of sidereal against the fitted rate. It starts once half a period of frames has
been seen, never exceeds 1.2 arcsec/s, and does nothing outside EQ mode. `ra_wobble_period_s` in `front.json` turns it on (S50: 598.36); it is 0,
off, unless set.

## Not done

A second, shorter wave (one motor turn); approach 3; plans and mosaics (they run with no dither watch and so no correction); a run on the sky.
