# SDD ledger — plan: docs/superpowers/plans/2026-12-08-guider-daemon-on-unit.md
Pre-flight: no shared interfaces beyond the crate's binary name freestar-guider and its config path.
Task 1: complete (unit, stub, stock-world.sh bind and ttyS3 exclusion; tools/tests/test_guider_unit_wiring.py 11 passed with test_stock_world.py)
Task 2: complete in the tree (build.sh builds and installs the crate; the armv7 cross build was run in freestar-os-build: 527488 bytes, offline, locked). Not run: os/build.sh whole-image build, freestar-release build/verify (they produce a release; see Task 3 stop).
Ruling: the go-home flag (-H) is not passed or implemented — what -H does in the stock guider was never established — cost: a stock boot's first-start behaviour (possibly a move to the horizon) is not reproduced.
Ruling: the stub is bound only when ZWO's file exists in the world (it is on p5, always present); if absent a warning is printed and nothing is bound — cost: none (the watchdog cannot start a missing binary).
Task 3 and 4: not started — they need a release image, an upload to the unit and a reboot into Freestar with the owner present; asked the owner before doing any of it.
Task 3: complete on 2026-12-08 (checks 1, 3, 4 observed; 2 and 5 inferred from the process list). Release 0.3.1-103-g217a531.
Task 4: complete 2026-12-08: getters 18/18 vs stock; serial line fix (a88eef9); stale-byte drain (9d5f567); algorithm defaults captured and applied (0a70ab9); stock start-up added (217a531); goto and park run on the unit. Results: docs/validation/guider-on-unit.md.
Ruling: the stock start-up is replicated whole (GV wait, GP, GVT, SH0, time, site) — the cause (time vs site vs SH0) could not be isolated from the log — costs a few harmless extra commands if wrong.
Remaining: fresh-context review of plans 2-4 (no subagent authorized); -H go-home; dither, :SZ#, successful sync unobserved.
Final review: fresh-context reviewer (opus, subagent, owner-authorised) over plans 2-4, 2026-12-08. No Critical; 6 Important, all fixed in one pass:
Final: fixed ack() skipped the stale-byte drain and left the tail of e<N># on the line — an_error_reply_to_an_ack_command_is_read_to_its_end..., a_stale_byte_on_the_line_is_dropped_before_an_ack_command RED→GREEN, suite 113/113
Final: fixed scope_speed_move unbounded rate — speed_move_clamps_the_rate_at_1440 RED→GREEN
Final: fixed goto/park not atomic, park unguarded — a_park_during_a_goto_is_refused..., a_second_park_while_parking_is_refused... RED→GREEN (a motion mutex held from check to watcher start)
Final: fixed start-up clock read before the wait — the_clock_is_read_after_the_mount_has_answered_not_before RED→GREEN
Final: fixed start-up retried forever on every error — a_refused_command_stops_the_retries_but_a_silent_mount_keeps_them_going RED→GREEN
Final: fixed 4030 client slots never freed on hang-up — a_client_that_hangs_up_frees_its_slot_even_if_the_mount_never_speaks RED→GREEN
Final: Ruling: a park during a goto, and a second park, now answer 203 "equipment is moving" — the reviewer's fix; stock behaviour unobserved; abort still stops a motion — costs a client that wanted park-as-stop an extra abort call.
Final: Ruling: a refused start-up command stops the start-up for the life of the process (the imager's own set_time/set_location remain) — costs a mount left without time/site until the service restarts.
Final: minor (deferred): time/localtime_r declared with i64 (c_long on armv7); serial open lacks O_NOCTTY; 8N1 does not clear CSTOPB/CRTSCTS; 4400 cap counts loopback; scope_abort_slew differs from stock on write failure and sends only :Q#; scope_set_time accepts any offset; guide engine can print inf/NaN; get_connected always reports a mount; stale README status and bridge.rs termios comment; goto :MS# errors (e5/e13/e3) collapse to 207; ack waits 2 s where R4 says 1 s.
Final: not on the unit yet: the fix pass needs a new image and a reboot.

Minors worked 2026-12-09 (owner asked for them):
- fixed: time_t read as i64 -> c_long (wiring test); serial open lacked O_NOCTTY (wiring test); 8N1 did not clear CSTOPB/CRTSCTS (pty test RED in the Linux container, then GREEN); guide engine printed NaN/inf (num and f6 tests); scope_set_time accepted any offset and could overflow (offset range test, 207 outside -12..+14); scope_abort_slew now replies 0 on a failed write, 315 with no mount (spec card; two tests); stale README status and bridge termios text updated; the polling wiring test now names the three motion-bound loops.
- Ruling: the 4400 connection cap keeps counting loopback clients — the imager holds one or two of 16 slots, network clients are not starved — costs nothing.
- Ruling: get_connected keeps reporting a mount whenever the serial line is open — telling "open" from "answering" needs a probe write and stock does not probe — a client with a dead mount sees failures on the first real request instead.
- Ruling: the ack timeout stays 2 s where spec R4 says 1 s — more lenient, nothing observed needs it tighter — a mount that stalls 1-2 s makes a request wait 1 s longer before failing.
- goto :MS# error mapping (e13/e3/e5/e6) was done on 2026-12-08 evening (spec R18).
- Known flake: tests/blackbox.rs fuzz test can fail on macOS with "Can't assign requested address" (local ports exhausted by its many connections); passes on rerun.
