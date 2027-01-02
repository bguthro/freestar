# freestar-front

Freestar's front for the stock imager's control port, **TCP 4700**. On a Freestar boot the stock imager requires outside
clients to complete the signed handshake (`get_verify_str`, `verify_client`), take a `key_envelope` and then send
`rpc1:` encrypted records (observed on the unit; see the design's evidence section). The front takes that seam over
without changing what a client sees: it answers the handshake and the `rpc1` encryption itself, keeps one encrypted
session per client, and relays plain JSON to the stock imager on `127.0.0.1:4700` (loopback connections are treated as
verified), one loopback connection per client. From stage 1 it also routes the methods Freestar answers to
`freestar-system` on `127.0.0.1:4706` (see Routing).

Design: `docs/superpowers/specs/2026-12-10-front-daemon-design.md`. The handshake, key envelope and `rpc1` records
live in the shared crate `daemons/seestar-crypto`.

`freestar-front [--config PATH] [--metrics ADDR:PORT]`: `--metrics` (127.0.0.1:9481 on the unit, collected by `freestar-system`) serves `freestar_front_replies_total` by method (a known one, else `other`) and code, `freestar_front_clients` and `freestar_front_refused_total`.

Status: on the unit and used by the phone app (host tests, loopback tests, the seestar_alp interop test
`tools/tests/test_front_interop.py`; the app's runs are in `docs/validation/app-run.md`). Beyond the relay it does more than the first design
said; see "What else the front does".

## How it sits in front of 4700

`freestar-front` listens on **TCP 4705** on all interfaces. While it runs, an iptables-legacy rule redirects TCP 4700
arriving on any interface other than `lo` to 4705:

    iptables-legacy -t nat -A PREROUTING ! -i lo -p tcp --dport 4700 -j REDIRECT --to-ports 4705

`freestar-front.service` adds the rule after the daemon reports ready (`ExecStartPost=+/usr/lib/freestar/front-redirect.sh add`)
and removes every copy of it after any stop, crash or failed start (`ExecStopPost=+/usr/lib/freestar/front-redirect.sh del`),
so the rule never outlives the daemon. Loopback traffic does not pass PREROUTING, so `127.0.0.1:4700` is always the stock
imager itself (the front and Freestar's own daemons use it).

Direct outside access to 4705 is left open on purpose: a client that connects to 4705 gets exactly what it gets on 4700
through the redirect (the same handshake, the same cap), so blocking it would protect nothing (design open item 1).

Per client: the handshake is answered locally; before it completes only `test_connection` is forwarded. After it,
`rpc1:` records are decrypted and forwarded, and the plaintext methods the spec allows (R34) are forwarded as they are;
any other plaintext, a bad record or a replay closes the connection. A request line or decrypted record that serde_json
cannot parse (malformed, or nested past its depth limit of 128) closes the connection, verified or not, and is never
relayed: the refuse filter needs the parse, and the stock imager's parser is more lenient. Once verified, replies and events from the imager
go back encrypted, except replies to plaintext requests. Before verification a client gets the `test_connection` reply
and the imager's events in plaintext (spec events/envelope.md R13: an admitted connection still receives broadcasts),
but not the imager's `Version` greeting, which describes the front's own loopback connection, nor any other reply. A
client that sends no bytes for 15 s is closed, verified or not (spec R40, R41: the front's loopback connection to the
imager is internal and never idles out, so nothing else would free a vanished client's slot). At most `max_clients`
clients are served at once; one more gets the stock `Exceed the maximum number of connections` Alert and is closed.
Request and reply bodies, keys and session values are never logged.

## Guest mode

`set_setting {"guest_mode": true}` is the front's (stock sees every client as local, so its own guest mode cannot work behind the front). The client
that sends it is master; others get only `get_device_state`, `get_phone_list`, `set_setting` (their own `cli_name`, `cli_uuid`, `master_cli`),
`test_connection` and `iscope_get_app_state`, and 103 for anything else. Up to 8 connections. A client is its `cli_uuid`, or its address until it
sends one. It is kept across restarts (`/home/pi/freestar/guest-mode`); turning it off closes the other clients. On the other ports that
can command the unit (guider 4400, 4030 and 4040, Alpaca 11111, stock's 4701) only the master's address is let in while guest mode is on: the
front writes it to `/run/freestar-front/guest-allow`, and `freestar-guest-fence.service` (`guest-fence.sh`, root) makes the firewall rules.
Files (SMB, port 80), the picture streams and ssh are not restricted. Design: `docs/superpowers/specs/2027-01-02-guest-mode-design.md`.

## Routing

After decryption and all of the checks above, each request line is routed by the method classification
(`daemons/system/classification.json`, installed as `/usr/share/freestar/system-classification.json`):

- `answer` and `refuse` methods go to `freestar-system`, over one loopback connection per client, opened by the first
  request that needs it. Its replies and events reach the client exactly as the imager's do (sealed, or plain under R39).
- `write_through` methods (today `set_setting`, when every member of `params` is one the classification lists as owned:
  `lang`, `beep_volume`) go to the stock imager first. On stock's code 0 the same request goes to `freestar-system` and
  the client gets its reply; on a non-zero code the client gets stock's reply and `freestar-system` gets nothing. If
  stock does not answer within 10 s, the client gets the stock error shape with `"error":"timeout"` and code 500, and
  stock's late reply is dropped. If `freestar-system` then does not answer the follow-up within another 10 s, the front
  treats it as lost for that client (see Fallback): the request goes to stock again, whose reply the client gets. A
  request with any member Freestar does not own (including `guest_mode`,
  `master_cli` and `cli_*`), or without an id, goes to stock whole.
- `stock` and `front` methods, and methods the classification does not list, go to the stock imager as before.
- A batch goes to `freestar-system` only if every element is an `answer` or `refuse` method; any other batch goes to
  stock. A batch is never written through, and never split.
- **A `refuse` method never reaches the stock imager through the front, on any path.** The front only sees clients
  that reach 4700 over the network. Loopback clients go straight to the stock imager. That includes the stock
  Bluetooth bridge, `air_ble`, which runs under a Freestar boot and, per `docs/CAMERA_SPEC.md`, relays a paired phone's
  requests to `localhost:4700`. So a paired Bluetooth client is not filtered (`docs/research/deferred.md`). Whenever a request naming one would go to stock
  (a mixed batch, `freestar-system` down, seeding or lost, more than 64 requests waiting on it, or the method listed
  in `to_stock`), the front answers it itself, in the stock reply shape, sealed like any other reply: a single request
  gets its refusal from the classification (the `refuse` entry's first non-zero `reply.codes` and its `reply.errors`
  text, 210 `not supported` today); a batch with any refuse element is answered whole, each refuse element with its
  refusal and every other element with the stock `method not found` (code 103, the classification's top-level
  `errors`). Stock sees none of it. While `freestar-system` is up, a single refuse request, or a batch of only
  `answer` and `refuse` methods, still goes to it as above.
- While a write-through is under way, a request from the same client with the same id is held until it completes,
  meaning the client has its final reply (stock's, or `freestar-system`'s after stock's code 0), and then sent on in
  order, so the replies cannot be swapped. More than 64 held requests closes the client.
- While stock still owes a reply to an earlier request with the same id and method (a stock-bound `set_setting`, or a
  write-through that timed out), a would-be write-through goes to stock plainly, so that reply cannot be taken for its
  own.

**Fallback.** If `freestar-system` cannot be reached when a client needs it (it is seeding, or restarting), that client
is routed to the stock imager (one log line). If its connection is lost, requests it had not answered are sent again to
the stock imager, and any `freestar-system` reply still in flight is then dropped, so the client gets stock's reply
only. Either way the front tries `freestar-system` again on the client's first request for it 10 s or more later. A `freestar-system` reply to an id it was not sent is dropped too
(each drop is logged at debug level with the method and id). If the classification is missing, unreadable,
malformed or not `"version": 1` (including a `refuse` entry without its reply code and text, or no top-level
`errors["103"]`), the front logs once and routes everything to stock, as in stage 0. There is then no refuse list, so
refuse methods reach stock too, as they did in stage 0.

**Switching back.** `to_stock` in `front.json` sends methods (`"pi_get_time"`) or whole groups (`"group:settings"`) to
the stock imager whatever the classification says, except `refuse` methods, which the front then answers itself. It is read when the front starts: change it, then
`sudo systemctl restart freestar-front`.

## Config

`/home/pi/freestar/front.json` (another path with `--config <path>`). A missing file means the defaults; a bad member
keeps its default, with one log line.

| Member | Default | Meaning |
|---|---|---|
| `listen_port` | `4705` | the TCP port the front listens on; always 4705, the port the redirect targets: any other value is logged once and ignored |
| `upstream` | `"127.0.0.1:4700"` | the stock imager it relays to (`ip:port`) |
| `public_key` | none | absolute path of the PEM RSA public key clients' signatures are checked against (the same file the guider's `public_key` names) |
| `max_clients` | `2` | clients served at once, 1 to 8 (8 while guest mode is on) |
| `system` | `"127.0.0.1:4706"` | `freestar-system` (`ip:port`) |
| `classification` | `"/usr/share/freestar/system-classification.json"` | absolute path of the method classification |
| `to_stock` | `[]` | methods, `"group:<name>"` groups, or `"*"` (everything), always sent to the stock imager, except `refuse` methods, which the front answers (see Routing) |

Without a readable `public_key` the front refuses to start (fail closed): it exits before reporting ready, the redirect
is never added, and 4700 stays direct to the stock imager. Keys and `front.json` are never committed; the only PEM files
in the repository are the throwaway test keys.

The unit starts only if `/home/pi/freestar/front.json` exists (`ConditionPathExists`), so a fresh image leaves it
inactive and 4700 direct. After creating `front.json` (with `public_key`), run `sudo systemctl start freestar-front`
or reboot.

## Rollback

    sudo systemctl stop freestar-front

stops the front and removes the redirect, so outside clients reach the stock imager on 4700 directly again.
`systemctl disable freestar-front` keeps it off across boots.

To roll back only `freestar-system` (the front then sends every method to stock, refusing `refuse` methods itself), run
`sudo systemctl stop freestar-system` for this boot only. To keep it off across boots, put `"*"` in `to_stock` (`["*"]`: every method goes to stock) and restart the front. `mask` fails, because the unit file is in
`/etc/systemd/system`. `disable` is not enough, because this unit `Wants=` it. See `../README.md`.

## Building

`os/build.sh` cross-builds it for armhf (`--locked`, from the crates `Cargo.lock` pins), installs it as
`/usr/lib/freestar/freestar-front` and enables `freestar-front.service`. On the host: `cargo test`.

## What else the front does

- **Mount mode** (under the hand-over): `get_device_state`'s `mount.equ_mode` is the guider's (D95; stock's own can be stale).
- **Polar alignment** (EQ mode, under the hand-over; run once on the sky, on a contributor's unit, 2026-12-28, northern hemisphere: both turns go east and the error came down as the knobs were turned; each figure moves as the app's arrow says, 2026-12-30): the front answers `start_polar_align`, `stop_polar_align` and `pause_polar_align` (the app's cancel button; it is answered with `3PPA` `paused` and ends the run, and a resume is not done) (`polar_run.rs`): a goto near the zenith, two turns of the RA axis eastward (a negative `scope_move_left_by_angle`), tracking off, then `EqModePA` with the error after every frame while the knobs are turned (`polar.rs`, `polar_math.rs`; it needs the roll `solve_frame` answers). `{restart: false}` gives one fresh reading and ends it; it ends by itself after 30 minutes. It is refused (207) in alt-azimuth mode and busy (203) while a view plan is on; a re-check with nothing measured moves nothing. A figure is given only while the mount says it is not tracking. A mount that hints too far off is synced from a whole-sky solve while the points are taken. A view that gives no frames ends the run. A stop, park or view stop sends `EqModePA` `cancel`, which the app's screen waits for. The one-star form is not done, and nothing of it has been run in the southern hemisphere (the sign of the azimuth figure and the direction of the turns are unproven there).
- **Do not disturb.** With the flag on, stock's `dark_mode` true and a view running (live view, stack, goto, or the gap between them), the
  power lamp and the four battery lamps are switched off, and off again every 2 s (stock may light them); otherwise they are put back. What they
  were is kept in `/home/pi/freestar/lamps.json`, so a restarted front restores them (`src/lamps.rs`; `pwrled-misc` and `pwm-gpio-misc`).

- **The camera hand-over** (`handover.sh on`; `docs/validation/handover-on-unit.md`). While the flag is set the stock imager runs without
  the camera and the front answers the camera methods itself, from `freestar-camerad`, `freestar-stackd` and `freestar-viewd`: it sends the
  stack methods to stackd and the view methods to viewd, merges their state into `get_view_state` (with the stack's `target_name`), names the target of the view in the `View` event that opens a stack (the app takes its title from it), and passes their events to every client
  (an event pump). With the flag off it is the relay described above. A `start_create_dark` while the view daemon reports a working view is refused with
  524 `function conflict`, as stock does (`initialize::dark_in_view`, seen on the unit), and so is a `start_create_calib_frame` (a bias or flat run; the spec's
  refusal, not seen on a unit); a stack start is not, since stock's stack runs inside the view. The four calibration-frame methods go to the stack daemon, and so does a `stop_func` named `CreateCalibFrame`. `start_create_hpc` (the hot-pixel map; seen on a unit) is refused in a view the same way; otherwise the front answers it at once, closes the wheel, runs the job in the stack daemon and puts the wheel back where it was, as stock does (`initialize::hot_pixels`); a wheel that will not close ends in `CreateHPC fail`, and `stop_func` named `CreateHPC` or a view stop cancels it.
- **The app's goto** (`src/goto.rs`; `docs/validation/goto-on-unit.md`): slew, measure on a 2 s frame (as stock does), correct, and, when
  the hinted solve fails or lands far away, one whole-sky solve and a sync to it. It refuses a target near the Sun.
  While the mount slews, about once a second, the app is sent `ScopeGoto working` with where the mount is (`cur_ra_dec`) and how far it has to go (`dist_deg`), as stock sends them; the app draws the pointing from these (host-tested; missing until 2026-12-24, when nothing moved on the app's chart). `iscope_match_target_name`, which the app asks before a stack and titles the picture from, is answered by the front with the name the view was started with as both names (we match no catalogue; `Unknown` when there is none); unanswered, the title read "Unknown Target". The name is the latest view start's or the running plan item's; a view start without one, a park, a `scope_goto` or a move to the horizon forgets it (the joystick does not).
- **Alpaca switch:** under the hand-over `set_setting {"alpaca_enable"}` goes to `freestar-alpaca` (stock is not told), and its value is put
  into stock's `get_setting` and `get_device_state` replies. Its socket is `/run/freestar-alpaca/alpaca.sock` (`front.json` `"alpaca"`).
- **Interface mode:** `set_setting {"typec_mode": "file" | "net"}` goes to `freestar-usbnet` in the same way, and its value into the same replies.
  Its socket is `/run/freestar-usbnet/control.sock` (`front.json` `"usb"`).
  While an Alpaca exposure runs, a request that takes the camera (a view, goto, stack, plan, polar alignment, exposure or autofocus), or
  moves the wheel or focuser, is answered 268. While a stack start, goto, polar alignment or plan of the front's runs, it sends the
  socket `hold` twice a second, and no Alpaca exposure starts between its steps.
- **Wheel and focuser:** under the hand-over the app's wheel and focus methods go to `freestar-opticsd` (backend `optics` in
  `stack-routes.json`); its events are pumped with the others, `get_device_state`'s `focuser` member is filled from it, the wheel steps below
  move the wheel through it, `stack_lenhance` is read and set there, not in stock, and a completed autofocus is recorded with stock (`set_setting` `focal_pos`).
- **Autofocus from the live view:** the app's `start_auto_focuse` takes the camera from the view (stock keeps its view); the front starts the view again when the sweep ends or is refused, unless the app stopped the view or asked for another view or a plan meanwhile. Seen on a unit indoors (a sweep that found no stars, then the view back); not yet from the app.
- **View plans** (`src/plan.rs`; `docs/validation/view-plan-on-unit.md`): `set_view_plan` runs the items' windows, goto, stack and LP filter, opens the
  wheel after each stack, runs a star auto-focus before each stack when the plan asks (`plan_target_af`), and parks at the end if the plan asks (asked again for up to 20 s while the guider refuses it, as it does after an aborted slew). Every 5 s of an item's stack it reads `get_stack_state`; a state of `fail` (the camera died) starts the item's stack again once (the failed one was saved by stackd) and a second failure ends the item as failed; a read that gets no answer is not a failure. Not kept across a restart of the front.
- **Stack dither** (`src/dither.rs`; design `docs/superpowers/specs/2026-12-22-stack-dither-design.md`): after the app's stack starts (the ordinary start and the one after the
  initialize steps, not a plan's or a mosaic's), a thread reads `stack_dither` `{pix, interval, enable}` from stock's `get_setting`, watches `get_stack_state`'s `stacked_frame`, and every
  `interval` good frames sends the guider `scope_fine_move` for the next step of a golden-angle spiral (at most `pix` pixels from the target) and waits for the mount to stop. Each step is asked from where the mount is to the next point, and the guider clamps a move after
  scaling x by 1/cos(altitude), so a step is cut to what it takes at the mount's altitude (`scope_get_horiz_coord`) and the rest is made up by the next step: the stack does not walk off.
  A declination step (`y`) of 15 px or more is moved on its own first and checked against the stars: the stack daemon's `offset` says where each frame lies, and while the field has shifted less than half the step (the second new frame is looked at) the mount is pushed 75 px (3 arcmin) further the same way, at most six times, because the declination play (D110) is there on some nights only and the mount reports the move either way; with no `offset` or no new frame nothing extra is moved (host-tested; not seen on the sky). A step under way when the watch is stopped is still waited out before the stack daemon is told the mount is still. A mount whose altitude cannot be read is not stepped. A step that moves the mount a degree or more ends the dithering for that stack (host-tested; seen once on the unit, 2026-12-26). A stop of the view ends the watch, and so does a newer stack's; one that ends any other way ends after a few looks at a stack that is not there. No `scope_sync` is sent (what stock syncs to is not known). The step size is `dither_speed_per_pixel` in `front.json` (0.15, the S50's, unless set; 0 never moves the mount). What the user sets is stock's setting `stack_dither` `{pix, interval, enable}`, read when a stack starts and written with `set_setting` (the app's protocol; `seestar_alp` does it). Stock forgets it across a restart, so the front sends its own once at each start: 50 px every 10 frames, or `stack_dither` in `front.json` (`{"pix","interval","enable"}`; `null` leaves stock's). What a client sets afterwards stands until the next start. A fine move is given 30 s to answer. On the sky 0.15 moved the stars by about the pixels asked (2026-12-22, `docs/validation/night-2026-12-22.md`). Around each step the stack daemon is told `mount_moving`, so the frame the step trails is left out. Each step logs the difference of `scope_get_ra_dec` in arcseconds.

**RA wobble correction** (`src/wobble.rs`, off unless `front.json` has `ra_wobble_period_s`; an S50: 598.36). During a stack in EQ mode the front
fits the gears' wave and a drift to the stack daemon's `sky` report and cancels it with guide pulses (`scope_pulse_guide`, a tenth of sidereal,
every 2 s), starting after half a period of frames. The idea and the gear arithmetic are SeeBetterStar's
(<https://github.com/iGio90/SeeBetterStar/blob/main/research/RESEARCH.md>); design `docs/superpowers/specs/2027-01-02-ra-wobble-design.md`.
Host-tested in simulation; not run on the sky.
- **Mosaic** (`src/mosaic.rs`; design `docs/superpowers/specs/2026-12-21-mosaic-design.md`): an `iscope_start_view` for a star with `mosaic {scale, angle}` enabled
  (`|scale| > 1.01` or `|angle| > 0.1`, as the firmware enables it; the scale is kept to the app's 1.0 to 2.0) is a plan of its centers: a lattice over a canvas of the frame times `scale`, turned by `angle`
  (exactly 0.5 degree apart, the outer ones a little past the canvas edge where there is slack, so it is covered whatever the field rotation, but for under half a percent near scale 1.6), visited in a serpentine, 4 frames stacked at each in `MyWorks/<name>_tile_<n>`.
  The app's own `iscope_start_stack` that follows is answered done and sent nowhere (the plan stacks). Each stack a plan starts carries `until`, a minute after the plan itself would stop it (the window's end, its stacking time or dawn), so that a stack whose front has died ends by itself (D90). When the plan ends or is stopped (and has let go of the camera and the claim on the app's stack start) the front asks the
  stack daemon (`compose_mosaic`, which owns the album; the front runs as `pi`) to join the tiles into `MyWorks/<name>_mosaic/Stacked_...fit`. The app's `set_setting {mosaic: {scale, angle}}` asks for a time estimate, which stock refuses with no camera (318, seen on a unit): the front answers `{estimated_hours}` for our own centers (six exposures each). Not done: stock's `mosaic_round`/`progress` fields on `Stack` events, a say in the frames per center (4). Each center is stacked at the app's `exp_ms.stack_l` (10 s when it cannot be read).
- **Opening steps of a stack** (`src/initialize.rs`): the wheel, dark and focus steps stock runs before a capture, and stock's first
  `ContinuousExposure` and `View` events. When a continuous capture ends the front also turns stock's `stack.cont_capt` off, as stock does (on a thread of its own: a slow stock does not hold up events).
- **The app's solve** (under the hand-over, where stock has no camera): `start_solve` takes a 2 s frame and solves it as a goto does (the
  mount's place as the hint, then the whole sky), sends `PlateSolve` `solving` and `complete` or `fail` (251), and moves and syncs nothing;
  `get_solve_result` then answers `{ra_dec, angle}` (215 before a solve or after a failed one). Seen on the unit 2027-01-01 (three fields, 4 to 7 s, within about an arcminute of a blind solve); the `tag` is ours.
- **Moon goto**: a `solar_sys` view start slews with stock's events and no solve; the picture is `freestar-viewd`'s. The app's Moon button sends no
  coordinates: the front computes the Moon's place from the clock and the guider's site (`freestar_sun::moon`, parallax included), slews there, then
  centers the disc (`moon.rs`, `Goto::center_moon`): a 1 ms frame from viewd and the stack daemon's `find_disc` say where the lit part is; when it is
  not in the picture the mount looks around the computed place (two rings of eight, 0.6 and 1.2 degrees); two 0.1 degree test moves (along RA, then
  Dec) measure how the picture shifts, which gives the map from mount moves to picture shifts whatever the mode, roll or handedness; it moves by the
  offset and looks again, up to twelve times, to within 0.05 degree; a move that loses the disc is taken back and tried again at half the size. A look that gets no frame takes the mount back to where the disc was seen; a stop during a look ends the goto as `cancel`. A part move only has to gain that part before the map is measured again. If the disc is not found anywhere the mount is synced on a star field (once per goto): the zenith, else a field 55 degrees of Dec off it on the
  meridian, at least 50 degrees from the Moon; a 5 s whole-sky solve of it, `scope_sync`, back to the computed place, and the search again (`Goto::recover`, `moon::reference_field`).
  No stars solved (cloud, haze), or a field too near the Sun: no sync, and the mount goes back to the computed place. If the disc is still not found the mount ends at
  the computed place and the goto still completes (the app can nudge); the journal says which of the three happened. A start that carries coordinates is slewed to and not centered, and the second slew of stock's sequence is
  then the same slew again; for a computed one the second pass keeps the centered place. Without a site in the guider's file the button is left to viewd.
- **Session recorder** (debug only): `handover.sh record on` writes the decrypted session, bodies included, to a private file on the unit while its flag exists. Nothing else logs a body.

Events: the events the front builds itself (goto, plan, initialize, and the connection-limit `Alert`) come from constructors in `daemons/events`, checked on the host against the spec's schemas. Events it relays (stock's, and the stack and view daemons') are passed on as they come.
