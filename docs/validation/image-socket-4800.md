# The 4800 image socket

Observed on the unit on 2026-12-12 by connecting to the stock imager's 4800 on loopback (a plain client, no trace, no module work) while a
stock star view ran in a dark scene, and checked against the open ALP client's reader (`device/protocols/imager.py` in the seestar_alp
project, a public third-party project). Only the framing and the reply texts were recorded; no frame was kept.

## Requests

JSON lines ending in CR LF: `{"id":N,"method":"..."}`. Methods seen answered: `test_connection`, `begin_streaming`, `stop_streaming`,
`get_stacked_img`. Anything else is answered `unknown mothod` (stock's spelling).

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
| 12-13 | `0001` on an image, else `0000` |
| 14 | code: 0 reply, 1 error reply, 2 image |
| 15 | the request id's low byte (an image carries the id of the `begin_streaming` that started the stream) |
| 16-19 | width, height (images only; 1080 and 1920) |
| 20-23 | zero |
| 24-29 | on an image: `03e8`, `0001`, then a word that was `ffff` or a small number (`00ac`, `00ad`, `00af`); **meaning not known** |
| 30-79 | zero |

An image payload is 1080 x 1920 16-bit little-endian words, the Bayer mosaic in stock's orientation (GRBG), 4,147,200 bytes; the values look
like the saved FITS pixels (12-bit data shifted left by 4). Frames came 0.4 to 0.5 s apart (stock reports 2.03 fps, gain 80).

## Not known

The words at bytes 24 to 29 of an image header (`03e8`, `0001`, `ffff` or a small count) were sent by Freestar as `03e8`, `0001`, `ffff`
without knowing what they carry. The open client ignores them; the stock app has not been run against Freestar (and must not be, on a
stock-firmware upgrade risk). To settle before the switch-over, by an owner-approved app run on a Freestar boot.
`get_stacked_img` with a stack present (a zip with `raw_data`, from the ALP reader) is stage 4d.
