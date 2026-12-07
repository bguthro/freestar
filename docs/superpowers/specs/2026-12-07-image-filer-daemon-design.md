# Freestar image-filer daemon: the imager's TCP 4801 album/file socket

Status: **draft for the owner's review** (written 2026-12-07; nothing is built). Owner decisions 2026-12-07: use the
JPEG library (carry its IJG credit); the name `image-filer`; real FITS files will come from the owner's NAS or
external drive when the on-unit plan needs one. Labels as elsewhere:
READ (spec read), OBSERVED (date), INFERRED, unresolved; "my call" marks a decision the owner did not make.
Wire facts come only from `seestar-spec` (`spec/media/files-and-album.md`, `spec/media/image-sockets.md`,
`catalog/files/`, CC0). No ZWO binary or script was read for this design (clean room). Units here are the
owner's own scope, read-only checks only.

## 1. Intent

The phone app opens TCP 4801 to download album files: thumbnails, full-size JPEGs of FITS files, and the
support log bundle. Today the stock imager serves it. This daemon serves it instead, so the imager no
longer owns that port. It is the fourth open replacement (updater, file server, discovery, now this) and the
first that converts data (FITS to JPEG) and writes into the owner's image store.

Why now: the port-carving probe (OBSERVED 2026-12-07, `docs/validation/updates.md`) showed the imager keeps
running when someone else holds TCP 4801, so the port can be taken without touching the imager. The serial
bridge was the other candidate and is parked (`2026-12-07-serial-bridge-parked.md`).

## 2. Goals, non-goals, anti-goals

**Goals**
- G1: serve all nine registered methods on 4801 with the spec's request grammar and 80-byte reply framing, so
  the app's album, thumbnail, big-photo and log-upload flows work.
- G2: no ZWO daemon is needed: everything comes from the image store and the host.
- G3: a client sees stock behaviour whenever the spec defines it; where it does not, the deviation is written
  down here and in the README.
- G4: a config switch for people who keep only FITS and want no JPEG files written by this daemon (§6).
- G5: Rust, one binary, same conventions as the other daemons; no scope-model constants (nothing here is
  model-specific).

**Non-goals**
- The image sockets 4800 and 4804 (live and stacked frames), the album methods on 4700 (`get_albums`,
  `fits_to_jpg`, edits), HTTP 80 (already `freestar-fileserver`), and the imager's own JPEG creation when it
  saves frames (§6.2).
- Authentication: none is required on 4801 (READ, `files-and-album` R3).
- Making the stretch good (§5.3).

**Anti-goals** (a failure even if it "works")
- Serving a file outside the image store (stock does not confine names, R8; ours must).
- Writing anything except the `_thn.jpg` the spec describes, and not even that when the owner has turned it off.
- Leaving a scratch archive behind, or running a shell command, to build a log bundle.
- Letting one slow or hostile client stall the others or exhaust memory.

## 3. Constraints

- TCP 4801 on all interfaces, unprivileged port: no capabilities. Runs as `pi`, `NoNewPrivileges`,
  `ProtectSystem=full`, which makes `/boot` (so `/boot/Image`) read-only to the service, so the unit needs
  `ReadWritePaths=/boot/Image` for the `_thn.jpg` write. `freestar-fileserver.service` has no such line (it writes
  only under `/tmp`), so this is new. OBSERVED 2026-12-07 on stock: `/boot/Image` is exFAT on p8, mounted `rw`
  with `uid=1000,gid=1000`, and `pi` can create a file there. Checked by a create and delete of one empty
  file. If the `ReadWritePaths` write does not work on the unit, the thumbnail write and §6.1 need a rethink.
- Bind-first, `Type=notify`, `Before=freestar-stock-world.service`, no `SO_REUSEADDR` (if the bind fails it
  retries and never shares the port with the stock imager).
- Freestar boots only; the stock boot never runs it.
- Image root `/boot/Image` (OBSERVED 2026-12-07; the same root `freestar-fileserver` serves).
- Reproducible image build; armv7 cross-build in `os/build.sh`.

## 4. Approaches considered

For which methods to serve (the owner chose option 2 on 2026-12-07; the nine-method request was narrowed
because two methods have no host source):

