# Gaps found while planning the guider daemon, for the seestar-spec maintainers

Plan 1, Task 4 (`docs/superpowers/plans/2026-12-08-guider-daemon-evidence-and-spec.md`). The seestar-spec is CC0 and
vendored here at `cb1c987`; we never edit our copy. This file lists what we found that the catalog does not say, so it
can be offered upstream. Method: whole-string matches in the v3.5.0 armhf `zwoair_guider` and `zwoair_imager`
(`strings`), the v3.5.0 64-bit `zwoair_guider`, the imager's request templates
(`docs/validation/guider-imager-requests.md`) and the decompiled handlers. Nothing here ran on a device.

## Methods the guider registers that the catalog lacks

The imager sends these as hard-coded requests and the 32-bit guider binary carries each name (READ). None has a card in
the **guider** group; all but `scan_am5` have a card in the **control** group (the imager's own methods), so the gap is
the guider-side behavior: it also answers them.

| Method | Template the imager sends | 32-bit guider strings | Card |
|---|---|---:|---|
| `get_app_state` | `{"method":"get_app_state","id":652}` | 1 | control |
| `get_device_state` | `{"id":8123,"method":"get_device_state","params":{"keys":["camera"]}}` | 1 | control |
| `get_setting` | `{"id":7196,"method":"get_setting"}` | 2 | control |
| `set_setting` | `{"id":9581,"method":"set_setting","params":{"guest_mode":%s}}` | 2 | control |
| `test_connection` | `{"id":1156,"method":"test_connection"}` | 1 | control |
| `scan_am5` | `{"method":"scan_am5", "id": 13}` | 3 | none |

Implications (INFERRED from the templates; the replies were not captured):

- `get_device_state` with `keys:["camera"]` asks the guider about its camera; the guider answers its own sections.
- `set_setting` with `guest_mode` is how the imager pushes the guest/master flag to the guider.
- `scan_am5` starts a search for an AM5 mount; the guider calls `CFdHandler::connect_tcp` for it (0x2d958, READ).
  There is no card at all.

Two more, not in the table: `get_fov` is sent by the imager but appears in **neither** guider build (32-bit 0, 64-bit 0),
so it is the imager's own method relayed through its table; `flip_calibration` is sent by the imager and catalogd
under the guider, but is in the 64-bit guider (1 string) and **not in the 32-bit one** (0).

## Differences between the 32-bit and 64-bit builds

Whole-string counts in each `zwoair_guider` (READ):

| Name | 32-bit | 64-bit | What it means |
|---|---:|---:|---|
| `flip_calibration` | 0 | 1 | A request the imager sends that the shipped (32-bit) guider does not register. The daemon must answer it anyway (see the design). |
| `AutoOpenCamera` | 0 | 1 | The card already says "do not assume the 32-bit build sends it". Confirmed: the 32-bit guider has no such string. |
| `AppStateChange` | 0 | 1 | In the 32-bit guider this is not a guider event; it is the imager's own (`NotifyAppStateChange`, imager 0xd1d44). |

The unit runs the 32-bit build, so the 32-bit column is the one `freestar-guider` must match.

## Events the imager consumes

`InitGuiderClient` (imager 0x1102c0) registers six handlers with `CReqWaiter::RegEvent`. The imager forwards **every**
guider event line to 4700 by the substring `"Event":"`; these six are additionally handled locally (READ):

| Event | Members (spec card) | What the imager's handler does |
|---|---|---|
| `MoveByAngle` | `state` in {`start`,`moving`,`complete`,`fail`}, optional `value` (progress) | `handleMoveAngle` (0x10f2fc) does `strstr` for `complete`, `fail`, `cancel` in the raw line. **`cancel` is not in the card's state list.** |
| `GuideStarLostTooMuch` | none (Event, Timestamp) | `handleGuideStarLost` (0x10f24c): if exposing and the exposure mode is 2, starts the find-star-and-guide thread again. |
| `MountConnection` | `arrival` (bool), `device` (string `mount`) | `handleMountConnection` (0x112840) parses `arrival` and `device` as JSON. A malformed line logs `json parse error`. |
| `AutoOpenCamera` | `device` (string) | `handleAutoOpenCamera` (0x112560) parses with the JSON parser. |
| `AppStateChange` | not a guider event in 32-bit | `handleAppStateChange` (0x10fefc) calls `NotifyAppStateChange("guide")`. Only the imager emits it. |
| `MountMode` | `equ_mode` (bool) | `handleModeChange` (0x1122cc) stores `g_mount_is_eqmode` and calls `reconcileStackExposureForMountMode`. |

Consequence: `freestar-guider` should send `MoveByAngle` with `state` text containing `complete` or `fail` (the imager
matches the text, not the field), `MountMode` with `equ_mode`, and need not send `AutoOpenCamera` or `AppStateChange`.
The imager's `CbConnectGuider` also needs the replies described in
`docs/validation/guider-stock-world-without-guider.md`.

## Wide camera and speed_move_ratio

The imager sends `{"method":"speed_move_ratio","params":{"cam_id":%d,"pix_scale":%g,"sel_wide_cam":%d},"id":1228}` from
`GuiderSetCam` on every (re)connect and looks for `"result":0` in the reply (READ). The spec card says `pix_scale` is
stored per camera slot (0 or 1) at once, and that the ratio is -1 when `sel_wide_cam` is false, otherwise computed from
the stored tele and wide scales; the stored values feed `scope_speed_move`.

Implication (INFERRED): the S50 has one camera, so `cam_id` is 0 and `sel_wide_cam` is 0 in practice; a wide-camera mode
is a model-dependent feature (`has_wide_cam` in `zwoair_daemon.sh` starts an `-a` imager). The daemon must still store two
scales and compute the ratio as the card says, because the request shape allows both. Whether any S50 ever sends
`cam_id` 1 is not shown.

## Notes for the maintainers

- Please consider cards for the guider's side of `get_app_state`, `get_setting`, `set_setting`, `test_connection`,
  `get_device_state` and `scan_am5`.
- `MoveByAngle`: the imager also matches `cancel`; the card lists four states.
- `flip_calibration` and `AutoOpenCamera` are absent from the 32-bit guider; the cards could say so.
- `AppStateChange` is an imager event in the 32-bit world; the card's guider-side emitter is 64-bit only.
- Seen on the unit, 2026-12-21 (`spec-shapes-2026-12-21.md`): `get_pixel_scale` replies `result: null` (the card's schema says `number`),
  and `scope_get_beep_volume` replies 207 `fail to operate` on the S50 (the card's error list has no 207).
