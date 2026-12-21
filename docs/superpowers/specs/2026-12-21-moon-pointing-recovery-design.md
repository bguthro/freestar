# The Moon button: find the sky when the disc is not where the mount says

Date 2026-12-21. Approved by the owner in chat the same day. Built the same day (host-tested; not yet on the unit).

## Why

On release 701 the Moon button slewed to the computed place, searched two rings around it for 120 s, found no disc and ended with the
mount back at the computed place (`validation/night-2026-12-20.md`). The computed place agreed with an independent almanac to 0.09 degree,
so the likeliest cause is the mount: after a reboot its idea of where it points can be several degrees off the sky (the owner skipped the
compass calibration; the mount's zero is then wrong), and the search stops 1.2 degree out. The other suspect is the disc finder itself,
never tried on a real disc. This design does not decide between them; it makes the first one stop mattering and tells the two apart.

## Goal and non-goals

Goal: a failed disc search is followed by one star-based sync of the mount, then the same search again. Non-goals: a sync before every Moon
press (it costs a minute or two, and the happy path has not been shown to need it), a wider ring search (the mount may be 10 degrees out; rings
cost 8 slews each), solving near the Moon (its glow hides the stars: 3 stars in a 2 s frame at M35 on the night of a bright, 80 percent lit Moon).

## Approaches

1. **Search wider.** More rings. Rejected: slow, no bound on how far the mount is out, and 120 s was already long.
2. **Sync on a star field away from the Moon, then search again** (chosen). Reuses the star goto's whole-sky solve and sync, which was
   proven on the sky 2026-12-18 (a 6 hour wrong sync recovered in 49 s). It fixes the cause (the mount's zero), not the symptom.
3. **Sync before every press.** Rejected for now: it adds the solve to a path that works when the mount is right. Revisit if recovery is
   needed often.

## Design

In `Goto::center_moon`, when `search` returns nothing (today it logs and returns):

1. **Pick a reference field** on the local meridian, away from the Moon and the Sun: the zenith (Dec = the site latitude, RA = local sidereal
   time), else the same meridian 55 degrees of Dec north or south of it (altitude 35; over the pole when that passes 90 degrees, at RA + 12 h). The first that is at least 50 degrees from the Moon.
   The site comes from the same `site` closure the Moon's place used; no altitude or azimuth is needed or written anywhere.
2. **Slew there** with `slew_to` (its Sun check applies; a refusal ends the recovery, not the goto).
3. **Solve the whole sky** on a 2 s frame: `measure` with the reference as its hint and `wide: true`, as the star goto's recovery does. `measure`
   takes its hint as an argument instead of reading `self.target`.
4. **Solved:** sync the mount to the solution (under the slew lock, cancel checked first, as the star goto does), `synced_deg` not counted
   (a whole-sky solve is believed however far it is). Slew back to the computed Moon place, `look`, `search` once more, then the normal
   centering. **Not solved** (cloud, haze): slew back to the computed place and complete, as today. A line in the journal says which.
5. Once per goto (`Goto.recovered: bool`). A second failed search ends the goto at the computed place as it does now, with a different
   journal line, so the owner can tell "mount was out and fixed, still no disc" (the finder is the suspect) from "no stars".

The mount keeps the sync (as after a star goto), so the next press starts right. A sync is the solver's measurement, never a computed pose,
so it does not overwrite a pose the owner set by hand with a guess.

## Tests (simulated sky, `moon_goto_tests.rs`)

- Mount's idea 8 degrees out in RA: the first search fails, the reference solve finds the truth, the sync fixes the mount, the second search
  centers the disc within 0.06 degree. Fails today (ends at the computed place).
- No stars (the solve fails): ends at the computed place after the reference slew and back, goto completes, no sync was sent.
- Stop during the reference slew, and during the solve: no later slew or sync is sent, the goto cancels.
- Reference field choice: a Moon at the zenith picks the field 55 degrees north or south (35 degrees was within 50 degrees of a Moon at the zenith, found while writing the test), and never one within 50 degrees of the Moon.
- Recovery runs once: a disc that is never there ends after exactly one recovery.

## Review focus

- A solve that is wrong must not leave the mount worse: the sync is to a whole-sky solve, the same trust as the star goto gives it (the solver's
  own match rules decide what counts as solved); the Moon search that follows is the check.
- A daytime or near-Sun Moon: the reference may not be within the Sun's guard; the existing check in `slew_to` is the stop.
- The reference slew costs a minute on a mount that is right but the disc finder is the thing failing: the journal line and the one-recovery
  rule bound it; the owner presses Moon again and gets the same answer fast (the mount is now right).

## Left to the builder

Local sidereal time (the sun crate has a Julian day helper; use it or the one in `moon.rs`), the 50 degree and 55 degree constants, the journal wording,
and whether the reference exposure should be 2 s or longer under a bright Moon (2 s gave 3 stars in haze, so it uses 5 s; the star goto keeps 2 s).

## Open on the sky

None of this is seen. The first check: the owner's compass calibration, then Moon; if the disc is found with no recovery, the mount was fine
and the finder is proven; if recovery runs and the second search finds it, the mount was the cause; if recovery runs and still no disc,
the finder needs a real disc frame.
