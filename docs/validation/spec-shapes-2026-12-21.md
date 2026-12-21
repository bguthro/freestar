# Our API against seestar-spec (2026-12-21)

Checked our replies and events against the spec's resolved JSON schemas (`catalog/*`, seestar-spec at `cb1c987`, 2026-12-01; the
fork has nothing newer). The checker (not committed; a scratch script) loads each method or event card, inlines its `$ref`s and
`allOf`, and flags a wrong type, an unlisted error code and a field the schema does not name. Only paths and types were read from
live replies: no instance values were kept, and the location-bearing getters were not called.

## What ran

| What | How | Result |
|---|---|---|
| Control service through the front on 4705, hand-over on | 28 samples: replies for `test_connection`, `test`, `get_power_supply`, `need_reboot`, `pi_get_time`, `get_view_state` (idle, running, after stop), `get_control_value`, `get_stack_info`, `get_dark_files`, `stop_exposure`, `stop_auto_focuse`, `stop_create_dark`, `iscope_start_view`, `iscope_stop_view`, `set_setting`; events `View`, `ContinuousExposure` | 0 problems |
| Guider on loopback 4400 | 43 read-only calls (`get_*`, `scope_get_*`, `can_goto`, `scope_is_moving`) and the events that came with them (`ScopeTrack`) | 2 problems, both stock behavior (below) |
| Stock's own events from the 2026-12-21 baseline | `View`, `ScopeTrack`, `ContinuousExposure`, `Setting` | 0 problems: the spec describes stock's start and stop events, including `Setting` |
| Events our daemons build (static: every `json!({"Event": ...})` literal in `daemons/`) | key names against each event's properties | 4 events carry keys the spec does not name (below) |
| Params our handlers read | names against the request params of the spec's cards for our methods | no name differs from the spec's except our internal ones (below) |

## Found and fixed

1. **`iscope_stop_view` with a `stage` stopped the whole view.** The spec (READ): a `stage` string stops that one stage, an unknown
   or idle name is no error, and only a missing or non-string `stage` stops everything. The app sends `AutoExp`, `DarkLibrary`,
   `AutoGoto`, `Stack`, `Initialise` and others. The front already handled `Stack` and `AutoGoto`; every other name fell through
   to viewd, which stopped the view (seen live: `AutoExp`, `DarkLibrary` and a made-up name each ended a running star view with
   `ContinuousExposure cancel`, `View cancel`, `View cancel none`). Viewd now answers a named stage with `{code 0, result 0}` and no
   events, and the view goes on. Test: `a_stop_naming_a_stage_leaves_the_view_running`. Installed in release 726 and seen: the three names each answered 0 with no events and the view stayed `working`; a plain stop still ended it.
2. **A second `iscope_start_stack` answered 203 with the text of 259.** The spec's table: 203 is `equipment is moving`, 259 is
   `stack is already running` and is listed for `iscope_start_stack`. Stackd and the front's `Initialise` busy reply now give 259
   for a second stack start; a stack start while a dark or focus run has the camera stays 203. Host-tested only: a live second start would run a stack in the room.

## Spec gaps (stock does this; the spec says otherwise or nothing)

Offered upstream in `guider-gaps-for-seestar-spec.md`:

- `get_pixel_scale` replies `result: null` on the unit (seen on stock, `guider-reference.md`); the spec's schema says `number`.
- `scope_get_beep_volume` replies 207 `fail to operate` on the S50 (the mount has no beep); the spec's error list for it does not include 207.
- `get_stack_state` and `iscope_stop_stack` have no card in the spec and are not in stock's request table: they are our own names on
  the front to stackd socket. `stack-routes.json` also routes them from the app side, which is harmless (stock never sends them) but is
  not a stock method.

## Ours, not in the spec (kept, because the app ran with them; the spec does not name them)

| Event | Key | Where | Evidence |
|---|---|---|---|
| `Stack` | `dropped_reason` | stackd, frame quality gate | ours (2026-12-20); the app shows no sign of minding |
| `DarkLibrary` | `count`, `frames` | stackd | ours; the spec's `DarkLibrary` has `percent`, `lapse_ms`, `stage` |
| `AutoGotoStep` | `lapse_ms` | front goto | ours |
| `PlateSolve` | `ac_count` | front goto | stock's (`goto-stock.md` shows it); the spec has not got it |

## Busy and conflict answers on a stock boot (2026-12-21, hand-over off, wheel closed)

| Call | Stock | Ours (before) | Now |
|---|---|---|---|
| `start_create_dark` while a dark runs | 268 `operation is in progress` | 203 | 268; a second `start_auto_focuse` is 268 too (the spec; not seen on stock) |
| `start_create_dark` during a star view | 524 `function conflict` | 0 (the front stops the view silently, then the dark runs) | 524, from the front (release 733) |
| `iscope_start_stack` during a dark run | 0: stock starts the stack and its `Initialise` runs an autofocus; the dark fails 550 | 203 | unchanged on purpose |
| `iscope_match_target_name`, star view, no pending target | 0 `{original_name: "Unknown", matched_name: "Unknown", changed: false}` | 100 (stock has no view under the hand-over) | unchanged, deferred |
| a second `iscope_start_stack` while stock's `Initialise` is still making its dark | 0, and a third with `restart` false also 0 (stock was stopped within seconds) | 259 | unchanged: 259 is for a stack that is running, which was not reached on stock (the dark would add a master to the library and the autofocus move the focuser) |

The stock star view start also moved the wheel (`WheelMove`), and the stock stop sent `Setting` between the two `View` cancels. Ours now sends
that `Setting` too (the stack look read from stock's settings); `ScopeTrack` stays out (deferred row).

**Side effect to know about:** the `iscope_start_stack` during the dark run was meant as a one-line question and it started stock's whole
`Initialise`, whose autofocus moved the focuser from its earlier position (not recorded; the last known one was from a night) to 1643 on an
indoor scene. The stack, the view and the autofocus were stopped within seconds, and the focuser was moved back to the unit's factory
position, 1563 (`factory_focal_pos` in `ASIAIR_imager.xml`; the stored `focal_pos` is 1563 too). The stock stack start was not repeated.

A separate finding from the same session, under the hand-over: after `stop_create_dark`, starting another dark left stackd unanswering for
tens of seconds. Cause and fix (release 731) are in the deferred row: stackd left its camera connection open after a dark ended. The dark library was
not touched (12 files before and after).

## Not covered

Events from paths that did not run (Wi-Fi, Bluetooth, discovery UDP, updater, fileserver); replies of setters and starters with
real params; the mount-moving methods' success replies; the success reply of `iscope_match_target_name` (needs a star view on a
stock boot).
