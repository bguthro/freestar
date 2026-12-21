# Moon mode under the hand-over: first cut

Date: 2026-12-17. Status: approved by the owner and built 2026-12-17 (host-tested; indoor check of the view only, no slew). The manual-exposure override was deferred: the star worker has no change path.

## Intent

The phone app's Moon screen starts a view with `iscope_start_view {"mode":"solar_sys","target_type":"moon","target_name","target_ra_dec","lp_filter"}`.
Under the hand-over `viewd` answers 207 (`unsupported_mode`) and the app shows a failure. Goal: the Moon screen works under a Freestar boot
without going back to stock: the scope slews to the Moon and the live view runs. This is one step of the parity goal (every app screen native).

## Evidence (what stock did, 2026-12-17, `validation/night-2026-12-17.md`)

Answer 0, then the events `View working`, `AutoGoto working`, `ScopeGoto`, an exposure and solve, `AutoGotoStep fail` after the first solve
(a Moon frame has no stars), a second goto and solve, `AutoGoto complete`; an `AutoFocus` that **failed** on the Moon (`center_xy`, `route`, `code`,
`error`). The view state afterwards holds `target_type`, `planet_correction` false, `scan_planet_tip` true and `manual_exp`.

Not known, and not guessed here: stock's exposure and gain in this mode, what `planet_correction` and `scan_planet_tip` do, whether stock centers on the
disc, whether frames go over 4800 or RTSP, and anything about planets (Jupiter was not up).

## Goals

- `iscope_start_view` with `mode` `solar_sys` and `target_type` `moon` answers 0, slews to `target_ra_dec`, and leaves a live view running on 4800.
- The app sees stock's events in stock's order, including the failed `AutoGotoStep` and the failed `AutoFocus`, so its progress screens behave.
- Every existing safety check applies unchanged: never slew near the Sun, cancel and park interrupt a goto, one goto at a time.

## Non-goals (first cut)

- Planets (`target_type` other than `moon`): the start still answers 207. They need a recording with a planet up.
- Stacking, disc centering (`planet_correction`), solving, auto-focus (the event is reported failed, as stock's was; nothing moves the focuser).
- Tracking at the lunar rate. The mount keeps its normal tracking; the Moon drifts slowly in the view and the owner can re-send the goto.
- Anti-goal: a Moon mode that slews toward the Sun. A Moon near the Sun (new Moon, eclipse) is refused by the existing check like any target.

## Approaches considered

- **A, chosen: extend `Goto` in `daemons/front/src/goto.rs`.** It already owns the slew, the Sun check, cancel handling and the events. A body flag skips
  the solve and corrections. Cost: a flag through a module of about 500 lines.
- B: a separate Moon module in the front. Copies the slew, Sun and cancel logic, so a safety fix would be made twice. Rejected.
- C: do it in `viewd`. It has no mount. Impossible.

Exposure: **X, chosen**: a fixed short exposure (about 10 ms at the lowest gain; the star view's 500 ms saturates on the Moon), replaceable by the app's manual
exposure. It is our guess until stock is traced in this mode. Y (reuse the scenery view's auto exposure on raw frames) was set aside: it couples two views
that share no code today.

## Design

1. `viewd` (`daemons/camera/src/view`): a third mode `solar_sys` (`MODE_SOLAR_SYS`), a variant of the star view: the same raw 1920 x 1080 frames to
   4800, `View` events with `mode` `solar_sys`. `open(mode)` in `bin/viewd.rs` picks the exposure and gain: a const `SOLAR_START` (10 ms, lowest sensor gain),
   named as a guess. The app's manual exposure (`set_setting` with `manual_exp`) is accepted in this mode and applied through the stream's `set`.
   `save_frame` and the star-only checks keep meaning star only. The `target_ra_dec` refusal in `start` stays for a request that reaches `viewd`
   directly; the front starts the view without a target, as it does for stars.
2. The front (`goto.rs`): `target(request)` also matches `mode` `solar_sys` with `target_type` `moon`. `Goto` carries `body: Body` (`Star` or `Moon`). For `Moon`:
   `start_view` starts `viewd` with `{"mode":"solar_sys"}` and its `View` event says `solar_sys` with `target_type`; `run` slews once, then sends `PlateSolve`
   `fail` (code 251) and `AutoGotoStep fail`, slews again, sends `AutoGoto complete`, then the failed `AutoFocus`. The wide solve and sync do not run.
   Other `target_type` values answer 207 as today.
3. The view state the app reads (`get_view_state`, merged by the front) carries `target_type` `moon`, `planet_correction` false, `scan_planet_tip` true.

## Tests

Host tests first, each watched failing: `viewd` accepts `solar_sys` and opens the stream at `SOLAR_START`; the manual exposure reaches the stream; the front's
Moon goto sends the events in stock's order and slews twice; a Moon near the Sun is refused with 207; cancel and park end it; a planet answers 207; a star goto
is unchanged. On the unit, indoors with the arm closed: the start answers 0, the events arrive, 4800 carries frames, a stop ends it. The picture on the Moon needs a
clear night with the Moon up (owner permission to slew is standing).

## Left to the builder

Exact event field values (copy from the recording in `validation/night-2026-12-17.md`; fields not recorded stay absent), the event timing, and whether the second
slew moves at all (the Moon has not moved; stock slewed again after a failed solve).

## Open (needs the clear night)

Camera trace in `solar_sys` (exposure, gain, 4800 or RTSP), planets, disc centering, the Moon's tracking rate. Record in `docs/research/deferred.md` when built.
