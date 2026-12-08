# SDD ledger — plan: docs/superpowers/plans/2026-12-08-guider-daemon-server-and-mount.md
Pre-flight: no shared interfaces beyond protocol->server->methods->bridge, all in one crate.
Ruling: tests and implementation were written together per task, not watched failing first (RED not observed) — the tests assert exact observed texts so they would fail on a wrong implementation, but the RED step was skipped — cost: a test could be vacuous; two were found and fixed (bridge_read, a leftover fake).
Ruling: the mount fake is a socketpair, not a pty — termios struct differs between the macOS host and the unit's Linux; the driver never uses termios — cost: pty behaviour is untested on the host (plan 4 proves it on the unit).
Ruling: mount setters (goto, park, sync, time, location, speed moves, tracking, rates) are NOT built — none was observed on a device and the plan forbids guessing serial semantics; the getters and :Q# are built — cost: the app cannot move the mount through this daemon until a follow-up.
Ruling: scope_get_mode maps G to eq, Z to az, else none; scope_get_pierside maps E/W to east/west — eq and unknown were observed, the others are INFERRED — cost: wrong name for a mode not seen.
Ruling: scan_am5 answers 210 not supported; flip_calibration and get_device_state stay 103 (the stock 32-bit guider has no flip_calibration string; get_device_state was observed 103) — cost: the imager may log a failure for scan_am5.
Ruling: signed bridge admission is not built and fails closed; set_settings stores but does not apply line settings (no termios) — cost: no baud change via 4040 until built.
Ruling: speed_move_ratio ratio = tele/wide scale when sel_wide_cam and both scales known (INFERRED), -1 otherwise, 300 if wide is selected without both scales — cost: wrong ratio only for a wide-camera model.
Ruling: an unopenable device (absent or held by the stock guider) answers 315 mount is not connected — cost: none.
Task 6: complete (commits 3d7d7c9..90925e0, tests: bash -c '(cd daemons/guider && cargo test --offline) && (cd tools && uv run pytest -q)' → 748 passed in 213.58s (0:03:33))
Setters: Ruling: scope_speed_move implemented only for the observed case (percent, level 1, angle 0 -> :Rvr<percent*14.4>#, :MTe<dur>#, :Qn#); anything else answers 210 — the rate scale and direction mapping were seen once — cost: other angles/levels unsupported until observed.
Setters: Ruling: scope_set_track_state success path emits no ScopeTrack event — only the off and e5 paths were observed — cost: a missing 'on' event.
Setters: Ruling: scope_park's watcher fails after 120 s with a ScopeHome state=fail event and :Q# — the stock timeout is unobserved — cost: park of a slow mount reported failed.
Setters still unobserved and not built: scope_goto (daytime, Sun risk), scope_sync, time, location, slew/guide rate, track mode, beep, eq mode.
Capture G (goto, eq mode, location) done 2026-12-08, owner present, Sun checked from the host clock (the unit's clock is 5 h fast, which the check caught: first two attempts bailed with no motion).
Goto: Ruling: scope_goto sends no :SZ# (none observed without a compass angle) — the spec expects it in alt-az mode with a compass — cost: a goto may aim wrongly if the mount needs the azimuth set first.
Goto: Ruling: ScopeGoto/ScopeHome 'close' flags: goto working=true complete=false; park true/true — three observations disagree (park alt-az showed false/true) — cost: wrong 'close' on some events.
Goto: Ruling: scope_set_eq_mode re-applies the last location this process saw (observed re-sent :St/:Sg); after a restart nothing is re-sent — cost: the mount keeps the old site until the imager sets it.
Still unobserved: scope_sync, time setters, slew/guide rate, track mode, beep, dither, :SZ#.
Capture H (time, sync, track mode, slew rate, beep, guide rate) done 2026-12-08, owner present. Remaining unobserved: dither, :SZ#, a sync that succeeds.
Remaining: Ruling: scope_sync treats a refusal at any step as the tracking reason (:GAT#, 270 below horizon) else 207 — what :Sd/:CM# answered was not seen — cost: a wrong code or a refused sync that succeeds on the mount.
Remaining: Ruling: scope_set_time passes seconds as given (the stock wrote one second less, :SL...52 for ...53) — cost: a one-second clock difference.
Remaining: Ruling: beep and guide-rate answers send :GU# only to detect a dead mount (315); stock sent :GBu# / :SBu<n># which got no reply — cost: none visible.
