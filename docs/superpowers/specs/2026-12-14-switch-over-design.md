# 4z switch-over, and the road to no ZWO software: design

Written 2026-12-14. Status: draft for the owner's approval. Builds on the stage 4 plan (`plans/2026-12-11-imaging-stage4.md`, 4z) and
`research/imager-roadmap.md`.

## Intent

The owner wants two things, in this order: (1) prove that the Freestar imaging stack works with the real phone app; (2) end up with no ZWO
software running on the unit. They also want everything that can be built before a clear night built and tested first, so the night validates
hardware behaviour only, not plumbing.

## Goals

- The app connects to the unit on a Freestar boot, and the camera-dependent methods (live view, stacking, darks, auto-focus, the 4800 frame
  stream, their events) are answered by Freestar's daemons, not by stock.
- Stock keeps answering what Freestar has not replaced yet, so the app keeps working while pieces are retired one at a time.
- Every retirement is reversible: one switch returns to stock for that piece (and the existing boot rollback still returns the whole unit).
- The method list is explicit: every method the app can send is either answered by Freestar, passed to stock, or refused by name.

## Non-goals

- Recording and RTSP (4f is a documented cut; the front refuses those methods by name).
- Bluetooth and the vendor ISP, GPU and Wi-Fi modules (stage 6, a separate programme).
- Anything that needs a clear night to prove (stars in the frame): it is built and host-tested, and listed in `validation/night-tests.md`. Mount and
  focus motion is not in that class: it can be exercised wherever the unit sits, with the unit owner's permission for that motion.

## Anti-goals

- Stopping stock to make room: that takes away everything stock answers that Freestar does not.
- Using the Seestar app for firmware updates. The app run needs the updater refusal (ZWO packages are refused on a Freestar boot) in place first.

## Constraints

CLAUDE.md hard limits apply: never slew toward or near the Sun, no camera module load or unload at runtime, never upload on port 4350 on a stock
boot, the observing site never leaves the unit, clean room. Slews, park, reboot and shutdown need the unit owner's permission (the `seestar` safety
skill's confirmation, or a standing permission given outside the repo); the plan states which tests move the mount. The app is never run by me: the app run is the owner's, with the owner present.

## The hinge, and how it is checked first

**Result, 2026-12-14: approach A is possible.** With the camera nodes hidden from its `/dev`, stock's imager kept one PID for 140 s and answered the
mount, wheel, focuser, status and settings methods ([`validation/camera-less-stock-on-unit.md`](../../validation/camera-less-stock-on-unit.md)). The
text below is the question as it stood before the spike.

The plan assumes stock's imager can keep running while Freestar owns the camera. Stock's world gets a `/dev` that Freestar filters
(`stock-world.sh`), so the camera nodes can be left out of it. **Unknown:** whether the stock imager then stays up and keeps answering the mount,
status and settings methods, or crash-loops looking for its camera. This is tested indoors first (a spike: start stock-world with the camera nodes
hidden, call `test_connection` and a few getters, put it back). The answer picks the approach:

## Approaches

**A. Camera-less stock (preferred, if the spike says stock survives).** Stock-world runs with the camera nodes hidden; `freestar-camerad`,
`stackd` and `viewd` own the camera; the front routes the camera-dependent methods to the stack socket and everything else to stock or
`freestar-system` as today. Smallest change, keeps every stock method working, and each later retirement is a routing-table change.
Trade-off: stock's imager may log errors or misreport camera state (its own `get_device_state` would say no camera), so the front must answer or
merge those fields; also stock may refuse a mount move while it thinks the camera is absent (checked in the spike).

