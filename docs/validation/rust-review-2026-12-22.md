# Adversarial review of the Rust code (2026-12-22, HEAD 89bae16)

A read-only review by a fresh-context Opus reviewer, asked to look for logic bugs, races, performance bottlenecks and security
defects across every crate under `daemons/`. It read and traced code; it ran `cargo clippy` (clean on imaging, guider, front,
camera) but **executed no scenario**, so each finding below is "confirmed by reading" until a test fails first. Status of each
finding is in the table at the end; the fix commits say which test went red.

Paths are relative to `daemons/`.

## Coverage

| Crate | Read | Depth |
|---|---|---|
| guider, front, system, updater, seestar-crypto | all non-test source | full |
| camera (incl. view/*, shm, v4l2, bins, build.rs) | all non-test Rust | full; the C shims were not read |
| imaging (incl. bins), solver | all non-test source | full, one pass; the `tetra3` dependency was not reviewed |
| fileserver, image-filer, discovery, telemetry, events, sun, sdnotify | all non-test source | full |
| Test files, all crates | grep and excerpts | skimmed |
| `drivers/`, `tools/` | contain no Rust | n/a |

## Findings

**R01. Critical, logic (motion safety): an abort does not stop `scope_move_left_by_angle`.** `guider/src/methods.rs:438-473`; abort
at 585-593. The thread re-sends `:Rvr1440.00#` and `:MTe02#` on every poll (500 ms) until the angle is reached or 120 s pass. It
never looks at `self.stops`. A failed angle read counts as 0 degrees moved, so read failures also keep it driving. Scenario: start a
90 degree move, send `scope_abort_slew`; `:Q#` goes out and the reply is 0; within 500 ms the loop starts the axis again at full
speed and carries on. `scope_move none` has the same problem. Fix: capture `stops` before the spawn, check it before each re-send and
between the two writes, exit as canceled when it changes, give up after a few failed angle reads. Test: fake mount whose angle never
arrives; start, abort, assert no `:MT` after the `:Q#`.

**R02. Important, logic (data loss): a stack that ends by itself is never saved.** `imaging/src/stackd.rs:654-665` (nth continuous
frame), 516-529 (camera failure), 701-703 (`stop`). Both endings set `working = false` without calling `save()`. A later
`iscope_stop_stack` finds `was_working` false and returns early. The next start with `restart: true` clears the stack. Scenarios: a
5-frame continuous capture reports `Stack complete` and writes no `Stacked_*.fit`; in an unattended plan the camera fails after 3
hours, the closing `iscope_stop_stack` saves nothing and the next item clears the stack. What stock saves in continuous mode is
"not seen" in `docs/validation/continuous-capture-on-stock.md`. Fix: save when `stacked() > 0` on both endings, or keep an "unsaved"
flag that `stop()` honors; do not delay the camera release or the terminal event for it. Test: extend
`a_continuous_capture_that_stacked_frames_ends_complete_not_fail` and `a_camera_that_dies_mid_stack...` to stop and assert a
`Stacked_*.fit` exists.

**R03. Important, logic (data loss): some target names make every sub-frame unreadable.** `camera/src/fits.rs:84-86` (`card_str`),
used at `stackd.rs:600`; names allowed by `valid_target` (162-166). The sub-frame writer pads a card to 80 characters but never
truncates, and counts characters, not bytes. `valid_target` allows 64 bytes and non-ASCII. `OBJECT` is the last card, so an 81-byte
card moves `END` off its 80-byte boundary. Apostrophes are not doubled either. The stack writer (`imaging/src/fits.rs:112-130`)
handles all of this. Scenario: target "Škorpion", or any name of 36 or more characters: our own parser finds no `END` and returns
`Truncated`. Overlaps deferred item D01. Fix: use the imaging `card_str` logic in the camera crate and share the one function. Test:
write a sub-frame with each of the three names; assert the header is a multiple of 80 up to `END` and that `solver::fits` parses it.

**R04. Important, race: events are lost when a control call outlasts the front's 8 s poll.** `imaging/src/stackd.rs:414`
(`mem::take`), 905-863 (single-threaded control loop); `front/src/events.rs` `relay`; `front/src/backend.rs:15`. `poll_events`
empties the queue before the reply is delivered. While the control thread is busy, the pump's poll times out at 8 s and
disconnects, but its request stays in the backlog; stackd later serves that dead connection first, takes the events and writes them
to a closed peer. Scenario: the app stops a stack through `iscope_stop_view` with stage `Stack`; the save takes 13.1 to 16.4 s
(`docs/validation/night-2026-12-20.md`); the abandoned poll takes the `Exposure` and `Stack cancel` events and they never reach a
client. The same can lose a continuous capture's terminal event during a slow solve (R05), and then the live view never restarts.
Fix: put events back at the front of the queue if the reply write fails, and skip a request whose peer has hung up; an acknowledged
sequence number is the full fix; moving the save off the control thread removes the main trigger. Test: block `save` longer than a
short client timeout, abandon one poll, poll again, assert the cancel event arrives.

**R05. Important, race/performance: the stackd state lock is held through solve, stack and sharpening.** `imaging/src/stackd.rs:574-596`
(worker), 729-732 (`save`), 556-565 (dark pick and read in `start`). The worker holds `shared` through `live.add`, which includes the
plate solve (the astrometry.net fallback is allowed 30 s, `solver/src/astrometry.rs:25`). `save()` also sharpens inside the lock
although `later()` exists to avoid that. Scenario: a 20 s fallback solve; `get_stack_state` exceeds the front's 8 s;
`front/src/initialize.rs` `start_view` uses `is_ok_and(...)`, reads the timeout as "not stacking" and sends the view start on without
stopping the stack that holds the camera; a timed-out poll also triggers R04. Fix: solve before taking `shared`, lock only to merge
the result; use `later()` in `save()`; in `start_view` treat an error as unknown. Test: a solver stub that sleeps 2 s; assert
`get_stack_state` answers in under 200 ms.

**R06. Important, race: a stop during the opening steps does not prevent the stack.** `front/src/initialize.rs:144-162`, 229-230;
`front/src/goto.rs:646-648`; `stackd.rs:684-687`. Three parts: (1) `stops_the_view` counts only `iscope_stop_view`; while a dark or
focus runs, stackd answers `iscope_stop_stack` with 0 and does nothing because `job != "stack"`, and the sequence sees no cancel;
(2) on the direct path (master present, not continuous) there is no `canceled()` check between `open_position` and
`iscope_start_stack`; (3) `hub.stops()` is captured only after `prepare_stack` and the prelude calls (narrow: needs a stop from a
second client). Scenario: the app sends `iscope_stop_stack` during a 50 s dark and gets 0; the dark finishes and the stack starts
anyway. Fix: count `iscope_stop_stack` as a stop, capture `stops` at the top of `begin`, check `canceled()` immediately before every
start and once after it. Test: fake stackd with a running dark; send `iscope_stop_stack`; assert `iscope_start_stack` is never called.

**R07. Important, race (motion safety): the axis keepalive can move the mount after a stop.** `guider/src/axis.rs:186-210`;
`guider/src/methods.rs:590-591`. `keepalive` copies the rate, releases the lock, runs `guard()` (several serial exchanges), then sends
the copied rate without checking again. The abort path also sends `:Q#` before `drive.forget()`. Scenario: the keepalive waits on
`:GR#` when an abort arrives; `:Q#` is sent and the rate cleared; the guard returns and `:Rv`/`:MT..02#` goes out: up to 2 s more
motion, about 3 degrees at the highest rate. Fix: a generation counter bumped by every stop, re-checked under a send lock shared with
stops; call `forget()` before `:Q#`. Test: fake mount that blocks in `:GR#`; abort; release; assert no `:MT` after `:Q#`.

**R08. Important, race (motion safety): a goto and an axis rate can both start.** `guider/src/methods.rs:300-305`, 504;
`guider/src/axis.rs:106-141`. `motion_busy()` is checked first; `set_rate` then runs `guard()` over serial before it publishes the
rate; a goto checks `drive.active()` once, before taking `motion`. Scenario: connection A sends a rate and is inside `guard()`;
connection B sends `scope_goto`, sees `active()` false and starts the slew; A then publishes its rate and drives the axis during the
slew. Fix: hold `motion` from the busy check through the publish in `set_rate`, and re-check `drive.active()` under `motion` in goto,
park, horizon and angle moves. Test: fake mount blocking in the guard; run both calls; assert exactly one is refused.

**R09. Important, race (motion safety): `scope_sync` can change a goto's target.** `guider/src/methods.rs:910-933`. Sync writes `:Sr`
and `:Sd` without the `motion` lock; goto uses the same mount registers under that lock. Scenario: goto sends its `:Sr` and `:Sd`; a
sync on another connection writes its own `:Sd`; goto sends `:MS#`; the mount slews to a mixed RA/Dec the Sun check never saw. Fix:
hold `motion` across `:Sr`, `:Sd` and `:CM#`; `set_azimuth_from` does a `try_lock` on `motion`, so call it before taking the lock or
pass the guard in. Test: fake mount recording command order with both calls running; assert no sync write falls between a goto's
`:Sr` and `:MS#`.

**R10. Important, logic/race: the movement watcher ignores aborts.** `guider/src/methods.rs:381-433` (`watch`), 604, 751-777. The
watcher captures `stops` but uses it only for a tracking check. After an abort, `moving` stays set until 120 s. `scope_move none`
clears `moving` directly while the old watcher keeps running. Scenarios: park, then abort: every goto or park answers 203 for up to
2 minutes; arm-open, then `scope_move none`, then a new goto: the old watcher clears the new movement's flag or sends `:Q#` into it at
its 120 s limit. Fix: end the watcher when `stops` changes without sending another `:Q#`, and let only the watcher clear `moving`,
matched by an id. Test: park on a fake mount that never arrives; abort; assert a goto is accepted within two polls.

**R11. Important, logic: a failed write is later reported as a saved file.** `imaging/src/fits.rs:133-143`; `stackd.rs:738-743`, 705.
`write_new` leaves the partial file behind when `write_all` fails (`subframe::save` removes it). `save()` treats `Exists` as success.
`stop()` drops the first error with `.ok()`. Scenario: the partition fills during a save and `save_stack` returns 208; the user frees
space and retries; the name is the same, so `Exists` gives code 0 with a truncated FITS and no pictures. Fix: write to a temporary
name in the same folder, `sync_all`, rename without overwriting; at minimum remove the file on error; `camera/src/fits.rs`
`write_new` has the same shape. Test: inject a failing writer; assert no file remains and the retry writes a full one.

**R12. Important, logic: a truncated master dark silently turns darks off.** `imaging/src/darks.rs:65-84`; `stackd.rs:387-392`,
480-486. `pick` keeps a master whose gain cannot be read. `prepare_stack` reports `dark: true` from `pick` alone, but `darks::read`
then returns `None`. Scenario: power is lost during a dark write (or R11); the file name is valid and nearest in temperature; the
front sees "has dark" and never retakes it, so every stack at that exposure runs undarkened. Fix: skip a master that does not parse,
fall back to the next nearest, and make `prepare_stack` use the same check. Test: a truncated `MasterDark_...fit` in the library;
assert `prepare_stack` says `dark: false`. Also: `write_master` records `0.0` C when the temperature is unknown (line 980) although
`sensor_temperature` promises "never a stand-in".

**R13. Important, logic: dark runs of 60 s or longer never finish.** `front/src/initialize.rs:23`, 122-127. `JOB_LIMIT` is a flat
300 s and a dark run is 5 frames. Scenario: a 60 s stack with no master needs at least 300 s plus overhead; the job is stopped at the
limit and the partial run thrown away; the stack then starts with no dark, and the same happens on every later start. Fix: limit =
exposure x count x 1.5 + 60 s for darks. Test: unit-test the limit for 10, 60 and 600 s.

**R14. Important, logic: the 4800 picture server disconnects a live client.** `camera/src/view/server.rs:124-140`. `open` holds a
clone of every accepted socket and finished ones are never pruned; the clone also keeps a finished connection's socket open.
Scenario: the app streams on connection 1; four short connections (for example `get_stacked_img`) come and go; the fourth makes
`open.len()` 5, above `MAX_CLIENTS` (4), and the server shuts down connection 1, the only live one. Fix: shut the socket down at the
end of `connection` and prune finished entries before counting. Test: stream on A, open and close 4 others, publish a frame, assert A
receives it.

**R15. Important, race: a view requested during a restart can be ignored.** `front/src/events.rs:182-224`;
`front/src/initialize.rs:277-282`. `restart_view` reads `h.wanted()` before the start call, which may take many seconds.
`start_view` sees `restarting()`, stores the new wish and answers 0. Nothing compares the wish again after success. Scenario: the
star view is restarting after a stack; the user taps scenery and gets 0; the star view comes up and stays. Fix: keep a generation
with `want`; after a code 0, if it changed, stop and start again before clearing `restarting`. Test: fake viewd with a 1 s start
delay; request scenery at 0.5 s; assert a scenery start follows.

**R16. Important, concurrency: viewd's control socket blocks for up to 20 s or more.** `camera/src/view/control.rs:177-197`, 490-496;
`camera/src/bin/viewd.rs:9-25`. The control socket is single-threaded. `save_frame` waits up to 20 s, and neither `failed()` nor a stop
wakes it. Separately, `stock()` has a 5 s limit per read but no overall deadline and reads up to 1000 lines. Scenarios: the camera
fails while a goto waits for its solve frame, so the user's stop queues behind the full 20 s, past the front's 8 s limit; stock streams
events but never answers a request, so the call hangs as long as events keep coming. Fix: have `failed()` set `Ask::Done(false)` and
notify; give `stock()` one deadline, as `stackd.rs`'s `stock_call` already does. Test: fail the source during `save_frame`; assert it
returns within 1 s.

**R17. Important, logic: a plan does not notice that its stack ended.** `front/src/plan.rs:225-230`. The stacking loop checks the
window, darkness, the cap and cancel, never stackd's state. Scenario: the camera fails 5 minutes into a 3-hour item; the plan idles
for the rest of the window, then reports the item `complete`. Fix: poll `get_stack_state` every few seconds; on `fail`, save (R02),
then restart once or fail the item; do not treat a call timeout as an ended stack (R05). Test: fake stackd that turns to `fail`;
assert the item ends early as failed.

**R18. Minor, logic (safety): the Sun guard accepts an unset clock.** `guider/src/methods.rs:817`, `guider/src/axis.rs:92`; the
front's `near_sun` caller. Known in part as D64. New: `set_azimuth_from` already refuses a clock before `MIN_PLAUSIBLE_UNIX`, and the
Sun checks do not. Scenario: the unit boots with no time and a client sends a goto before the time is set; the Sun is computed for the
wrong date and the check passes. Fix: refuse goto and rates while the clock is implausible. Test: clock at 0; assert 207 and no serial
writes.

**R19. Minor, logic (data loss): `save_site` can erase the guider config.** `guider/src/methods_host.rs:17-26`;
`guider/src/config.rs:30-51`. Any read or parse failure of `guider.json` becomes `{}`, and the file is replaced with only `site`. A
bad `admission` value also falls back to `open`. Scenario: a hand edit leaves a trailing comma; the app sets the location;
`admission: signed`, `public_key` and `device` are gone and the bridge is open from the next start. Fix: start from `{}` only on
`NotFound`, otherwise return the error; consider failing closed on a bad `admission`. Test: invalid JSON on disk; assert an error and
an unchanged file.

**R20. Minor, logic: stopping an autofocus reports a camera failure.** `imaging/src/stackd.rs:1116-1125`, 1075-1078;
`imaging/src/focus.rs:170-178`. `stop_job` sets the flag and cuts the camera; `grab()` then fails and the sweep breaks with
`Focuser("camera")` before it checks `stopped()` again. Scenario: the user cancels focus during an exposure and the app shows
`AutoFocus fail`, error `camera`, instead of `cancel`. Fix: on a grab error, return `Stopped` if `stopped()` is true. Test: the
existing stop test with a source that errors once the cancel hook runs (check whether it wires `with_camera_cancel`).

**R21. Minor, logic: resuming a stack at another exposure stacks nothing.** `imaging/src/stackd.rs:474-488`;
`imaging/src/live.rs:92-95`. With `restart: false` and the same target, the old stack and dark are kept whatever the new exposure is;
every frame then returns `SizeMismatch`, and `live.dropped()` does not count them. Scenario: stop a 10 s stack and resume at 20 s; it
runs all night with `stacked_frame` frozen. Fix: clear (after saving) or refuse when the exposure differs. Test: resume with another
exposure; assert `stacked_frame` grows or the start is refused.

**R22. Minor, race: a quick stop and start of streaming doubles the pictures.** `camera/src/view/server.rs:82-112`. The sender
thread checks a shared flag only between 200 ms waits. Scenario: `stop_streaming` followed at once by `begin_streaming` sets the flag
again before the old thread looks; two threads then send every 4 MB frame until the connection ends. Fix: a new `Arc<AtomicBool>` for
each stream. Test: send both lines together, publish one frame, count one image.

**R23. Minor, race: lost wakeup when a front client closes.** `front/src/net.rs:217-223`, 306-319. `close()` sets `reason` and
notifies without holding `camera_q`. Scenario: the worker has checked `reason` but not yet entered `wait`; the notify is lost and the
worker sleeps forever; the join hangs and one of the 2 client slots leaks (tiny window). Fix: take the `camera_q` lock around
`notify_all`. Test: loop open and close many times and assert the slot count returns to 0.

**R24. Minor, performance: repeated work for every stacked frame.** `imaging/src/live.rs:114`, 151; `stackd.rs:572`, 613. Each accepted
frame is binned and star-extracted three times (quality gate, solve, `frame_stars`). `later()` clones the whole `Stacker` (about
62 MB) for the preview although `finish_covered` uses only the mean and counts; the `m2` planes (about 25 MB) are copied for nothing.
Matters for short exposures. Fix: extract once and pass the stars along; copy only `mean`, `n` and `counts`. Cost not measured.

**R25. Minor, performance/security: fileserver upload cost and slow peers.** `fileserver/src/server.rs:510-520`, 230-241. Every write
walks the whole upload directory while holding the `inflight` lock; `lingering_close` has a 100 ms limit per read but no total
deadline. Scenarios: a 64 MiB upload in 8 KiB writes causes about 8,000 directory walks; a LAN peer that provokes an early error and
drips one byte every 90 ms holds one of 16 slots for about a day. Fix: measure once at the start and again at commit and count in
memory between; cap the linger at about 2 s.

**R26. Minor, security: LAN peers can lock the front out of the guider.** `guider/src/server.rs:12-24`, 180. The 16 connection slots
are shared by LAN and loopback clients. Scenario: a peer opens 16 connections and sends a byte every 14 s; the front's own abort or
park connection is closed at accept. D17 covers only the front's slots. Fix: reserve 4 slots for loopback. Test: fill the slots from
a non-loopback address; assert a loopback client is served.

## Reviewer's suggested order

1. R01, R07 to R10 together: one stop generation and consistent use of `motion` covers most of them.
2. R02, R03, R11, R12: data loss, mostly small changes.
3. R04 to R06, then the rest.

## Checked and found sound

- **seestar-crypto and front sessions:** record parsing, nonce and replay checks, handshake, plaintext allowlist, line caps.
- **Updater:** file-name validation, `create_new` staging, size cap, signature gate before install.
- **Fileserver and image-filer:** path containment, Range and multipart parsing, FITS/AVI bounds.
- **Solver:** FITS size arithmetic is checked for 32-bit, site cards are never stored, allowed-root checks resolve symlinks, request
  lines are capped.
- **Imaging:** precession both ways, the WCS sign convention against the mosaic reader, mosaic-name confinement, 32-bit sizes in
  `read_stack`, Welford and clipping math, focus parabola, preview written by rename.
- **Camera:** shared-memory slot protocol, V4L2 buffer bounds, RTP packetizing, recorder stop.
- **Sun, Moon and sidereal time; sexagesimal rounding; telemetry queues; discovery reply caps.**

Skipped by the reviewer: the C shims, `tetra3`, the full test files, and several weaker suspicions it could not make concrete.

## Status

Filled in as findings are verified and fixed (see the commits; a finding is "fixed" only when its test failed first).

| id | status |
|---|---|
| R01 | fixed: a move by angle ends on an abort and stops after 3 unreadable angles (`an_abort_ends_a_move_by_angle_and_no_timed_move_follows_it`, red then green) |
| R07 | fixed: an `io` lock orders sends against stops; abort paths forget the rates before `:Q#` (`an_abort_waits_for_a_rate_that_is_being_sent_...`, red then green). Tests the ordering property; the exact interleaving cannot be produced because the mount serializes writes |
| R08 | fixed: a starting rate holds `motion` until it counts as running; goto, park, horizon and angle moves re-check the rates under `motion` (`a_goto_and_an_axis_rate_that_start_together_do_not_both_run`, red then green) |
| R09 | fixed by construction: `scope_sync` holds `motion` across its register writes. No failing test: the mount serializes writes, so the gap between a goto's commands cannot be held |
| R10 | fixed: an abort clears the movement flag; a watcher that sees a stop since it started sends no `:Q#` and does not clear the flag (`an_abort_clears_the_movement_...`, red then green). The climb-step `:Q#` gate is untested (the mutation survived) |
| R02 | fixed for a camera that dies: the worker saves what it stacked (`a_camera_that_dies_mid_stack_saves_what_it_stacked_without_being_asked`, red then green). Not done for the end of a continuous capture: what stock saves there is not seen (`continuous-capture-on-stock.md`), so it stays open |
| R03 | fixed: the camera `card_str` is the imaging one (cut, ASCII, doubled quote) (`any_target_name_leaves_every_card_80_printable_characters_...`, red then green) |
| R11 | fixed in imaging and camera: a failed write removes its file (`a_write_that_fails_leaves_no_file_...`; the fix and test were written together, then a mutation that drops the removal failed the test in both crates) |
| R12 | fixed: `darks::pick_readable` skips a master that cannot be read and `prepare_stack` uses it (`a_master_that_cannot_be_read_is_skipped_...`). Not fixed: `write_master` still records 0.0 C when the temperature is unknown |
| R20 | fixed: a grab that fails after a stop is a stop (`a_stop_that_cuts_the_camera_mid_exposure_...`, red then green) |
| R21 | fixed: resuming at another exposure saves the old stack and starts a new one (`resuming_a_stopped_stack_at_another_exposure_...`, red then green) |
| R05 | fixed in stackd: the plate solve runs outside the state lock (`a_slow_solve_does_not_keep_the_state_from_being_read`, red then green). Not done: the front's `start_view` still reads a timed-out `get_stack_state` as "not stacking" (changing it alters the path when stackd is down), and `save()` still sharpens inside the lock |
| R06 | partly fixed: `iscope_stop_stack` now counts as a stop of the opening steps (`a_stop_of_the_goto_alone_is_not_a_stop_of_the_view`, mutation-checked). Parts 2 and 3 (a `canceled()` check before the direct start; capturing `stops` earlier) are open |
| R13 | fixed: a dark run's limit grows with its exposure (`a_dark_run_gets_the_time_its_frames_need_...`, red then green) |
| R14 | fixed: finished connections leave the server's list and close their socket (`short_connections_that_come_and_go_do_not_cut_the_client_that_is_streaming`, red then green) |
| R16 | partly fixed: a camera failure ends a waiting `save_frame` at once (`a_camera_that_fails_while_save_frame_waits_...`, red then green). Open: `stock()` has no overall deadline |
| R22 | fixed: one flag per stream and a check after each received frame (`a_stop_and_an_immediate_begin_leave_one_sender_...`, mutation-checked) |
| R18 | fixed: a goto and an axis rate are refused (207) while the clock is unset (`a_goto_and_a_rate_are_refused_while_the_clock_is_not_set_...`, red then green) |
| R19 | fixed: `save_site` starts from `{}` only when the file is missing; one that cannot be read as an object is left alone and the call answers 207 (`a_config_file_that_cannot_be_read_...`, mutation-checked) |
| R26 | fixed in the guider: the last 4 of 16 connection slots are for loopback (`a_few_connection_slots_are_kept_for_the_machine_itself`). The fileserver half of R25 is open |
| R05 (front part) | fixed: a timed-out `get_stack_state` counts as stacking in the goto claim and `start_view` (`maybe_stacking`; `a_stack_daemon_that_does_not_answer_in_time_...`, mutation-checked). A daemon that is not there is idle |
| R06 (parts 2, 3) | part 2 fixed: the direct start looks for a stop first (`a_stop_that_comes_before_the_direct_start_...`, red then green). Part 3 done (the stop count is taken at the top of `begin`) with no test of its own |
| R15 | fixed: a view asked for during a restart is started after it (`a_view_asked_for_while_one_starts_is_started_after_it`, mutation-checked) |
| R17 | fixed: the plan looks at the stack's state every ten pauses (5 s) and fails the item when it is `fail` (`a_stack_that_fails_ends_its_item_at_once_...`, red then green). The stack is started again once after a failure (`a_stack_that_fails_once_is_started_again_and_the_item_goes_on`); a second failure ends the item |
| R04 | fixed in stackd: a `poll_events` whose client has already hung up is skipped, and events a failed reply write could not deliver go back to the front of the queue (`a_poll_whose_client_has_gone_does_not_take_the_events`, red then green). The put-back has no test of its own (a first write to a closed socket usually succeeds). The save still runs on the control thread, and viewd's control socket was not looked at |
| R23 | fixed: `close` takes the queue lock before it notifies, so the wakeup cannot fall between the worker's check and its wait. a stress test (`many_clients_that_come_and_go_leave_both_slots_free`, 300 opens and closes) can fail but cannot prove it: the window is a few instructions and cannot be forced |
| R25 | fixed: `lingering_close` ends after 2 s (`a_peer_that_drips_bytes_cannot_hold_the_connection_open_...`, red then green); the upload directory is walked at the start and every 1 MiB written, with other uploads' commits added from a counter (the existing `put_cap_sees_files_committed_while_an_upload_is_in_flight` caught my first version, which missed them). A refusal is checked against a fresh walk. No test counts the walks |
| R16 (`stock()` deadline) | fixed: viewd's call to the stock imager moved to `freestar_camera::stock::call`, which has one 5 s deadline for the whole call (`a_stock_that_streams_events_and_never_answers_...`, mutation-checked). The Linux-only `viewd` binary was not compiled here; it is a one-line call to it |
| R24 | fixed in two parts. (1) A snapshot copy (`Stacker::for_finish`) keeps the mean, counts and sizes and leaves the spread planes and the kept first frame behind, over half of the 62 MB the clone took (memory counted from the fields, not measured on the unit). (2) Each stacked frame is binned and searched once: `extract::Detections` (100 stars at most) gives the quality gate all of them and the solver and the registration the brightest 60; `Solver::solve_detected` and `LiveStack::add_detected` take it. Proof the results are the same: `detections_match_what_each_separate_extraction_gives_...` compares quality, `binned(n)`, `stars(n)` and `stars_at_least` with the separate extractions on 8 fields from empty to 400 stars (the brightest n of an extraction for 100 are the extraction for n), the hazy second-pass case and a too-small frame; `a_solve_with_the_stars_already_found_...` compares the solver's reports; `a_stack_gives_the_same_picture_when_the_stars_are_found_once_...` compares the reference stars and the stacked picture; the 58 stackd integration tests pass unchanged apart from the closure signature. Host timing of the three passes: 17 to 24 ms before, 5 to 7 ms after (the unit is not timed). The astrometry fallback path was changed the same way and is covered by the equality test of `stars_at_least`, not by a run of `solve-field` |
| Climb-step `:Q#` gate (R10) | tested: `an_abort_during_the_climb_keeps_the_watcher_from_sending_its_own_stop_...`; removing the `!stopped()` gate makes it fail |
| R07, R09 interleavings | not testable beyond the ordering and exclusion tests already there: the mount serializes writes at the command level, so a test cannot place two commands between the same two serial writes |
| `write_master` 0.0 C | not changed: stock's file name needs a number, and refusing a dark when the sensor temperature cannot be read would stop darks altogether; the owner decides (D78) |
| End of a continuous capture is not saved | not changed: what stock saves in that mode was never seen (`continuous-capture-on-stock.md`); needs a look at stock (D78) |

