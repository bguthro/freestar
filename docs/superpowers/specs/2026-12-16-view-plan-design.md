# View plans under the hand-over: design

Written 2026-12-16. Status: draft for the owner's approval. Mosaic is a separate design, written after a recorded clear-night run
(see "Not in this design").

## Intent

The app's Plan screen lists targets, each with a clock window, and runs them unattended through the night. With the camera hand-over on,
stock's imager no longer owns the camera, so a plan stock starts cannot take pictures. Freestar must run the plan itself, on the goto
(`2026-12-16-goto-design.md`) and the stack daemon, and answer the app with the events it already waits for. Parity goal: the owner builds a
plan in the app, starts it, and the night runs.

## Evidence (recorded 2026-12-16 with the hand-over off; recording deleted, only names and states kept)

- `set_view_plan {plan_name, plan_target_af, viewplan_gohome, update_time_seestar, list:[item...]}` answers code 0 and **starts the plan at once**.
  There is no separate start request. The app never polled plan progress; it relies on events.
- Item: `target_name`, `alias_name`, `target_ra_dec` (of date, as the goto), `start_min` and `duration_min` (minutes since midnight, unit local
  time; the first window opens at 1020), `camera.exp_ms.stack_l` (ms), `camera.stack.capt_type` ("stack"), `lp_filter`, `skip`, `camera_mode` "tele",
  `stack_total_sec` and `wide_stack_total_sec` (0 in the recording), `ai_generated`, `target_id`.
- Events seen: `ViewPlan working` (route `[]`) then, per item, `Target working` (route `["ViewPlan"]`). An item whose window has passed gets
  `Target fail`, error "target time out", code 513, and stock moves to the next. The first current item ran as an ordinary view (`View`,
  `AutoGoto`, `ScopeGoto`, `ScopeTrack`, `Exposure`, `PlateSolve`, ...).
- `stop_func {"name":"ViewPlan"}` answers 0. Then `Exposure fail 514 interrupt`, `Exposure cancel`, `AutoGoto fail 253` and `cancel`,
  `View cancel`, `Target cancel`, `ViewPlan cancel` (route `[]`).
- `clear_view_plan` (no params) is sent when the app clears its list.

## Goals

1. `set_view_plan` under the hand-over starts a Freestar runner (instead of reaching stock); `stop_func ViewPlan` and `clear_view_plan` stop it.
2. For each non-skipped item in list order: wait for its window, go to the target (the existing goto job), set the LP filter as the item says,
   stack at the item's exposure until the window closes, stop, go to the next. At the end, park if `viewplan_gohome` is true.
3. Events as recorded, so the app shows the plan running and can stop it.
4. A plan can always be stopped, and every request that moves the mount or ends the session interrupts it, as for the goto.

## Non-goals (each goes in `docs/research/deferred.md`)

- Mosaic (separate design). `plan_target_af` (autofocus per target) is ignored in this version. `stack_total_sec` is ignored (the window
  rules). Wide camera items are skipped with `Target fail`. A plan does not survive a restart of the front or a reboot. Saved-plan storage
  methods (`set_plan`, `get_plan`, `list_plan`, ...) stay with stock.

## Anti-goals

Never image in daylight, never slew toward the Sun, never leave the arm unparked at the end without the app having said so, and never log
the plan's bodies or the site.

## Approaches

1. **A plan module in the front, driving the goto job and the stack daemon (chosen).** The front already intercepts view starts, owns the
   goto, and talks to stackd and the guider. A plan is a loop over code that exists. Smallest change, one new file.
2. A new `plannerd` daemon. Clean isolation, but it would duplicate the front's busy/interrupt/event plumbing and need a way to emit
   app events through the front. Not worth a process for a loop.
3. Let stock run the plan and hand the camera back per target. Stock's internal calls do not pass the front, the hand-over has no
   per-target seam, and stock's stacking is what we replace. Rejected.

## Design

