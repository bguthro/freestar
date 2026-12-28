# Architectural review (2026-12-25, HEAD 4243b99)

A read-only review of how the parts fit together, asked for as a look at the whole after the bug-level review of 2026-12-22
([`rust-review-2026-12-22.md`](rust-review-2026-12-22.md)). It is **by reading only**: no test was run and no unit was touched, so
each finding is "seen in the code" and none is proven by a failing test.

The earlier review's race findings (R04, R05, R06, R15, R16, R17) have since been fixed, all or in part; that file's status table
says how. Most of them arose where findings A1 to A4 below meet, and some of the fixes are one more check of the same kind
(`maybe_stacking` for R05, the plan's look at the stack's state for R17). R04 is not one of those: the stack daemon now puts back
events it could not deliver.

Revised on 2026-12-26 after the maintainer's review on pull request 17: the order, a first step for A2, the A7 suggestion, the
coverage table and some wording.

Paths are relative to the repo root.

## Coverage

| Area | Read | Depth |
|---|---|---|
| `daemons/front`: `dispatch.rs`, `route.rs`, `backend.rs`, `net.rs`, `events.rs`, `goto.rs`, `plan.rs`, `initialize.rs` | all | full |
| `daemons/front`: `polar.rs` | all | full |
| `daemons/front`: `mosaic.rs`, `moon.rs`, `dither.rs`, `mount.rs`, `session.rs`, `polar_math.rs` | the heads, the public functions, their use of `Hub` | outline |
| `daemons/front`: `lamps.rs`, `recorder.rs`, `config.rs`, `main.rs` | not read | none |
| `os/overlay`: `handover.sh`, `stock-world.sh`, `confirm-timeout.sh`, the front, stackd, viewd, camerad, stock-world, handover, guider, system, confirm and solved units | all | full |
| `daemons/imaging/src/stackd.rs`, `daemons/imaging/src/bin/stackd.rs` | the control loop, `call`, the outline, the stock reads | part |
| `daemons/camera`: `service.rs`, `bin/camerad.rs`, `view/control.rs` | the heads and the accept loops | part |
| Specs: the main design, the switch-over design, the front design; `STATUS.md`, `daemons/README.md`, `method-owners.md` | all | full |
| The guider, solver, drivers, the image build, the stacking maths, the update tooling beyond `confirm` | not read | none |

## Findings, most important first

**A1. The front has become the imager's sequencer, and its state is a bag of counters.**
`Hub` (`daemons/front/src/events.rs:19-54`) holds about ten atomics: `stops`, `goto_cancels`, `plan_cancels`, `wishes`,
`restart_since`, `dither_runs`, `mosaic_running`, `initializing`, `goto_running`, `plan_running`. Goto, plan, initialize, dither and
the view restart each run on a thread of their own and cancel by comparing a counter captured at their start. Nothing states what
the unit is doing now, or who holds the camera and the mount. `goto::busy` (`daemons/front/src/goto.rs:94-106`) is where the
conflicts between them are decided by hand: about ten lines today, over three of the flags. Each new activity adds pairings, and
polar alignment (4h) is next: `daemons/front/src/polar.rs` holds its three-point sequence behind an `Ops` trait with a `canceled()`
of its own, not yet wired to the app, and wiring it adds one more activity that takes the mount and the camera. Suggestion: one
activity state machine with a single owner and a cancel token per activity, before 4h is wired in.

