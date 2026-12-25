# freestar-image-filer

Freestar's open replacement for the stock imager's album/file socket on **TCP 4801**: the thumbnails, JPEG
conversions, file downloads and log bundles the phone app fetches from the album.

Design: `docs/superpowers/specs/2026-12-07-image-filer-daemon-design.md`; plan:
`docs/superpowers/plans/2026-12-07-image-filer-daemon.md`; the stock replies it follows:
`docs/validation/image-filer-reference.md`.

Status: built, host-tested (96 library tests, 11 loopback tests, a 1 500-stream fuzz run) and run on the unit on
2026-12-07 (`docs/validation/updates.md`): bind-first, parity with the stock replies, real FITS files, log bundles with
the license redacted, hostile input and the phone's album all pass. Not exercised: the app's log upload (the option
was not found).

## What it serves

The nine methods the stock imager answers on 4801, with the stock reply framing (an 80-byte header, then the
payload) and the stock error texts as observed on the unit:

| Method | Reply |
|---|---|
| `test_connection` | text `server connected!` |
| `get_img_thumbnail` | the stored `_thn.jpg` of a file, or of a folder |
| `get_img_file` | the file from `offset`, as JPEG (`.jpg`) or raw; a FITS file as its pixels (`u16`, little-endian, three planes interleaved, not demosaiced), matched against the stock imager 3.5.0 in the emulator, not on a unit |
| `get_fits_file` | the file, raw or as a one-entry ZIP (`compress`, default true) |
| `get_img_file_in_jpg` | a FITS file, or the first frame of an uncompressed 8-bit AVI, converted to JPEG |
| `get_server_log`, `get_user_log` | a ZIP of the logs (see below) |
| `get_batch_stack_thumbnail`, `get_img_page_thumbnail` | answered with the stock texts (`no image`, `out of limit`); stacked-image storage is the imager's (port 4700) and is not replaced yet |

Names are confined to `/boot/Image`: a root-relative name, one leading `/`, or an absolute `/boot/Image/...` name
all work; anything that resolves outside (a `..`, a symlink) is answered `file not exist`, as a missing file is.
A reply carries at most 64 MiB; a larger file is read in pieces with `offset`. Methods that only the imager's
4800 stream answers (`begin_streaming`, `get_camera_img`, `get_current_img`) get `unknown mothod` here.

The log bundles hold only the kernel log, the `dhcpcd` and `dnsmasq` journals and the stock world's own
`/tmp/zwo/log/log_*.txt`, with the stock entry names. Wi-Fi logs, hostapd logs and anything under `/home/pi`
are never included. The stock imager logs its license check; the serial and the authorization strings
(`sn`, `auth_code`, `digest`, `sign`) are replaced with `<redacted>` wherever they appear in those files: on the
license line, in the shell lines of the check, and anywhere else the same value turns up. Wi-Fi and app credentials
in those files are redacted the same way (a `key=`, `psk=`, `passphrase=` or `password=` value, JSON `"password"`
and `"psk"` strings, and the contents of a `key_envelope` object). The SSID still appears, because the
kernel and `dhcpcd` logs carry it.

## The FITS to JPEG stretch (not optimal)

The conversion is a third version and can be better. It is an automatic midtone stretch with one curve for the three color
planes, measured from each plane's own sky: black is 2.9 sigma (the green plane's) under the sky median, white is the highest of
the planes' 99.999th percentiles above its sky, and the curve puts the sky at 15% of full scale. Each plane's sky comes out
equally bright (which removes the green cast raw subs otherwise show), and light the same height above the sky comes out the
same in every plane, so a white star stays white.
JPEG quality is 85 (thumbnails: long edge 264 px like ZWO's (148 x 264 for a 1080 x 1920 frame), quality 80). The spec does not
define a stretch, so this is ours, fitted to ZWO's own JPEGs: on six stacks of one unit (2026-12-24,
`docs/validation/jpg-stretch.md`) ZWO's curve, fitted plane by plane, has the same black offset (2.7 to 3.1 of green's sigma)
and the same half-grey point in all three planes, and the sky at 37 to 41 of 255. The version before gave each plane a curve
of its own (black 4 sigma, sky at 10%; fitted on 14 other stacks, 4.6 levels from ZWO's on 12 more): the red plane of a stack
is the noisiest, so it was stretched least, stars and nebulae came out green, and the picture was darker than ZWO's. The two
sets of stacks disagree about where ZWO puts the sky (10% there, 15% here); why is not known.
Raw 2-axis frames with a `BAYERPAT` header (the scope's subs) are demosaiced with plain bilinear interpolation first.
A better demosaic is future work.

## Thumbnails and FITS-only users

When a FITS file is converted to JPEG for the first time, the daemon writes `<name>_thn.jpg` beside it so later
album views are fast. Many users keep only FITS files and throw the scope's JPEGs away. For them,
`/home/pi/freestar/image-filer.json`:

```json
{"thumbnails": "never"}
```

stops this daemon writing thumbnails (the default is `"write"`). The file is read on every request, so no restart is
needed. This covers only what this daemon writes; the imager's own JPEG creation belongs to the later 4700
replacement, which will have its own switch.

## Known limits

- The unit has no FITS or AVI sample files yet; the converters are tested on synthetic files until a real FITS is
  supplied at the on-unit step. FITS rows keep file order (the Seestar writes the top row first; checked against ZWO's own JPEG of a real stack).
- Conversions run one at a time, with caps (128 MiB input, 32 Mi samples), because the unit has 1750 MB of RAM
  shared with the stock imager.
- Up to 16 connections; a quiet non-loopback connection is closed after 15 s, as stock does.

Tests: `cd daemons/image-filer && cargo test`; the wire-level tests are in `tools/tests/test_image_filer_*.py`.

## Credits

This software is based in part on the work of the Independent JPEG Group (through the `jpeg-encoder`
crate, license `(MIT OR Apache-2.0) AND IJG`; its license files are in `vendor/jpeg-encoder/`).
