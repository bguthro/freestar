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

## Error codes that differ from the spec's lists (not changed)

Nothing seen on a stock unit settles these, so they stay until stock is observed:

- A dark or focus run started while the same job runs: we answer 203; the spec lists 268 `operation is in progress` for both
  `start_create_dark` and `start_auto_focuse`.
- A dark started while View work is active: spec 206 or 524; we answer 203.
- `iscope_start_stack` while the camera is busy with a dark or a slew: nothing in the spec; we answer 203.

## Not covered

Events from paths that did not run (Wi-Fi, Bluetooth, discovery UDP, updater, fileserver); replies of setters and starters with
real params; the mount-moving methods' success replies; the success reply of `iscope_match_target_name` (needs a star view on a
stock boot).
