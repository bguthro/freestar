# Comet stacking, offline (D31)

**Why.** A stack lined up on the stars smears a moving comet, and the clip can take it out altogether. The owner picked this on 2027-01-02.

## Approaches

1. **The comet marked in the first and last frame, `freestar-stack --comet` (picked).** No orbit data; host-testable; one more option on a tool that exists.
2. The comet's rate typed in from an ephemeris. No clicking, but a wrong unit or sign spoils a stack silently.
3. Live on the scope. The most useful there, and much bigger: what the app sends for stock's comet stacking is not known.

## How

The two marked frames are solved and the marks put on the sky. The comet moves evenly between and past them. Each frame is registered on the
stars as always, then shifted by the comet's movement since the reference frame (`daemons/imaging/src/comet.rs`). A frame with no `DATE-OBS`
is dropped (`no_time`). The existing clip removes what moves against the comet: the stars, as far as they move more than their own size between frames.

## Not done

Approach 3 (later, on the same shift), a second picture with the stars kept, and an orbit's curvature (over one night it is small).