New `daemons/front/src/plan.rs`, reusing `goto::Goto` (split so the goto job is callable from a thread that already holds the "initialising"
claim), `mount.rs`, `sun.rs`, and the stack path through `initialise.rs` (wheel, LP, darks) as `iscope_start_stack` does today.

**Intercepts** (hand-over only, in `camera_worker` beside `goto::begin`): `set_view_plan` -> `plan::begin`, `stop_func` with name `ViewPlan`
and `clear_view_plan` -> `plan::stop`. `begin` answers `{"code":0,"result":0}` at once and runs a thread, exactly as `goto::begin`. A plan
already running is replaced: the old one is stopped first. Refused with 203 while a stack runs and 207 on a bad list.

**Runner loop** (per item, in list order):
- `skip` true: no event, next. `camera_mode` not "tele": `Target fail` (code 207, "fail to operate"), next.
- Window: `start_min` to `start_min + duration_min` in unit local time (a window past midnight wraps; 1440 and up mean the next day). Window over:
  `Target fail` 513 "target time out", next. Not yet open: **wait** (cancellable, polls the stop counters) and then run. (My call: stock's
  behaviour for a future window was not recorded.)
- `Target working`; goto with the item's `target_ra_dec` (the goto's own Sun refusal applies; a refused or failed goto is `Target fail` with the
  goto's code and the plan moves on). Set the LP filter to the item's `lp_filter` through the existing `set_setting stack_lenhance` path.
  Start the stack (`iscope_start_stack`, `restart` true, `exposure_ms` from `exp_ms.stack_l`, `target_name`). Run until the window closes or a
  stop; `iscope_stop_stack`; `Target complete` (my call: stock's completion state not recorded; to be matched at the night run).
- After the last item: `ViewPlan complete`, then park if `viewplan_gohome` (through the guider, as `scope_park`).

**Daylight rule (my call):** before every stack start the runner checks the Sun is below -6 degrees at the site. The site is read from the
guider at that moment and is never logged, stored or put in an event; a failed read counts as daylight. Daylight: `Target fail` 207, next item.

**Busy and interrupt:** while a plan runs, `goto::busy`-style refusal (203) for camera-taking requests other than stops; `goto::interrupted`
generalised so `scope_park`, `scope_move`, `pi_shutdown`, `pi_reboot` etc. stop the plan as well as a goto. A view or stack stop from the app
stops the plan. Stop emits the recorded cancel sequence: the stack or goto cancel events from the running part, then `Target cancel`,
`ViewPlan cancel`.

**Time:** an injected clock (`fn now_local_min() -> (day, minute)`) so tests need no waiting; the unit's local time comes from its timezone as
`pi_set_time` set it.

## Testing

Host: the goto test harness (fake guider, viewd, stackd) plus a fake clock. Tests: list order; skip; passed window gives 513 and moves on;
future window waits then runs; window closing stops the stack; wrong goto -> next item; Sun refusal -> next item; daylight -> next item;
stop mid-goto, mid-stack and while waiting each emit the recorded cancel sequence; park mid-plan stops it; second `set_view_plan` replaces
the first; park at the end only when `viewplan_gohome`. Mutation checks on the daylight, window and stop guards.
On the unit, indoors: a two-item plan with short windows through a test client: events and order, the stack refusing in daylight, stop,
and a clean park. Nothing images the sky until a clear night.

## Night record (added to `docs/validation/night-tests.md`)

With the hand-over off and the recorder on, run a real two-item plan and a small mosaic through the app on a clear night. Needed: the stack
stage events inside a plan, `Target` and `ViewPlan` completion states, what stock does for a future window, and the whole mosaic panel
sequence for its own design.

## Not in this design

Mosaic. Its request carries only `{angle, scale, star_map_angle}` and a centre; the panels are stock's own, seen only while stacking, which
the indoor run could not reach.

## Left to the builder

File layout inside `plan.rs`, how the goto job is split for reuse, polling intervals, the timezone source, and the exact event field set
beyond what is recorded (copy the recorded shapes).
