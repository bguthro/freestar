# First run of the Seestar app against the camera hand-over: the checklist

The run is the owner's, with the owner present. Claude never runs the app. Nothing here has been done yet: the record goes under
"Record" below afterwards. What the hand-over is: [the design](../superpowers/specs/2026-12-14-switch-over-design.md), proved on the
unit without the app in [handover-on-unit.md](handover-on-unit.md).

**The app must never be asked to update the scope.** If it offers a firmware update, decline. The updater on 4350 refuses a ZWO
package on a Freestar boot (code 525, [updates.md](updates.md), the dummy-package row), but the refusal is not a reason to try it.

## Before

1. Release confirmed: `freestar status` says `CONFIRMED`, `pending: no`. (`handover.sh on` refuses otherwise.)
2. The updater refuses on this boot: `ss -ltnp | grep -E ':4350|:4361'` shows `freestar-updater` (not `zwoair_updater`), and `freestar status`
   shows `current:` the release under test. Do not send a package to prove it; the on-unit record in `updates.md` is the proof.
3. The wheel is closed if the run should stack dark frames (`set_wheel_position "[0]"` while the stock imager still runs), open for sky.
   The mount is parked or clear to move. The battery is above 20% (`freestar_battery_*` on port 9479, or `freestar status`).
4. Metrics are up: `curl -s http://UNIT:9479/metrics | grep -c freestar_` is more than 0.

## Switch on

```
ssh pi@UNIT sudo /usr/lib/freestar/handover.sh on
ssh pi@UNIT /usr/lib/freestar/handover.sh status      # on, and camerad, stackd, viewd active
```

The stock world restarts without the camera nodes (a few seconds), then the three daemons start. Wait about 30 s, until a connection works,
before touching the app: `on` returns before the restarted stock imager listens, and a connect in between is refused (the front logs
"imager unreachable").

## The run (owner)

1. Open the app and connect to the scope as usual. Expect: it connects; the camera preview works; the mount and wheel controls answer.
2. Start a live view. Expect frames within a few seconds.
3. Start a stack on the dark field (or the sky). Expect the stack counters to rise and the stacked image to appear.
4. Stop the stack, stop the view, disconnect.

Write down anything the app says that looks wrong: an error toast, a spinner that does not end, a control that does nothing.

## What to read from the unit while it runs (Claude, over ssh, read-only)

- `curl -s http://UNIT:9479/metrics`: the frame counter, stack counters and `freestar_sensor_temperature_celsius` rising or changing.
- `journalctl -u freestar-front -u freestar-stackd -u freestar-viewd -u freestar-camerad --since "-10min"`: no restart loop, no `unavailable`.
  Log lines carry no request or reply bodies.
- `pgrep zwoair_imager` twice a minute apart: the same PID (the stock imager is running camera-less and must not crash).
- `/usr/lib/freestar/handover.sh status`.
- Event names the app sees: from `app_session.py --steps connect,events` run from the Mac in a second connection (the front allows two clients).

## Recording a run (debug only)

The front can record the decrypted session, bodies included (your site is in some of them), for `tools/validation/app_replay.py`:

```
ssh pi@UNIT sudo /usr/lib/freestar/handover.sh record on      # restarts the front: connected clients are dropped
(the run)
ssh pi@UNIT sudo /usr/lib/freestar/handover.sh record off     # restarts the front again
scp pi@UNIT:/home/pi/freestar/recordings/session-*.jsonl <the session scratchpad or a private folder, never the repo>
ssh pi@UNIT sudo rm /home/pi/freestar/recordings/session-*.jsonl      # after the copy; quote the glob
```

Record the same run twice, with the hand-over off and on, then replay the off recording against the on front:
`uv run tools/validation/app_replay.py UNIT recording.jsonl --key <the app key>`. Delete the Mac copies afterwards.

## Abort and roll back

1. `ssh pi@UNIT sudo /usr/lib/freestar/handover.sh off`: stops the daemons and restarts the stock world with its camera.
2. Wheel check: `get_wheel_position` through `/home/pi/rpc.py` (if missing: `scp tools/unit/rpc.py pi@UNIT:/home/pi/`); open it (`[1]`) if the run left it closed.
3. If the unit does not answer: power-cycle it. It boots with the flag file removed only if `off` ran; if not, the boot service (ordered after
   `freestar-confirm`) starts the hand-over again. To boot plain stock once, `sudo rm /home/pi/freestar/camera-handover` first, or `sudo freestar stock`.
4. A failed release rolls back by itself after two unconfirmed boots (the confirm timeout).

## After

Take the three outputs above again, switch the hand-over off (or leave it on if the run was good and the owner wants to keep it), and
fill in the Record.

## Record

### 2026-12-15, release 0.3.1-433-g5fdb525 (owner, with the app; recorded by the front's session recorder, recording deleted after)

| Item | Result |
|---|---|
| Date, release | 2026-12-15, 0.3.1-433-g5fdb525, hand-over on |
| App version | not noted |
| Connected | yes; at each connect the app sent `get_device_state`, `set_setting`, `pi_set_time`, `set_user_location`, `iscope_get_app_state`, `pi_get_ap_channel`; all answered 0 except `pi_set_time` and `set_user_location`, which answered 103 (not seen to matter; both are on the deferred list as guider methods, and whether stock itself answers 103 on 4700 is not known) |
| Open arm | yes: `scope_move_to_horizon` code 0, `ScopeMoveToHorizon` working then complete after about 16 s |
| Live view | yes: `iscope_start_view` code 0, `View working`, `ContinuousExposure working` |
| Continuous capture (5 frames) | yes, owner: it worked and the app left the capture screen. The recording: `iscope_match_target_name` code 100 (known), `iscope_start_stack` code 0, `Initialise` working and complete, five frames of `Exposure` start, downloading, complete and `Stack frame_complete` (every one with 263 too few stars, indoors), `Stack fail` 263, then `View working` and `ContinuousExposure working` about 10 s later (the front's view restart; stock sends it at once) |
| Close the arm | yes: `iscope_stop_view` code 0, `scope_park` code 0, `ScopeHome` working then complete after about 18 s |
| Anything the app complained about | nothing the owner reported |
| Stock imager PID stable | yes (one process) |
| Logs | no restart loop, no `unavailable`; the only front line was an idle client closing at the end |
| Switched off cleanly | recorder off and its file deleted; the hand-over left on |

This run settles the two open app questions from 2026-12-14: the app leaves the capture screen (the live-view restart, releases 422 to 433) and
`get_setting` has all 48 members (release 433).


## The live view's return after a continuous capture, timed (2026-12-17)

Through the front on the unit, `stack.cont_capt` on with `capt_num` 2 (the settings restored after each run), the star view started first, then
`iscope_start_stack`. On release 577 the view came back **30.8 s** after the terminal `Stack` event (twice), not the 10 s first noted. The camera
daemon's socket showed one connection open from the stack's start until 31 s after the terminal event: the stack dropped its stream when the
worker ended, but the second handle kept so a stop can cut it held the connection open, so the camera daemon, which serves one client at a
time, waited on it until its write timed out. On release 579 stackd cuts the connection as the last frame is read; the view was back
**0.87, 0.86 and 0.86 s** after the terminal event in three runs.