**B. Freestar answers everything (the end state).** The front serves all 285 methods itself and stock-world is gone. This is the destination, reached
by retiring stock's groups one at a time under A: network, power and system (69; five answered today), the rest of camera and recording (46),
mosaic, plans and lists (43), stacking and viewing (34, built), solving and annotation (29, done), focus and filter wheel (26, partly built),
mount and motion (18; the guider is already Freestar's, the goto logic above it is not), polar alignment (12), album, time and location (8).

**C. Stop stock for the run.** Rejected: the app loses everything stock answered, which is most of what it asks.

A is the first step and B is where repeated A-steps end. If the spike says stock does not survive without a camera, the fallback is a
camera-method shim inside stock's world (hold the camera node open but unused) or, last, C for imaging-only proof runs.

## Parts to build (all host-testable)

1. **Front routing to the stack socket.** A route target `Stack` for the camera-dependent methods (taken from the classification), a client for
   `/run/freestar/stack.sock`, request and reply pass-through with the app's framing, and batches that mix owners (split, answer in order).
2. **Events.** The app expects pushed events on 4700; stackd's are polled. The front polls `poll_events` and forwards them in stock's shape,
   merged with stock's own event stream; no event is dropped or duplicated across a reconnect.
3. **4800 served by viewd.** viewd gets a unit, and the 4800 port moves from stock to viewd while stock-world's own 4800 listener is blocked or
   not started (to be checked in the spike).
4. **State merging.** `get_device_state`, `get_view_state` and the camera fields stock would fill (focus, exposure, gain, temperature) come from
   Freestar when the camera is Freestar's; stock's fields for the mount and settings stay stock's.
5. **Method coverage table.** One table, generated from the catalog, that says for each of the 285 control methods who answers it today; a test
   fails if a method has no owner. Refuse-by-name for the cut ones.
6. **Switch and rollback.** A single setting (like `--park-below`, off by default) turns the camera hand-over on; turning it off returns stock to the
   camera at the next restart of the stock world. The hand-over never happens on an unconfirmed release.
7. **Unit files.** Services for `camerad`, `stackd` and `viewd` ordered before stock-world when the switch is on.

## What is proven where

- Host tests: routing, framing, event merge, coverage table, refusals, switch on/off. A fake stack socket and the existing 4800 test client stand in
  for the daemons and the app.
- On the unit, wheel closed: the spike; then the full path driven by a script that speaks the app's protocol (connect, status, start a
  stack, poll events, read frames, stop), with stock-world still running camera-less.
- With the owner, indoors: the Seestar app connects and shows live view and a stack on a dark field (no stars; frames and counters only). This is the
  first app run. It needs the owner and the updater refusal checked first.
- Mount and motion, on the unit, without stars: goto, park, tracking and the guider path through the front, checked against stock's answers and the
  mount's reported position (no pointing accuracy claim without a solve).
- Clear night: stars in the stack, auto-focus, dither, J2000 hints, goto centering and pointing accuracy; the items in `night-tests.md`.

## Retirement order after the first app run

By what the app needs and what is already built: (1) finish the camera and stacking groups; (2) focus and filter wheel (driver built; wheel and
the AF flow around it); (3) mount and motion (goto logic over the Freestar guider; most of it testable without stars); (4) network, power and system (the 64 methods stock still
answers); (5) mosaic, plans and the scheduler; (6) polar alignment; (7) album, time and location residue; then (8) stop starting stock-world.
Each is its own spec and plan, written when the one before is proven.

## Approach decisions made by me (to be confirmed)

- A first, B as the destination, C rejected.
- The spike comes before any build, because it can invalidate A.
- The app run is on a dark field first, with the owner; the night validates only what needs stars.

## Left to the builder

Names, file layout, the exact event envelope (read from `validation/image-socket-4800.md` and the 4700 captures), and the order of parts 1 to 7
(the plan will propose one).

## The stacked picture (added 2026-12-16)

The app (and the open ALP client) asks 4800 `get_stacked_img` after a `Stack` event. Under the hand-over the answer was always "there is no
image now". The client's reader (ALP `device/protocols/imager.py`) fixes the shape: an image message carrying the request's id, width and
height, whose payload is a zip with one member `raw_data` of width × height × 3 little-endian u16 in R, G, B order. The reader looks at no
other header field; the rest follows our frame messages and is not confirmed against stock.

- stackd holds the stack and viewd owns 4800, so stackd writes the picture to `/run/freestar/stacked.rgb` (width and height as LE u16, then
  `raw_data`) after each stacked frame, atomically, and removes it when the stack is cleared or restarted. viewd wraps it on request.
- The zip is stored, not deflated (no new dependency; whether the stock app needs deflate is unknown).
- Values are scaled as the saved FITS is. Stock's `stack.dbe_enable`, read at each start, turns on the gradient removal for this picture;
  the saved FITS is unchanged.
- Saturation, brightness and contrast are not applied: the picture is linear, and whether the app applies these itself is unknown until
  it shows one.
