# The 4800 image socket

Observed on the unit on 2026-12-12 by connecting to the stock imager's 4800 on loopback (a plain client, no trace, no module work) while a
stock star view ran in a dark scene, and checked against the open ALP client's reader (`device/protocols/imager.py` in the seestar_alp
project, a public third-party project). Only the framing and the reply texts were recorded; no frame was kept.

## Requests

JSON lines ending in CR LF: `{"id":N,"method":"..."}`. Methods seen answered: `test_connection`, `begin_streaming`, `stop_streaming`,
`get_stacked_img` (and `get_current_img`, seen 2026-12-24, below). Anything else is answered `unknown mothod` (stock's spelling).

| request | reply (code, text) |
|---|---|
| `test_connection` | 0, `server connected!` |
| `begin_streaming` | 0, `done`; then, while a view runs, an image message about every 0.5 s |
| `stop_streaming` | 0, `done`; the images stop |
| `get_stacked_img` with no stack | 0, `there is no image now` |
| anything else | 1, `unknown mothod` |

A connection gets nothing until it sends a request.

## Messages (server to client)

An 80-byte header, then the payload. Header, big-endian:

| bytes | meaning |
|---|---|
| 0-1 | `03c3` |
| 2-3 | `0002` |
| 4-5 | `0050` (the header length, 80) |
| 6-9 | payload size |
| 10 | the payload's first byte |
| 11 | the payload's last byte (so `done` gives `6465`, `server connected!` gives `7321`) |
| 12-13 | byte 12 zero; byte 13 the image type: 1 two bytes a pixel (a live frame), 5 six (a color picture); `00` on a text reply |
| 14 | data type: 0 text, 1 error text, 2 plain binary (a live frame), 3 a zip (the stacked picture) |
| 15 | the request id's low byte (an image carries the id of the `begin_streaming` that started the stream) |
| 16-19 | width, height (images only; 1080 and 1920) |
| 20-23 | zero |
| 24-29 | on an image: `03e8` (a star size times 100), the debayer flag (1 live, 0 color), an image id (`ffff` unset, else counting up) |
| 30-79 | zero |

An image payload is 1080 x 1920 16-bit little-endian words, the Bayer mosaic in stock's orientation (GRBG), 4,147,200 bytes; the values look
like the saved FITS pixels (12-bit data shifted left by 4). Frames came 0.4 to 0.5 s apart (stock reports 2.03 fps, gain 80).

## Not known

The words at bytes 24 to 29 of an image header (`03e8`, `0001`, `ffff` or a small count): meaning not known when this was written; see the
section of 2026-12-24 below. Freestar numbered its live
frames until 2026-12-22. On that day stock's live star frames on the unit all carried `03e8 0001 ffff`, the same pixels and size as ours,
and Freestar now sends the same: the owner's app had shown a live view with the color mosaic visible as alternating rows ("Enhancing"), and
the counter was the one difference found. With `ffff` the owner saw the live view much better in the app.
`get_stacked_img` with a stack present (a zip with `raw_data`, from the ALP reader) is stage 4d.

## What the app does on this socket, and what the header's types are (2026-12-24)

OBSERVED on a second unit (an S50 that is not the maintainer's), on a clear night, in three ways: the front's session recorder
under the hand-over; a second client on stock's loopback 4800; and a pass-through in front of stock's 4800 (outside 4800
redirected to a forwarder that relays both ways and logs request lines, headers and sizes, no pixels). The header's field names
are the seestar-spec's (`spec/media/image-sockets.md`, reply framing: image type at byte 13, data type at byte 14, a debayer flag
at bytes 26 to 27, an image id at 28 to 29), which this note had not been read against.

- **The app asks for its pictures; nothing is pushed during a stack.** Through the pass-through, in one preview and one stack on
  stock: `get_current_img` 4 times (as the view opened), `begin_streaming` 2, `stop_streaming` 1, `get_stacked_img` 11 (about one
  per stacked frame), and `test_connection` every 5 s. On the control connection the app sends nothing during a stack but its
  5 s `test_connection`. A second client that had `begin_streaming` accepted got 51 live frames and then nothing once the stack
  began.
- **Stock answers `get_current_img` and `get_stacked_img` with a zip** whose data type is not 2 (the logger of that run kept only
  the first bytes: `PK`, version 45, a member `raw_data` with a `UT` extra field). The spec gives data type 3 for a zip and image
  type 5 for six bytes a pixel; a third-party client's note of a real stack has it 1080 x 1920 RGB, 16 bits each.
- **The words at bytes 24 to 29 are explained:** `03e8` is a star size times 100, `0001` the debayer flag, and the last an image
  id. On stock's live frames it counted up (0001, 0002, 0004, 0006, ...) and was `ffff` on about every second frame.
- **`begin_streaming` with no view running** is refused by stock: `only available for continuous exposure`.
- **Stock serves one image client.** While a second client held loopback 4800 the app had no image connection at all
  ("Loading Image...", no preview). Watch this socket through a pass-through, not beside the app.
- **What Freestar got wrong, and what the app did with it.** `get_stacked_img` was answered with the zip under a live frame's
  types (image type 1, two bytes a pixel; data type 2, plain). The app read the first third of the zip as a grey 1080 x 1920
  frame: the top third of the picture, three times too large each way, the three colors as fine columns. It is now image type 5,
  data type 3, the debayer flag 0. `get_current_img` was answered `unknown mothod`; it is now the frame last sent to the stream,
  as a plain frame (data type 2) under the request's id, which is what an older stock firmware sends. With no stack
  `get_stacked_img` stays the ok text stock was recorded sending; `get_current_img` with no frame (a view stopped or failed
  drops its last one) is an error text, which has not been observed on stock.
- **Seen in the app (2026-12-24, hand-over on, the same unit; reported in pull request 15):** the live stack shows at normal
  scale and in color on M 37 (7 of 7 frames) and M 42 (14 of 14), and the live preview comes up. The clearing of the last
  frame was added after that run: host-tested only.

## Freestar's side, on the unit (2026-12-12, stage 4c)

`freestar-camerad` and `freestar-viewd` (a cross-built build of the tree, run by hand with the stock world stopped; `freestar-viewd` listened on
127.0.0.1:4810, since stock holds 4800) were driven by a plain client that follows the protocol above. Results:

- `test_connection` and `begin_streaming` answered with headers byte for byte the same as stock's (`03c3...7321...0002...` and `...6465...0015...`).
- `iscope_start_view` (star) on the control socket returned 0 with the `View working` and `ContinuousExposure working` events; six image messages
  followed 0.5 s apart (1.86 fps over the first 3.3 s, 2.0 fps over the run; stock reports 2.03), each 80 + 4,147,200 bytes, 1080 x 1920, with the
  first and last payload bytes in header bytes 10 and 11 and the begin_streaming id in byte 15. Pixel median 512 in a dark room (gain 2 sensor,
  stock 80's equivalent).
- `get_view_state` was `{}` before, the `View working` object with `ContinuousExposure` and `stage` during (shape as stock's), and `View cancel`
  with `mode none` after `iscope_stop_view` (which gave the three cancel events); `stop_streaming` answered `done` and the images stopped.
- The stock world was started again and answers `test_connection` on 4700.

Found on the way: reading the frame buffer a byte at a time was slow (about 0.68 s a frame, the whole of a core) because the driver's DMA
buffer is not cached; one block copy first brings a frame to 0.5 s (the exposure). The camera service, `freestar-capture` and the viewer all use that read.

Not tested: the stock app against it (never to be run on a stock-firmware upgrade risk), a client that connects before the view starts and stays
for several views, two clients at once on the hub, any mode but `star`, a camera failure mid-view (the view thread ends; the state stays `working`,
a known gap below).

**Known gap:** if the camera stream fails during a view, the frame thread exits but `get_view_state` still says `working`; it should become
`fail` with an event. Recorded in `docs/research/deferred.md`.