**A2. That sequencer lives in the wrong process.**
It runs inside the LAN-facing daemon that terminates the sessions, and its state is in memory only. A front restart silently ends a
running plan: a crash, or `handover.sh record on|off`, which restarts the front. `freestar-stackd` then stacks on with nothing to end
the item at its window or at dawn, or to park (`daemons/front/src/plan.rs:231`, `265`). Suggestion: move the sequencing into a daemon
of its own and leave the front as handshake and router. At the least, persist the plan.
A first step that needs none of that, and not A4 either (D90): the plan ends an item on the clock, the Sun's altitude and
`get_stack_state`, not on events, so the front can give `freestar-stackd` an end time (the window's end or dawn) when it starts the
stack, and the stack daemon stops itself. That still does not park the arm.

**A3. Camera ownership is arbitrated by the callers, not by the owner.**
`freestar-camerad` serves one client at a time (`daemons/camera/src/service.rs:1`), so `freestar-viewd` and `freestar-stackd` contend
and the front referees. It does so with `CAMERA_USERS` and a silent `iscope_stop_view` sent first
(`daemons/front/src/dispatch.rs:64`, `282`). The view restart is tried 10 times at 400 ms because the view daemon answers 207 until
the stack daemon's stream has closed (`daemons/front/src/events.rs:185-191`). `for_scenery` and `dark_in_view` ask the view daemon for
its state to decide (`daemons/front/src/initialize.rs:327-341`). Any second caller (a plan, a command, a test on the unit) has to
repeat all of it. Suggestion: `freestar-camerad` grants a named lease with a synchronous release, so the hand-off is an acknowledged
step and not a retry loop.

**A4. Events between the daemons and the front have three paths and no sequence numbers.**
The paths are a destructive `poll_events` (`daemons/imaging/src/stackd.rs:487`), events attached to the replies of calls, and events
the front makes itself. Their order is kept by a `relaying` mutex, by `hold_dark_complete` and by a `relay()` made by hand after each
job (`daemons/front/src/events.rs:254`, `daemons/front/src/initialize.rs:145`). The control sockets are single-threaded with one
request per connection (`daemons/imaging/src/stackd.rs:1000`), and long work runs on that thread, so a timeout has to be interpreted,
as `maybe_stacking` does (`daemons/front/src/goto.rs:540`). Suggestion: one ordered log per daemon, read with a cursor
(`poll_events {since}`), which survives a front restart and allows a second consumer. Moving the sequencer out (A2) is
easier with it; A2's first step does not need it.

**A5. Stock is still the settings store, the wheel, the focuser and the mount-position source for every Freestar daemon.**
`freestar-stackd` makes seven kinds of call to `127.0.0.1:4700` (`daemons/imaging/src/bin/stackd.rs:257-280`); the front and the view
daemon do the same. There are four separate "call stock" implementations: `daemons/front/src/initialize.rs:40`,
`daemons/imaging/src/bin/stackd.rs:92`, `daemons/camera/src/stock.rs:12` and `daemons/system/src/stock.rs:79`. The stack daemon asks
stock where the mount points, which stock gets from Freestar's own guider. The switch-over design's retirement order lists method
groups but not this dependency, and stock answers 366 of the 404 catalog methods today
([`../research/method-owners.md`](../research/method-owners.md)). Suggestion: one shared client crate now, so that retiring stock is
a change in one place; ask the guider directly for the position.

**A6. Privilege is inverted.**
The front and the guider are unprivileged with `NoNewPrivileges`. `freestar-viewd` runs as root, listens on `0.0.0.0:4810` and RTSP
`0.0.0.0:4555`, and has the C encoder shims in its process (`os/overlay/etc/systemd/system/freestar-viewd.service`).
`freestar-stackd` and `freestar-camerad` are root too. The updater and logship units have no `NoNewPrivileges`, and `pi` has sudo
without a password. The guider's admission defaults to open and the 4700 key is public, so the real trust boundary is the LAN;
that is worth writing down as a decision.

**A7. Confirming a release proves too little.**
`freestar-confirm.service` needs only the stock world and an IPv4 address, and `confirm` just clears `pending`
(`os/update/freestar_update/cli.py:163`). A release whose updater, front or guider crash-loops is confirmed, and rollback is then by
SSH only. Suggestion (D91): also require the updater's port (the door to the next release) and the guider's READY. A daemon can
report READY and then crash, so one look is not enough: wait a while, then confirm only if neither has restarted since
(systemd's `NRestarts` is 0 and both are still active).

**A8. Method ownership is spread over five places, and the table cannot say "front".**
The places are `daemons/system/classification.json`, `daemons/front/stack-routes.json`, the special cases in
`daemons/front/src/route.rs:136-153`, `CAMERA_USERS`, and the ladder of method names in `daemons/front/src/net.rs:344-373`.
`iscope_match_target_name` is listed as `view` but the front answers it (`daemons/front/src/goto.rs:526`). `set_view_plan`,
`clear_view_plan` and `stop_func` are hard-coded (`daemons/front/src/route.rs:146`) and absent from the file, so `method-owners.md`
counts them as stock's. The switch-over design's goal that "the method list is explicit" is met only in part. Suggestion: `front` as
an owner in one table, with `CAMERA_USERS` and the ladder made from it.

**A9. Lower priority.**
The multi-model goal (D8, G7 of the main design) has no boundary in the code: model detection exists only in the discovery daemon,
and the sensor's geometry is written as literals in the solver, the imaging crate and the front. There is no Cargo workspace, and
there are four FITS modules (camera, imaging, solver, image-filer); R03 of the earlier review was two of them drifting apart.

## Reviewer's suggested order

Revised: the first version put A4 first and so left A2's gap (a stack with nothing to stop it at dawn) behind a refactor.

1. Now: A7, and A2's first step (the end time given to the stack daemon). Both are small and neither waits on anything.
2. Before polar alignment (4h) is wired in: A1 and the rest of A2 together. The state machine is what the sequencer should be when
   it moves out of the front.
3. A6: small changes to units, independent of the rest.
4. When something forces them: A4 (the sequencer moving out, or a second consumer of the events), A3 (a second caller of the
   camera), A5 and A8 (a stock method group being retired), A9 (a second model or a second FITS bug).

## Found sound

- The stock world's isolation (`stock-world.sh`): the filtered `/dev`, the masked OTP, the blocked ZWO upgrade, the guider stub.
- The guider as the single door to the mount, with the Sun rule in one shared crate (`daemons/sun`).
- The redirects tied to the life of their units, so 4700 and 4800 are never sent to a closed port.
- Refused methods never reaching stock on any path, the fall back to stock included.
- The events registry, and the habit of recording what was seen on the unit.

## Status

Nothing here is verified or fixed yet. Filled in as findings are taken up.

| id | status |
|---|---|
| A1 | open |
| A2 | open; the first step (D90 in [`../research/deferred.md`](../research/deferred.md)) is built, host-tested |
| A3 | open |
| A4 | open |
| A5 | open |
| A6 | open |
| A7 | built, seen on the unit; D91 |
| A8 | open |
| A9 | open |