1. Invent the two unresolved methods. Rejected: no client expects them and they would diverge from stock.
2. **Seven real methods, two answered with the stock "no image" text.** Chosen. The two are
   `get_batch_stack_thumbnail` (reads a cache in the imager's memory) and `get_img_page_thumbnail` (page
   numbering and assembly are unresolved in the spec). Outside an active batch stack stock gives the same
   "no image" answer, so a client cannot tell the difference then.
3. Proxy the unresolved two to the stock imager. Impossible: holding 4801 removes the imager's own listener.

For the daemon's shape: one crate, one listener, a thread per connection with a connection cap, the shared
line reader (as discovery), a pure protocol layer and a thin host layer. Same layout as discovery
(`protocol.rs`, `host.rs`, `server.rs`, `main.rs`) plus `fits.rs`, `jpeg.rs`, `zip.rs`.

## 5. The design

### 5.1 Requests and replies (READ, `files-and-album` R1 to R3, `image-sockets` R3, R4, R8 to R9)

- One JSON object per line; CR or LF ends a line; lines of 4 bytes or fewer are ignored; the same grammar as
  the image sockets. An unrecognised method gets the text error `unknown mothod` (the spec's spelling), with
  the request id. A malformed request gets id 0 and one of `can't parse`, `invalid method type`,
  `invalid id type`, `can't find method field`, `can't find id field`.
- Every reply is the 80-byte big-endian header (magic `0x03C3`, version 2, header length 80, payload length,
  first payload byte, last payload byte, imgType, dataType, low byte of the id, the rest zero or default) and
  then the payload. Text replies: imgType 0, dataType 0 ok or 1 error. Binary: imgType 6 with dataType 2 plain
  or 3 zip; JPEG: imgType 4.
- Error numbers become fixed texts from the control error table (`image-sockets`/`files-and-album` R9); an
  error carries no JSON `code`. Anything outside the media subset gives `fail to operate`.
- The device closes an external client after 15 000 ms without received bytes (R3). Localhost (an exact
  string match in the spec) is exempt; my call: ours exempts the loopback address only.
- Several requests on one connection are served one at a time, in order (the app queues them).
- Header byte 11 (the copy of the last payload byte) is 0 when the payload length is 0, for example `get_img_file`
  past the end of the file (my call; the spec gives no value).
- A payload length is an unsigned 32-bit count; a reply that would exceed it is an error (my call: `fail to
  operate`).

### 5.2 Methods

| Method | Behaviour |
|---|---|
| `test_connection` | text `server connected!` (imgType 0, dataType 0). |
| `get_img_thumbnail` | `name` (object, or the app's shape): the file's stored `_thn.jpg`; for a folder, the folder's thumbnail. Missing or invalid path: text error. |
| `get_img_file_in_jpg` | `name`: a FITS file is converted to JPEG (§5.3); an AVI file gives one frame as JPEG (my call: the first frame; only uncompressed 8-bit frames, per `smb` R16, are decoded, other AVI codecs give `fail to operate`); any other type gives error 102. Writes the `_thn.jpg` beside a FITS file when none exists, unless §6 says never. |
| `get_img_file` | `name`, `offset` (default 0): file bytes from the offset, clamped; past the end gives payload length 0 (R7). |
| `get_fits_file` | `name`, `compress` (default true): the raw file (dataType 2), or the same bytes compressed (dataType 3). **The container is not settled:** the spec says only "zip compression" (`image-sockets` R6b) and a client must inflate it. A ZIP archive with one entry and a bare zlib stream are both possible. Plan item: capture stock's reply to a read-only `get_fits_file` with `compress` true on the unit's existing `.mp4` and match it. |
| `get_server_log` | a ZIP archive (the app saves it as a `.zip` file) of kernel, DHCP-client (last 5000 journal lines) and DNS/DHCP-server logs, imgType 6, dataType 3 (§5.4). |
| `get_user_log` | zip of `Autorun_Log*.txt` under the log folder (§5.4). |
| `get_batch_stack_thumbnail` | validates params as the card says (107 for non-object, 105 for a missing string `frame_type`), then the text error `there is no image now` (my call: the one fixed no-image text the spec names, for the camera image). |
| `get_img_page_thumbnail` | validates `page` (104 if not an integer), then the same text error. |

Parameter forms: object, or the positional array in the order the spec gives (R6).

**File names** (my call, deviating from stock R8, which the spec says implementations SHOULD NOT copy): a name
is taken relative to `/boot/Image`, resolved with symlinks and `..` removed, and refused with error 102 unless
the result is inside the image root. Accepted forms: root-relative (as `get_albums` lists them), with one
leading `/`, or an absolute path under `/boot/Image/`; stock is observed for each in the plan's Task 0. A
folder's thumbnail is `<folder>/thn.jpg` if present, else the newest `*_thn.jpg` inside (my call; was only the
latter). The temporary thumbnail name is dot-prefixed so no album listing sees it. *Changed after approval,
2026-12-07, on the advisor's review.* Hidden macOS droppings (`.DS_Store`, `._*`) are served like any file.

### 5.3 FITS to JPEG, and its limits

The spec says a FITS file is "converted whole" and gives no stretch, size or quality. So this is ours:
read the primary HDU (`BITPIX` 8, 16 or 32, 1 or 3 planes; `BZERO`/`BSCALE` applied), find the 1st and 99.5th
percentile of the luminance, map linearly between them to 8 bits with a mild gamma, and encode a baseline JPEG
at a fixed quality (the exact constants are a plan item and are data in one place). A colour-filter-array
image is shown as it is (no debayer). **This stretch is not optimal and can be better; it is a first version
that only makes the album show something sensible. The README and `get_img_file_in_jpg`'s code comment say
so.** Any other `BITPIX` or a malformed file gives `fail to operate`.

The thumbnail written beside the FITS is the same pipeline scaled down so the long edge is at most 256 px
(my call; stock's size is not stated), named `<base>_thn.jpg`. It is written to a temporary name in the same
folder and renamed into place, so the stock imager, HTTP 80 and the app never read a half-written file.

Verification is limited: the unit's image store holds no FITS or AVI today (OBSERVED 2026-12-07: one `.mp4` with
its `_thn.jpg`). Host tests use synthetic FITS; the on-unit plan needs an owner-supplied real FITS.

### 5.4 The two log bundles

`get_server_log`: only logs a `pi`-readable process can read: the kernel ring buffer if readable, the last 5000
journal lines of the DHCP client unit, and the DNS/DHCP-server logs, written into an in-memory zip. A source
that is unreadable is omitted and logged once, not a failure. Never include the Wi-Fi configs, `hostapd.conf`,
the licence, or the settings XML: the app uploads this bundle for support, and those hold secrets.
`get_user_log`: the `Autorun_Log*.txt` files under `/boot/Image/log` (that folder does not exist on the unit
today, OBSERVED 2026-12-07; with none, the zip is empty or the reply is the "no image" text: plan item). Neither builds a scratch file or runs a
shell (deviation from stock's scratch archives, deliberate). Which journal units exist on Freestar is a plan item.

### 5.5 Resource limits (my call; the spec has none)

16 concurrent connections; a request line of at most 64 KiB (the shared reader's discard-to-terminator rule);
files are streamed from disk, not read into memory; a JPEG or zip is built in memory, capped at 64 MiB; a
conversion input over 128 MiB or 32 Mi samples is refused, and **one conversion runs at a time** (the unit has
1750 MB of RAM, OBSERVED 2026-12-07, shared with the stock imager). *Changed after approval, 2026-12-07, on the
advisor's review: replaces the earlier 256 MiB cap with no concurrency limit.*

## 6. Configuration

### 6.1 The FITS-only switch (owner request, 2026-12-07)

Many users throw away every JPEG the scope makes and keep only FITS. A file `/home/pi/freestar/image-filer.json`,
read on each request, holds `{"thumbnails": "write" | "never"}`. The default (file absent) is `"write"`, like
stock. With `"never"`, `get_img_file_in_jpg` still returns a JPEG but writes no `_thn.jpg`, and
`get_img_thumbnail` for a file with no stored thumbnail returns the "no image" text. An invalid value falls
back to `"write"` and logs once (my call).

**What this switch does not do.** It only stops the thumbnails *this daemon* writes. The scope's own full-size JPEG
and `_thn.jpg` come from the imager's save path, which still runs in the stock world under Freestar, so a user
who wants no JPEG files on the card still gets them until the imager is replaced (§6.2).

### 6.2 Where else a JPEG is made from a FITS (to look for)

This daemon controls only its own writes. The spec shows three other creation sites, all in the imager, none
replaced here: (a) the imager's save path writes a `.fit`, a full-size JPEG and a `_thn.jpg` together for dark
masters and saved frames (`smb` R16, `dark-library`, OBSERVED 2026-10-17); (b) `fits_to_jpg` on 4700 writes
a JPEG beside a FITS file; (c) our own `get_img_file_in_jpg`. A FITS-only mode for (a) and (b) belongs to the
later imager (4700) replacement, and **that is where the owner's "place that creates one from the other"
needs to be found**. Recorded in `daemons/README.md` for that daemon.

## 7. Testing

- Host tests: the protocol layer (framing, grammar, every error text, ignored lines), each method against a
  temporary image root, path confinement (`..`, symlinks, absolute names), the FITS reader and stretch on
  synthetic files (including a malformed header and short data), the zip writer read back by an independent
  unzip, the config switch, the connection cap and idle close, and a hostile-input fuzz test like discovery's.
- Conformance test against the spec's examples under `daemons/<name>/spec/`.
- On the unit, owner present (plan to follow): the stock reference replies are captured first, on a **stock**
  boot, before any install. Two of those write to the owner's store on stock (`get_img_file_in_jpg` writes a
  `_thn.jpg` beside a FITS, `get_server_log` writes scratch archives), so each is an owner-approved step.
  Then: bind-first with the imager alive; byte-compare against the
  stock reply for the existing Lunar `_thn.jpg`, `test_connection`, `get_img_file` ranges, `get_fits_file`, and
  the error texts; a real FITS the owner supplies (placed in the store only with permission, then removed);
  the log zips opened and checked for the absence of secrets; the app's album, big photo and log upload; and
  the idle close. No firmware update is accepted at any step.

## 8. Decisions that are mine (please check)

1. ~~Name~~ decided by the owner: `daemons/image-filer`, binary `freestar-image-filer` (it serves the stored image files, thumbnails and log bundles; not `image-server`, which would collide with the image sockets 4800/4804 and the guider's 4500).
2. Loopback-only idle-close exemption; 16-connection cap; 64 KiB line; 64 MiB reply cap.
3. First AVI frame, uncompressed 8-bit only.
4. The "no image" text `there is no image now` for the two unresolved methods.
5. Path confinement with error 102.
6. Thumbnail long edge 256 px and the stretch recipe; config file name and the invalid-value fallback.
7. Pure-Rust vendored dependencies for the JPEG encoder and deflate (`jpeg-encoder`, `miniz_oxide`); everything
   else std plus `serde_json`, as discovery. **Licence check (2026-12-07, crates.io):** `miniz_oxide` is
   `MIT OR Zlib OR Apache-2.0`; `jpeg-encoder` 0.7.1 is `(MIT OR Apache-2.0) AND IJG`, so the IJG notice
   (credit to the Independent JPEG Group in the documentation) is carried in the README. **Decided by the owner
   2026-12-07: use the library**, not a hand-written encoder.
8. Logs: only the sources in §5.4, never secrets.

## 9. Open items for the plan

The exact error-number to text table for the media subset; the folder-thumbnail rule for `get_img_thumbnail`;
which journal units exist under Freestar; the `ReadWritePaths` lines; stretch constants; AVI header parsing.

## 10. Changes after the stock reference captures (2026-12-07)

The Task 0 captures (`docs/validation/image-filer-reference.md`) settled several open items and overrule parts
of §5.2 and §5.4 (the plan's "Task 0 results" section lists them in full). In short: a missing or out-of-store
name is the text `file not exist` (not error 102); the two unresolved methods answer `no image` and
`out of limit`/`expected int param` as observed, not the card's 107/105/104 checks; `get_fits_file` compressed
is a ZIP with one entry named the file's base name; `get_img_file` of a JPEG is imgType 4; and the log bundle
uses stock's entry names and also carries the stock world's `log_*.txt` files, still without the Wi-Fi logs.
