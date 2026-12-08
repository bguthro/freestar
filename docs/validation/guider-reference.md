# Stock guider reference capture (2026-12-08, stock boot, read-only)

Plan: `docs/superpowers/plans/2026-12-08-guider-reference-capture.md` (Task 7). Every fact below is OBSERVED unless
marked. Coordinates are replaced by `<coord>`; no serial, licence or network identity is recorded.

## Setup

OBSERVED: unit on a stock boot (`root=PARTUUID=…`, p6 stock root; `zwoair_updater`, `zwoair_daemon.sh`,
`zwoair_guider -H`, `zwoair_imager`, `zwoair_file_server` running). Tools: the unit's `/bin/strace` (attached with
`sudo strace -f -tt -s 4096 -p <guider pid>`, filtered to `read,write,openat,ioctl`), and a 40-line Python sniffer on
an `AF_PACKET` socket (root) for TCP payloads on loopback ports 4400, 4500, 4700 and 4701. **No `tcpdump` was installed**:
the unit has none, and the sniffer needed nothing on disk; it was a script in `/tmp`, removed afterwards (verified).
The owner approved the session; they did not perform an action (capture B), so the mount was never moved. Nothing was
written to `/dev/ttyS3` by us. Raw output stayed in the host scratchpad and is deleted below.

## Idle serial traffic

OBSERVED, 190 s: **no reads or writes on any file descriptor, and no `openat`**, by any guider thread. `/dev/ttyS3` is
fd 14; it is read and written only on demand. The only activity is a thread created and exited every 10.0 s
(`clone` with `CLONE_THREAD`, about 11 ms lifetime, no traced syscalls), from thread 1925. So the stock guider does not
poll the mount at rest; the mount state is fetched when a request needs it.

## 4400 and 4500 traffic at rest

OBSERVED, 190 s idle: the sniffer saw **no payload packets** on 4400, 4500, 4700 or 4701 (file empty). The imager's one
connection to 4400 stays open and silent; there is no keepalive, no `Temperature` event, no periodic event. (The sniffer
was proved working in capture C, which saw 36 packet records.) 4500 had no client.

## Owner action

Capture B ran later the same day; see "Setters (capture B)" below. Still unobserved: `scope_goto`, `scope_sync`, time and
location setters, rate and track-mode setters, and `dither` (it was daytime; goto was excluded for the Sun).

## Getter replies

OBSERVED: a second client connected to 4400 sent one request per second. The guider sent **no greeting** to a new
client (no bytes in 1.5 s; the `Version` greeting from earlier research notes was not seen). Every reply is one line ending
`\r\n`, with members in the order `jsonrpc`, `Timestamp`, `method`, then `result` or `error`, then `code`, then `id`.
`Timestamp` is `<seconds>.<9 digits>`. Replies (coordinate values replaced):

| Request | Reply (after `"jsonrpc":"2.0","Timestamp":"…",`) |
|---|---|
| `test_connection` | `"method":"test_connection","result":"server connected!","code":0,"id":N` |
| `get_connected` | `"method":"get_connected","result":{"mount":0,"mount_name":"Seestar S50"},"code":0,"id":N` |
| `scope_get_equ_coord` | `"result":{"ra":<coord>,"dec":<coord>},"code":0,"id":N` (6 decimals) |
| `scope_get_state` | `"result":{"alt":<coord>,"az":<coord>,"ra":<coord>,"dec":<coord>},"code":0,"id":N` |
| `scope_is_moving` | `"result":"none","code":0,"id":N` |
| `get_app_state` | `"result":"Stopped","code":0,"id":N` |
| `get_setting` | `"result":{"focallength":0,"cali_dur":2000,"max_dec_dur":2000,"max_ra_dur":2000,"max_cali_dist":25,"subframe":false,"lock_pos_sticky":true,"auto_load_calibration":false,"requires_dec_flip":false,"min_star_hfd":1.000000,"multi_star_mode":true,"use_dark":false,"snap_mode":false},"code":0,"id":N` |
| `get_device_state` `{"keys":["camera"]}` | `"method":"get_device_state","error":"method not found","code":103,"id":N` |

Also OBSERVED: `scope_get_equ_coord` made the guider push an unsolicited event to the imager's connection and to ours, just
before the reply: `{"Event":"ScopeTrack","Timestamp":"…","state":"off","tracking":false,"manual":false,"error":"below
horizon","code":270,"route":[]}` (the mount was below the horizon, which is the stated reason). Events have no `jsonrpc`
member. `get_connected` reported `mount: 0` while the mount answered serial commands (meaning not established).

Serial commands the guider wrote for these getters (OBSERVED, `/dev/ttyS3` fd 14): `scope_get_equ_coord` ->
`:GR#`, then `:GD#:GFR2#:GFD2#` in one write, then `:GU#`, `:GAT#`; `scope_get_state` -> `:GA#`, `:GZ#`. Replies are
`HH:MM:SS#`, `±DD*MM:SS#`, `0#`, `-3686400#`, `e5#`, `±DD*MM:SS#`, `DDD*MM:SS#` (a coordinate-valued reply is not
recorded). Reads return in about 3 to 20 ms.

### More getters (OBSERVED 2026-12-08, same stock boot, read-only; coordinate values not recorded)

