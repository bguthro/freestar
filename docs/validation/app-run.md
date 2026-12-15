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
2. Wheel check: `get_wheel_position` through `/home/pi/rpc.py`; open it (`[1]`) if the run left it closed.
3. If the unit does not answer: power-cycle it. It boots with the flag file removed only if `off` ran; if not, the boot service (ordered after
   `freestar-confirm`) starts the hand-over again. To boot plain stock once, `sudo rm /home/pi/freestar/camera-handover` first, or `sudo freestar stock`.
4. A failed release rolls back by itself after two unconfirmed boots (the confirm timeout).

## After

Take the three outputs above again, switch the hand-over off (or leave it on if the run was good and the owner wants to keep it), and
fill in the Record.

## Record (to be written by whoever does the run)

| Item | Result |
|---|---|
| Date, release | |
| App version | |
| Connected | |
| Live view | |
| Stack | |
| Anything the app complained about | |
| Stock imager PID stable | |
| Frame/stack/event counts | |
| Switched off cleanly | |
