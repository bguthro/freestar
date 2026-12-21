# The Moon button Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans (inline; the owner has not asked for subagents). Steps use checkbox syntax.

**Goal:** A Moon start without coordinates slews to the Moon and centers its disc.

**Architecture:** the sun crate gains a topocentric Moon position; `stackd` gets `find_disc`; `viewd` allows `save_frame` in a Moon view; the front's Moon goto replaces its fake solve with a measured centering loop (test moves give the image-to-RA/Dec map).

**Tech Stack:** Rust (crates `daemons/sun`, `imaging`, `camera`, `front`), host tests with the front's existing fakes.

**Spec:** `docs/superpowers/specs/2026-12-20-moon-button-design.md`

## Global Constraints

- The site never goes in the repo, logs or fixtures: tests use made-up sites. No altitude/azimuth values together with times in any doc.
- The Sun rule, cancel and park handling of `goto.rs` apply unchanged. `cargo test` and `cargo clippy --all-targets -- -D warnings` clean per crate.
- Commit to `main`, every commit ending with the two trailers from CLAUDE.md. READMEs of changed daemons in the same commit.

## Review Focus

- A cancel (stop, park) during the centering loop leaves no running claim and no further slew.
- No Moon found: the goto still completes, the app is not stuck.
- A Moon start WITH coordinates, and every star goto, behave exactly as before (existing tests stay green).

---

### Task 1: the Moon's place (`daemons/sun/src/moon.rs`)

**Interfaces:** Produces `pub fn topocentric(unix_secs: f64, lat_deg: f64, lon_deg: f64) -> (f64, f64)` returning (RA hours, Dec degrees) of date.

- [ ] Failing test `the_moon_is_where_the_almanac_has_it`: three times against reference values computed with astropy for a made-up site (tolerance 0.3 degree); and `parallax_moves_it_about_a_degree` (two sites 90 degrees of longitude apart differ by more than 0.5 degree).
- [ ] Implement with the main periodic terms (longitude, latitude, distance), then parallax from the site.
- [ ] Commit.

### Task 2: `find_disc` in `stackd`

**Interfaces:** Produces `freestar_imaging::disc::{Disc{cx,cy,area,touches_edge}, find(&[u16], w, h) -> Option<Disc>}` and the stackd method `find_disc` (no params; reads and removes the saved frame; result `{found:false}` or `{found:true,cx,cy,area,width,height,touches_edge}`).

- [ ] Failing tests: a synthetic disc at a known place is found within 1 px; a black frame and a faint glow give `None`; a disc cut by the edge reports `touches_edge`.
- [ ] Implement: background = median, threshold = background + a quarter of the way to the 99.9th percentile, with a floor so a glow is not a disc; centroid of the mask; area; edge test. Requires a minimum area.
- [ ] Wire the method in the stackd binary and add the integration test; README.
- [ ] Commit.

### Task 3: `viewd` `save_frame` in a Moon view

- [ ] Failing test: `save_frame` in a `solar_sys` view answers 0 (it answers 207 now).
- [ ] Allow `MODE_STAR` and `MODE_SOLAR_SYS` in `save_frame`; README.
- [ ] Commit.

### Task 4: the front's Moon goto

**Interfaces:** Consumes Tasks 1 to 3. Adds `Mount::position() -> Result<(f64,f64),i64>` (`scope_get_ra_dec`).

- [ ] Failing tests with the fakes: a Moon start without coordinates slews to the computed place; with the disc 0.3 degree off, the goto moves the mount so the fake disc ends within 0.05 degree; not found anywhere: the goto completes at the computed place; a stop during the loop sends no further slew; a start with coordinates is unchanged.
- [ ] Implement: `moon_target()` (site from `guider_site`, clock from `unix_now`), the centering loop (`center_moon`) with the test-move map and the ring search, the changed `begin` and `run`.
- [ ] Commit with `daemons/front/README.md` and the daemons index.

### Task 5: release, sky check and docs

- [ ] Build from the clean tree, package with `out/p3i/zImage`, verify, park, install, reopen; on the Moon: press-equivalent start through the front with no coordinates; record the offsets in `validation/night-2026-12-20.md` (no alt/az values); update `unit-status.md`, `STATUS.md` (no release numbers), `deferred.md`.
