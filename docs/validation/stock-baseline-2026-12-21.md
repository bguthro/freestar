# Stock baseline, 2026-12-21 (indoors, parked, hand-over off)

What the stock imager does when it owns the camera, recorded so Freestar can be compared with it. The scope was parked indoors with the wheel
closed while the hand-over was switched off (`handover.sh off`, no reboot; stock restarts), then reopened. Calls went through the front on 4705
(which relays to stock with the hand-over off) and, for blank lines, straight to loopback 4700. The hand-over was switched back on afterwards
(`handover.sh on`, wheel closed first and reopened after, both times). Release 719.

## Findings

| Question | Stock | Freestar (hand-over on) |
|---|---|---|
| `get_focuser_caps` | **Aborts the imager** (`caught signal 6`) 0.2 s after the request, with the real camera, so it is not a camera-less problem. The app has no sender for it. Stock restarts in about 12 s. | Answered 207 by the view daemon (route `view`). With the hand-over off the request still reaches stock: see `deferred.md`. |
| `iscope_match_target_name` (no view running) | 100 `invalid request` with no params, `{}`, `{"target_name":"M31"}` and `{"name":"M31"}`. The spec (`seestar-spec`, `catalog/control/methods/iscope_match_target_name.yaml`) says it reads no params and answers 100 when the view mode is not 0 or the camera is not the main one, so this is the wrong-mode error, not a parameter problem. A success reply (`original_name`, `matched_name`, `changed`) has not been seen. | not routed; goes to stock |
| Blank lines on loopback 4700 (`\n`, `\r\n`, `\n\r\n\n`, a blank line before a request in one write, a request split before its newline) | ignored: no reply, the connection stays, the next request is answered normally | the front closes a client that sends a whitespace-only line before the handshake (fail closed) |
| `iscope_stop_view` with nothing running | `0` and **no events**, both on a fresh start and right after a stop | `0` and `View` cancel mode `none` (our own addition, so an app screen out of step can leave the view) |
| A client drops with its view running | the view keeps running (`get_view_state` working, `lapse_ms` still counting) | same |
| A second `iscope_start_view` while one runs | `0`, no events, the view is not restarted | same |
| `get_view_state` after a stop | `{"View": {"state": "cancel", "mode": "none", ...}}` stays (the last state is kept) | same shape |
| Events of `iscope_start_view {"mode":"star"}` | `View` working, `ScopeTrack` off (`manual` true), `ContinuousExposure` working, `ScopeTrack` off (`manual` false) | `View` working, `ContinuousExposure` working: **no `ScopeTrack` events** |
| Events of `iscope_stop_view` on a running view | `ContinuousExposure` cancel, `View` cancel (mode `star`), **`Setting`** `{"wide_cam": false, "stack": {"brightness": 0.0, "contrast": 0.0, "saturation": 0.0, "dbe_enable": false}}`, `View` cancel (mode `none`) | the same without the `Setting` event |

The stack values in stock's `Setting` event are the ones stored then (all defaults here); where stock reads them from is not known.

## Crash reports on the way

The first real crash report went through `freestar-keep-crashes` (release 717): `/home/pi/freestar/crashes/crash_imager_20261221_10_28_33/` on p5,
manifest, dump and a 40-line log tail ending on the `get_focuser_caps` request. Stock also writes `crash_updater_*` and `crash_httpserver_*`
directories (manifest only) at the times the hand-over switch restarted the stock world: probably the processes being stopped (inferred, not checked).
