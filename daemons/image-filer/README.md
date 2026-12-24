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

The conversion is a third version and can be better. It is an automatic midtone stretch: black is the sky
median minus 4 sigma, white is the 99.999th percentile, and the curve puts the sky median at 10% of full scale.
JPEG quality is 85 (thumbnails: long edge 264 px like ZWO's (148 x 264 for a 1080 x 1920 frame), quality 80). The spec does not define a stretch, so this is ours,
fitted on 14 real stacks against ZWO's own JPEGs. On 12 stacks it was not fitted on, the mean difference from
ZWO's JPEG is 4.6 of 255 levels and the sky median is within about two levels. Raw 2-axis frames with a `BAYERPAT`
header (the scope's subs) are demosaiced with plain bilinear interpolation first; each color plane is stretched on its
own (black, white and midtone per plane, as ZWO's JPEGs behave), which removes the green cast raw subs otherwise show.
A better demosaic is future work. The per-plane stretch costs about 0.1 level against ZWO's JPEGs on stacks (4.7).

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
