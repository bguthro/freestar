# Stock guider reference capture (2026-12-08, stock boot, read-only)

Plan: `docs/superpowers/plans/2026-12-08-guider-reference-capture.md` (Task 7). Every fact below is OBSERVED unless
marked. Coordinates are replaced by `<coord>`; no serial, license or network identity is recorded.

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

Capture B ran later the same day; see "Setters (capture B)" below. Capture G (below) then observed goto, eq mode and location. Capture H then observed time, sync (refused), track mode, slew rate, beep and guide rate. Still unobserved: `dither`, the `:SZ#`
compass angle, and a sync that succeeds.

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

## Goto, eq mode and location (capture G)

OBSERVED 2026-12-08, stock boot, owner at the scope, daytime. Target: alt 60 deg, on the side opposite the Sun (95 deg from it, Sun at
25 deg altitude); computed in the driver script, never in a request by name. All coordinates below are redacted (`<lat>`, `<lon>`,
`<ra>`, `<dec>`). Plan context: `docs/superpowers/plans/2026-12-08-guider-setters-capture.md` (extended here with a goto after the owner said go).

| Request | Serial writes (order, reply) | Reply and events |
|---|---|---|
| `scope_set_location` `[lat, lon]` | `:St<lat>#` (reply `1`), `:Sg<lon>#` (reply `1`) | `"result":0` |
| `scope_get_location` | `:Gt#` (`+DD*MM:SS#`), `:Gg#` (`+DDD*MM:SS#`), again once | `"result":[lat,lon]` |
| `scope_set_eq_mode` `{"equ_mode":false}` | `:GU#` (home flag read), `:AA#` (no reply read), then `:St...#` `:Sg...#` again (location re-applied) | event `MountMode` `{"equ_mode":false}` first, then `"result":0`; `scope_get_mode` then answers `"alt_az"` (was `"eq"`) |
| `scope_goto` `{"ra":h,"dec":d}` (RA in hours) | `:CD#` (reply `1`), `:Sr<hh:mm:ss>#` (`1`), `:Sd<+dd*mm:ss>#` (`1`), `:MS#` (reply `0` = accepted), `:GDd#`, then `:GU#` about every 500 ms | `"result":0`; event `ScopeGoto` `{"state":"working","lapse_ms":0,"close":true}` right after the reply; on arrival `ScopeTrack` `{"state":"on","tracking":true,"manual":false,"route":[]}` then `ScopeGoto` `{"state":"complete","lapse_ms":28671,"close":false}`; `scope_is_moving` answers `"ScopeGoto"` while it runs, then `"none"` |
| `scope_get_state` | `:GA#`, `:GZ#`, `:GR#`, `:GD#:GFR2#:GFD2#` | `{"alt","az","ra","dec"}` |
| `scope_park` `{"equ_mode":false}` | `:hC#`, `:GDd#`, `:GU#` about every 500 ms, then `:GDd#` twice, `:Q#` | `ScopeHome` `working` (`close:false`) then `complete` (`lapse_ms` 25998, `close:true`, `equ_mode:false`) |

Notes:
- The goto in alt-az mode wrote **no** `:SZ#` (the spec expects it with a compass angle; none was available here; since 2026-12-21 `scope_sync` sends one itself, from a solved place: `daemons/guider/README.md`) and the mount
  tracked by itself after `:MS#`: no `:Te#`/`:GAT#` was written on arrival, only the `ScopeTrack` on event.
- Status strings during the goto: `nhZW018909992#` ... `nhZW018009992#`; at the end `NhZ018101221#` (capital `N`: tracking), the
  `Z` is alt-az mode where `G` was equatorial, `W` / `E` seen while moving. After park: `nNHZ010404990#`.
- Writes use `*` for degrees and `'` for minutes in `:St`/`:Sg` (`+DD*MM'SS#`), reads return `:` (`+DD*MM:SS#`). The serial longitude
  is **west-positive** (a west-longitude site, sent as a negative east-positive JSON value, is written with a plus sign in `:Sg`),
  while `scope_get_location` returns the east-positive value.
- `:Sr` takes `hh:mm:ss` (RA hours), `:Sd` `+dd*mm:ss`; `:CD#` was the "coordinate set" command in alt-az mode (`:CE#` not seen).
- The unit's clock was **5 hours fast** (it showed the right hour labeled EST, i.e. it is set in UTC but zoned EST). The Sun position
  computed from the unit's clock came out at -5 deg at midday; the check caught it. Anything on the unit that uses time (the
  imager's start, Sun checks, the ephemeris) must not trust that clock before the app sets it.

## Remaining setters (capture H)

OBSERVED 2026-12-08, stock boot, owner at the scope, daytime, commands to 4400 one at a time. Values restored afterwards (track mode
sidereal, slew rate back to MAX, mount parked); the mount's clock was corrected. Dates and offsets are shown as `<...>`.