`scope_get_mode` -> `"result":"eq"`. `scope_get_track_state` -> `"result":false,"code":0,"track_error":"below horizon","track_code":270`
(extra members sit between `code` and `id`). `scope_get_pierside` -> `"result":"unknown"`. `scope_get_track_mode` ->
`{"name":"Sidereal","list":["Sidereal","Solar","Lunar"],"index":0}`. `scope_get_slew_rate` ->
`{"list":["1X","2X","4X","8X","20X","60X","MAX/2","MAX"],"index":7}`. `scope_get_beep_volume` -> error 207 `fail to operate`.
`scope_get_guide_rate` -> error 210 `not supported`. `scope_get_horiz_coord` -> a 2-number array; `scope_get_ra_dec` -> a
3-number array; `scope_get_axle_coord` -> a 2-number array. `get_mount_list` -> `["Seestar S50"]`. `get_pixel_scale` -> `null`.
`can_goto` -> `true`. `scope_get_cap` -> `["position","park","sync","time","location","move","move_timed","ctrl_track","goto","track_mode","horiz_coord"]`.
`get_func_state` -> `{"dark_library":{"is_working":false}}` with no `result` or `code` member.

## Setters (capture B)

OBSERVED 2026-12-08, stock boot, owner at the scope, daytime (so **no goto**). `strace` on the stock guider plus the loopback
sniffer; commands sent to 4400 from the unit, one at a time, 10 s apart. Plan: `docs/superpowers/plans/2026-12-08-guider-setters-capture.md`.
The mount was at home, below the horizon (so the `below horizon` answers). Raw files were deleted from the unit and the host.

| Request | Serial writes (order) | Reply and events |
|---|---|---|
| `scope_abort_slew` | `:Q#` (no reply read) | `"result":0` |
| `scope_speed_move` `{"percent":10,"angle":0,"level":1,"dur_sec":1}` | `:Rvr144.00#`, `:MTe01#`, `:Qn#`, then `:GU#` | `"result":0` returned at once, motion not awaited |
| `scope_speed_move` `{"percent":0,...}` (stop) | `:Qe#`, `:Qn#`, `:Qe#`, `:Qn#` | `"result":0` after about 70 ms |
| `scope_move` `{"direction":"north","duration_sec":1}` | `:R9#`, `:MTn01#` | `"result":0` |
| `scope_move` `["none"]` | `:Q#` | `"result":0` |
| `scope_set_track_state` `[false]` | `:Td#` (1-byte reply `1`) | event `{"Event":"ScopeTrack","state":"off","tracking":false,"manual":true,"route":[]}` before the reply, then `"result":0` |
| `scope_set_track_state` `[true]` | `:Te#` (1-byte reply `0`), `:GAT#` (reply `e5#`), `:GU#`, `:GAT#` (`e5#`) | event `ScopeTrack` as above plus `"error":"below horizon","code":270` before the reply, then `"error":"below horizon","code":270` (no result) |
| `scope_park` `{"equ_mode":true}` | `:hC#`, `:GDd#`, then `:GU#` about every 520 ms until the status shows home, then `:GDd#` twice | `"result":0`; event `{"Event":"ScopeHome","state":"working","lapse_ms":0,"close":true}` right after the reply; about 3.7 s later `{"Event":"ScopeHome","state":"complete","lapse_ms":3703,"close":true,"equ_mode":true}`; `scope_is_moving` answers `"ScopeHome"` while it runs, then `"none"` |

Status strings from `:GU#` (shapes only): moving to home `nhG0101...#`/`nhGW01...#`, at home `nNHG010404...#`; the `:GDd#` axis reply
is a decimal such as `-90.0000#` at home. Reply texts for `:Td#`/`:Te#` are one byte, not `#`-terminated (`1` ok, `0` refused).
The mount's axis coordinate moved by a few degrees from the 1 s north move; park returned it to `-90.0000`.

## Camera and frames

OBSERVED: during 190 s idle and during every getter, no thread opened any file other than `/etc/hosts` once (a name
lookup), and no frame, FITS, shared-memory or camera device was opened or read. Open descriptors: sockets, two pipes, a
timerfd, `/dev/null`, `/dev/urandom`, `/dev/ttyS3`, and `log_guider.txt`. This agrees with
`docs/validation/guider-frame-source.md` (no frame input), but does not show which camera choice runs, since no guiding
action was taken. Streaming on 4500 was not triggered.

## What this changes in the design

- **No greeting on connect** to a second client. Earlier research notes said the guider sends a `Version` greeting; it did
  not to our client. It may be sent only to the imager's first connection (unverified), so the daemon should not send one
  until that is checked against the spec.
- **Reply shape is exact:** `jsonrpc`, `Timestamp`, `method`, `result`/`error`, `code`, `id`, `\r\n`; events lack `jsonrpc`.
- **`get_device_state` answers 103** on the guider: the imager's relay does not rely on it. The gaps document listed it
  as a guider-registered name; it is a string but not a handled method.
- **The guider is request-driven on serial**: no polling. `freestar-guider` should not poll either.
- **Mount reads map to specific `:cmd#` text**, now observed for six commands.
- `scope_get_equ_coord` emits a `ScopeTrack` event as a side effect; the daemon should too.

## Not captured

Capture B (an owner action: park, goto, dither), D (guider restart), 4500 streaming, and any guiding. Raw capture files
were kept only in the scratchpad; the redacted excerpts above are the record. Next time: capture B with the owner moving
the mount, and a `begin_streaming` trial on 4500 to see the frame source.