| Request | Serial writes (reply) | Reply |
|---|---|---|
| `scope_get_time` | `:GL#` (`HH:MM:SS#`), `:GC#` (`MM/DD/YY#`), `:GG#` (`+HH:MM#`) | `["<Y-M-D>T<H:M:S>","<offset>"]` unpadded fields; the first element is **UTC** (local time plus the west-positive offset), the offset is east-positive (`-5`) |
| `scope_set_time` `{"utc":"<iso>Z","offset":"-5"}` | `:SG+05:00#` (`1`), `:SC<MM/DD/YY>#` (`1`), `:SL<HH:MM:SS>#` (local time) | `"result":0`; a following `scope_get_time` showed the new time |
| `scope_sync` `[ra, dec]` | `:Sr<hh:mm:ss>#` (`1`), `:Sd<+dd*mm:ss>#`, `:CM#` (neither answer was seen) | at home (below the horizon) `"error":"below horizon","code":270`, and a `ScopeTrack` `off` event with the same error |
| `scope_get_track_mode` | `:GT#` | `{"name":"Sidereal","list":["Sidereal","Solar","Lunar"],"index":0}` |
| `scope_set_track_mode` `"solar"` / `"Sidereal"` | `:TS#` / `:TQ#` (no reply read) | `"result":0`; the name is case-insensitive |
| `scope_get_slew_rate` | none | `{"list":["1X","2X","4X","8X","20X","60X","MAX/2","MAX"],"index":7}` |
| `scope_set_slew_rate` `1` | none at once; the next `scope_move` wrote `:R3#` then `:MTn01#` (index 7 wrote `:R9#`) | `"result":0` |
| `scope_get_beep_volume` | `:GBu#` (no reply) | `"error":"fail to operate","code":207` |
| `scope_set_beep_volume` `1` | `:SBu1#` (no reply) | `"error":"fail to operate","code":207` |
| `scope_set_guide_rate` `0.5` | none | `"error":"not supported","code":210` |

Notes:
- The mount's own clock was 5 hours fast, like the unit's, until `scope_set_time` set it; `scope_get_time` shows the offset the
  mount holds (`-5` east-positive).
- The beep reads and writes get no reply from this mount, so the S50 has no beep support (207).
- A year whose last two digits are 21 or less fails with 207 (spec, READ); not exercised.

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

## Joystick and open arm (stock boot, 2026-12-14, the owner driving the app)

OBSERVED: the owner approved the window and used the app; strace on the stock guider only (`-e trace=read,write -P /dev/ttyS3`, so
no network traffic and no site data), matched to the app's requests in stock's own `log_imager.txt`. 1332 trace lines, 85 joystick
requests, one open-arm request. The raw trace was deleted from the unit and the host.

**`scope_move_to_horizon` (the app's "open arm")**, request `{"id":121,"method":"scope_move_to_horizon"}`:
- reply `"result":0` after about 20 ms; event `ScopeMoveToHorizon` `working` (`lapse_ms` 0, `close` true) right after;
- serial: `:R9#`, `:Mn#`, then every 0.55 s `:GDd#` (the arm altitude in degrees, -90.0000 at home) and `:GU#`; on the poll that first read
  an altitude of 0 or more (-2.6641, then 0.5863) it wrote `:Q#`; the arm coasted to 1.7707; `:GU#` three more times until the status
  showed idle (`nhZ018401093#` while moving, `nNZ018400090#` idle);
- event `ScopeMoveToHorizon` `complete` (`lapse_ms` 16176, `close` false) when the status showed idle; 15.7 s from `:Mn#` to `:Q#`;
- the `:TQ#`, `:Te#`, `:GAT#` that followed 5 s later came from the app's next request (`iscope_start_view`), not from this method.
Not seen: stock with the arm already open (the guider reads the altitude first and moves nothing, an unobserved choice).

**`scope_speed_move` (the joystick)**, `{"dur_sec":3,"level":0,"angle":18,"percent":1}`, about 2 requests a second while the stick is held:
- two axes, each its own commands, east/west first: rate `:Rvr<r>#` then `:MT<e|w><dur:02>#`, then rate `:Rvd<r>#` then `:MT<n|s><dur:02>#`;
  an axis the stick has no part in gets a quick stop (`:Qe#` or `:Qn#`) instead;
- rate = percent x scale x cosine (east positive) or sine (north positive) of the angle, written `{:.2}`; scale 0.64 at level 0 (64 at full
  stick) and 14.4 at level 1 (1440); an axis under 0.005 counts as no part (angle 90 gave `:Qe#`, angle 180 gave `:Qn#`);
- `percent` 0 is `:Qe#` `:Qn#` `:Qe#` `:Qn#`, as before. Levels 0 and 1 only were seen; the model matched all 85 requests
  (`methods_tests.rs`, `joystick_requests_become_the_commands_the_stock_guider_wrote`).
- After a long hold the app sent about 100 pairs of `:Qe#` `:Qn#` in one second: not understood, not reproduced.

`scope_set_track_state` also arrives from the app (release 407 run, 2026-12-14) as an object, `{"tracking": true}`, not the `[true]` the stock imager sends the guider. The guider took only the array form and answered 106, and the app's continuous-capture start gave up. Both forms are accepted now; the answer to the object form on a stock boot was not observed.
