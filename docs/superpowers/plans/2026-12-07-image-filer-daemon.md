# freestar-image-filer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `freestar-image-filer`, the open replacement for the stock imager's TCP 4801 album/file socket: seven methods served from the image store and the host, two answered with the stock "no image" text, FITS to JPEG with a stated non-optimal stretch, a thumbnail-write switch, host-tested, cross-built into the image and started before the stock world.

**Architecture:** A Rust crate `daemons/image-filer/` laid out like `daemons/discovery/` (pure `protocol.rs`, host reads in `store.rs`/`logs.rs`, image code in `fits.rs`/`avi.rs`/`jpeg.rs`/`zip.rs`, method dispatch in `methods.rs`, TCP loop in `server.rs`, `main.rs`, loopback `tests/`, vendored CC0 `spec/`). A thread per connection under a cap; every host read goes through small traits so tests inject fakes and temporary directories.

**Tech Stack:** Rust 1.94.1 (pinned), `serde_json` 1 (`preserve_order`) as in discovery, `jpeg-encoder` (IJG credit carried) and `miniz_oxide`, vendored offline; std blocking TCP; pytest for wiring, black-box and conformance.

**Spec:** `docs/superpowers/specs/2026-12-07-image-filer-daemon-design.md` (approved by the owner 2026-12-07). Wire behaviour: `seestar-spec` `spec/media/files-and-album.md` (R1 to R10), `spec/media/image-sockets.md` (R3, R4, R8 to R9 and "Reply framing"), `spec/control/errors.md`, `catalog/files/`.

## Global Constraints

- Clean room: no ZWO binary or script is read, committed or built. Black-box reference replies from the owner's own unit (Task 0) are recorded as structural facts only, never as file contents or secrets.
- Dependencies: `serde_json` 1 with `preserve_order`, `jpeg-encoder` and `miniz_oxide` only, vendored, built `--release --locked --offline`. `jpeg-encoder` is `(MIT OR Apache-2.0) AND IJG`: the README carries the IJG credit ("This software is based in part on the work of the Independent JPEG Group"). No XML, zip, FITS or AVI crate.
- Toolchain `1.94.1`, target `armv7-unknown-linux-gnueabihf`, release profile as discovery's.
- Port TCP `0.0.0.0:4801`, no `SO_REUSEADDR`, no capability, user `pi`. Image root `/boot/Image` (flag `--image-root`). Unit: `ProtectSystem=full`, `ReadWritePaths=/boot/Image`, `SupplementaryGroups=systemd-journal`.
- Reply framing: 80-byte big-endian header, offsets 0 magic `0x03C3`, 2 version 2, 4 header length 80, 6 payload length (u32), 10 first payload byte, 11 last payload byte (0 when the payload is empty), 12 zero, 13 imgType (0 text, 4 JPEG, 6 file), 14 dataType (text 0 ok / 1 error; file 2 plain / 3 compressed), 15 low byte of the request id, 16 width, 18 height, 24 hfd 1000, 28 image id -1 (as `i16` big-endian), the rest zero.
- Requests: one JSON object per line; CR or LF ends a line; lines of 4 bytes or fewer ignored; unrecognised method: text error `unknown mothod` (that spelling) with the request id; malformed: id 0 and one of `can't parse`, `invalid method type`, `invalid id type`, `can't find method field`, `can't find id field`. Error numbers become the texts of `errors.md` (102 `invalid params`, 104 `expected int param`, 105 `expected string param`, 107 `expected object param`, 207 `fail to operate`, 258 `open file failed`).
- Methods and behaviour exactly as design §5.2; accepted name forms (all confined to the root, `..` and anything outside the root refused with 102): root-relative `MyWorks/<dir>/<file>` (the form `get_albums` lists, `files-and-album` R17 and R18a), the same with one leading `/` (the app's download queue drops it, R18b), and an absolute path beginning `/boot/Image/` (R8's "used as given"); a bare file name resolves relative to the root and so only finds files at the root. Task 0 observes stock for each form and may narrow this list. Folder thumbnail rule (my call, Task 0 may overrule): `<folder>/thn.jpg` if it exists, else the newest `*_thn.jpg` inside, else the "no image" text. Names are confined to the image root (error 102 outside it); idle close after 15 000 ms without received bytes for non-loopback clients; 16 connections; 64 KiB request line; 64 MiB reply cap (a file is streamed, not buffered); conversions: input at most 128 MiB and at most 32 Mi samples (`width * height * planes`; the largest real frame is about 25 Mi samples, 3840 by 2160 by 3, on a unit with 1750 MB of RAM, OBSERVED 2026-12-07), **one conversion at a time** (a process-wide lock; a second request waits), percentiles from a 65 536-bin histogram, never a sorted copy.
- The stretch (design §5.3): percentiles 1 and 99.5 of luminance, linear map, `out = 255 * v^0.6`, JPEG quality 85, thumbnails long edge 256 px quality 80. Constants live in one place (`imaging.rs` `STRETCH`) with the comment: "Not optimal. A first version; can be better."
- Config `/home/pi/freestar/image-filer.json`, read per request: `{"thumbnails":"write"|"never"}`, default `write`, invalid value logs once and means `write`. A `_thn.jpg` is written to a temporary name in the same folder and renamed into place.
- Log bundles contain only: `journalctl -k -n 5000`, `journalctl -u dhcpcd.service -n 5000`, `journalctl -u dnsmasq.service -n 5000`, built in memory; an unreadable source is omitted and logged once. Never Wi-Fi configs, `hostapd.conf`, the licence or the settings XML. `get_user_log` zips `Autorun_Log*.txt` under `<image root>/log`.
- Secrets and file contents are never logged; file names may be.
- Standing rules: commit and push directly to main; commit trailer exactly `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF`; tests first and watched failing; `cd daemons/image-filer && cargo test` and `cargo clippy --all-targets` clean; `cd tools && uv run pytest -q`. Never write p1 or OTP; p3 is touched only by `freestar install` or rollback and must read `9752a118fd452a750ab51c3852ca40484f7fab22ab9910422f7e1977d9bbd695`. The Seestar app is used only with the owner present and never accepts a firmware update.

## Task 0 results (OBSERVED 2026-12-07, `docs/validation/image-filer-reference.md`): these override any earlier line

- **Texts** (exact, as sent): `server connected!`, `file not exist`, `open file failed`, `invalid params`, `expected string param`, `expected int param`, `no image`, `out of limit`, `fail to operate`, `unknown mothod`, `can't parse`, `can't find id field`, `can't find method field`, `invalid id type`. `protocol` exposes them as `pub const` strings in `protocol::text`; there is **no** `error_text(code)` function and no 102 for a bad name.
- **Missing file or a name outside the root:** `file not exist` for `get_img_thumbnail`, `get_img_file`, `get_img_file_in_jpg`; `open file failed` for `get_fits_file` and for `get_user_log` with no `log` folder or no `Autorun_Log*.txt`. A name with `..` out of the store, and a bare file name that is not at the root, are `file not exist`. A missing `name` is `expected string param` (any of the four name-taking methods, including the array form with no element).
- **Name forms:** root-relative, one leading `/`, and absolute `/boot/Image/...` all work; array form `["name"]` works for `get_img_thumbnail`.
- **Header values:** hfd 1000 on every binary reply, 0 on text; image id -1 on imgType 6, 1 on imgType 4 (stock varies 1 or 2; clients ignore it); width and height 0. `get_img_file` is imgType 4 when the name ends `.jpg` or `.jpeg` (any case), else 6; `get_img_thumbnail` and `get_img_file_in_jpg` replies are imgType 4; `get_fits_file` and the logs are imgType 6.
- **`get_fits_file`:** `compress` defaults to true; plain is the file bytes (dataType 2); compressed is a **ZIP archive with one entry named the file's base name** (dataType 3). The zlib branch in Task 2 is not needed.
- **The two unresolved methods:** `get_batch_stack_thumbnail` answers `no image` for absent params, a non-object, an object without `frame_type`, and `frame_type` of `light`, `dark`, `bias` or `flat` (only `light` was observed; ruling: the other three too), and `fail to operate` for a string `frame_type` outside those four. `get_img_page_thumbnail`: an integer `page` answers `out of limit`; a missing or non-integer `page` answers `expected int param`.
- **Dispatcher texts:** a non-string or absent `method` is `can't find method field` (not `invalid method type`); an absent `id` is `can't find id field`; a string `id` is `invalid id type`; all with id 0. An unknown method keeps the request id.
- **Log bundles:** entries are named like stock's (`tmp/zwo/log/dmesg.txt`, `tmp/zwo/log/dhcpcd.txt`, `tmp/zwo/log/dnsmasq.txt`) and also include the stock world's own `log_*.txt` files read from `/tmp/zwo/log` (readable by `pi`, OBSERVED: `-rw-r--r-- pi`), which is what the app's support flow expects. Still excluded: `wpa_supplicant.log`, `hostapd.log`, `dump/`, `svr_log_bk/`, anything from `/home/pi`. The journal-based sources under Freestar are the three above; a source that cannot be read is omitted and logged once.

## Review Focus

1. **Path escape**: `..`, absolute names, a symlink inside the store pointing out, a name with NUL, a very long name, a symlink swapped between check and open. Expected: error 102 or the open fails; nothing outside the root is ever read or written.
2. **Hostile FITS and AVI, and memory**: `NAXIS1` and `NAXIS2` of 4 billion, a header with no `END`, `BITPIX` 64 or 0, short data, `BSCALE` 0, NaN floats, an AVI whose frame size lies, 16 clients each asking for a conversion at once. Expected: `fail to operate`, bounded memory (the sample and byte caps, one conversion at a time, the 64 MiB output cap) so the stock imager is never starved of RAM, never a panic.
3. **Hostile or slow clients**: never reads its reply, one byte per second, a 1 MiB line, 100 connections, a file that shrinks while streaming. Expected: the 15 s idle close, the cap, other clients unaffected; a shrunk file closes the connection rather than sending a short payload under a long header.
4. **Concurrent first requests for a missing thumbnail**: two clients ask `get_img_file_in_jpg` for the same FITS together. Expected: both get a JPEG, exactly one `_thn.jpg` appears, no half-written file is ever visible.
5. **Secrets in the log bundle**: no bundle entry may hold a Wi-Fi passphrase, the licence `sn`, or the lock password. Expected: a test greps the built zip for planted secrets in the unit's other files, and the entry list is the three journal sources only.

---

### Task 0: Reference captures on a stock boot (owner present)

**Files:**
- Create: `docs/validation/image-filer-reference.md` (structural facts only)

**Interfaces:**
- Consumes: the scope on a **stock** boot, `/boot/Image` holding one `.mp4` with its `_thn.jpg`.
- Produces: the facts later tasks read: the accepted name forms; the container of a `dataType 3` payload; the exact text for `get_batch_stack_thumbnail` and `get_img_page_thumbnail`; the texts for a missing file; the folder-thumbnail behaviour; the zip entry names of the two logs; the header bytes of each reply kind.

- [ ] **Step 1: Confirm state and approvals.** Say the boot state (stock), then get the owner's go for the two steps that write scratch files on stock: `get_fits_file` with `compress` true and `get_server_log`/`get_user_log`. Nothing else here writes.
- [ ] **Step 2: Capture** (scratch dir only; `scratchpad/ref/`) with a small client that sends one request line and records header fields plus the first 16 payload bytes: `test_connection`; `get_img_thumbnail` for the Lunar file and for its folder and for a missing name, and the same file by each name form (root-relative, one leading `/`, absolute `/boot/Image/...`, bare file name); `get_img_file` and `get_fits_file` (compress false and true) pointed at the small `_thn.jpg`, not the `.mp4` (check the `.mp4`'s size first, and touch it only if it is small, so stock does not compress a big file through a scratch file on the owner's store); `get_img_file_in_jpg` on the `.mp4` (expect 102); `get_batch_stack_thumbnail` with and without params and with a bad `frame_type`; `get_img_page_thumbnail` with page 0 and without `page`; `get_server_log`; `get_user_log`; `unknown_method`; a line that is not JSON; a request with no `id`. Open the two zips and record entry names and sizes only. For every payload that is not a log or a secret, record its **length and SHA-256**, so Task 7 can byte-compare after the captures are deleted; for compressed replies record the length and SHA-256 of the *inflated* bytes (two deflate encoders never match byte for byte).
- [ ] **Step 3: Write `docs/validation/image-filer-reference.md`** (OBSERVED date, boot state, per request: reply kind, header fields, text if short, container type of dataType 3, zip entry names). No file contents, no log lines, no secrets. Delete the scratch captures.
- [ ] **Step 4: Rule on each §8 call the captures contradict** (for example if stock's "no image" text is not `there is no image now`, or a folder thumbnail rule is clear): write `Ruling:` lines in the ledger and edit the design's §5.2 text to match.
- [ ] **Step 5: Verify and commit:** `git status` clean except the one file; commit `docs(image-filer): stock reference replies for the 4801 socket`.

---

### Task 1: The crate and the pure protocol layer

**Files:**
- Create: `daemons/image-filer/{Cargo.toml,rust-toolchain.toml,.cargo/config.toml,.gitignore,README.md}`, `src/lib.rs`, `src/protocol.rs`, `src/main.rs` (placeholder), `vendor/`, `Cargo.lock`
- Copy: `catalog/files/`, `spec/media/files-and-album.md`, `spec/media/image-sockets.md`, `spec/control/errors.md` into `daemons/image-filer/spec/` with `LICENSE` and `REVISION` (seestar-spec commit as discovery's `REVISION` does)
- Test: unit tests inside `src/protocol.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (in `freestar_image_filer::protocol`):
  - `pub struct LineReader` with `new()` and `pub fn feed(&mut self, bytes: &[u8]) -> Vec<Vec<u8>>`: CR or LF ends a line, terminator removed, lines of 4 bytes or fewer dropped, input without a terminator never returned, buffer capped at 64 KiB with discard-to-terminator.
  - `pub enum Request { TestConnection, GetImgThumbnail{name:Option<String>}, GetImgFileInJpg{name:Option<String>}, GetImgFile{name:Option<String>, offset:Option<i64>}, GetFitsFile{name:Option<String>, compress:bool}, GetServerLog, GetUserLog, GetBatchStackThumbnail{frame_type:Param}, GetImgPageThumbnail{page:Param}, }` plus `pub struct Parsed { pub id: i64, pub request: Request }` and `pub enum Rejected { Error{id:i64, text:&'static str} }`; `pub fn parse(line:&[u8]) -> Result<Parsed, Rejected>` implementing the grammar errors above and the object-or-array param forms (R6); `Param` is `Absent | Wrong | Value(T)` so handlers can pick 104, 105 or 107.
  - `pub struct Header` and `pub fn encode_header(kind: ReplyKind, payload_len: u32, first: u8, last: u8, id: i64, width: u16, height: u16) -> [u8; 80]` with `pub enum ReplyKind { TextOk, TextError, File{compressed:bool}, Jpeg }`.
  - `pub mod text` of `pub const` strings for every text in "Task 0 results" (no `error_text(code)`).
  - `pub fn text_reply(kind: ReplyKind, id: i64, text: &str) -> Vec<u8>` (header plus payload).

- [ ] **Step 1: Scaffold** the crate like discovery (package `freestar-image-filer`, lib `freestar_image_filer`, bin `freestar-image-filer`, GPL-3.0-or-later), vendor offline (`cargo vendor` with `serde_json`, `jpeg-encoder`, `miniz_oxide`, then `--locked --offline` builds), copy the spec files, write `REVISION` and a README stub carrying the IJG credit.
- [ ] **Step 2: Write the failing tests** in `protocol.rs`: `lines_split_on_cr_lf_or_crlf`; `short_lines_dropped`; `partial_line_kept_across_feeds`; `buffer_capped_and_resynchronises`; `parses_object_and_array_params` (`get_img_file` `{name,offset}` and `[name,offset]`); `compress_defaults_true`; `unknown_method_text_and_id` (`unknown mothod`, id kept); `malformed_texts` (one test per text, id 0); `header_layout_is_exact` (every offset of Global Constraints, a known 80-byte vector); `header_byte_11_is_zero_for_empty_payload`; `text_reply_roundtrip`; `error_text_table`.
- [ ] **Step 3: Run to see them fail:** `cd daemons/image-filer && cargo test` fails (items missing).
- [ ] **Step 4: Implement** each item; no panics on any input.
- [ ] **Step 5: Verify:** `cargo test && cargo clippy --all-targets`.
- [ ] **Step 6: Commit:** `feat(image-filer): crate and pure protocol layer`.

---

### Task 2: The store, the config, the zip writer and the log sources

**Files:**
- Create: `daemons/image-filer/src/store.rs`, `src/config.rs`, `src/zip.rs`, `src/logs.rs`
- Modify: `src/lib.rs`
- Test: unit tests inside each file

**Interfaces:**
- Consumes: nothing from Task 1 beyond the crate.
- Produces:
  - `store::Store::new(root: PathBuf)`; `fn resolve(&self, name: &str) -> Result<PathBuf, StoreError>` (accepts exactly the name forms of Global Constraints; symlinks resolved, `..` removed, NUL rejected, must stay inside the root: `StoreError::Outside`, `StoreError::Missing`); `fn open_range(&self, path:&Path, offset:u64) -> io::Result<(File, u64 /*len from offset*/)>`; `fn thumbnail_for(&self, path:&Path) -> Option<PathBuf>` (the `<base>_thn.jpg` beside a file; for a folder the rule in Global Constraints); `fn write_thumbnail(&self, fits:&Path, jpeg:&[u8]) -> io::Result<()>` (a temporary name in the same folder with a leading dot and no image extension, `.<base>_thn.tmp<pid>`, so the stock imager's album listing cannot pick it up mid-write, then rename; does nothing if the target exists).
  - `config::Config { pub thumbnails: ThumbPolicy }` with `ThumbPolicy::{Write, Never}` and `pub fn read(path:&Path) -> Config` (default `Write`; invalid value logs once).
  - `zip::build(entries: &[(&str, &[u8])]) -> Vec<u8>` (a ZIP archive, deflate via `miniz_oxide`, CRC-32, no zip64; one entry for `get_fits_file`, named the file's base name, as Task 0 observed).
  - `logs::Sources` trait with `fn kernel(&self)`, `fn unit(&self, unit:&str)` returning `Option<Vec<u8>>`; `logs::collect(src:&dyn Sources) -> Vec<(String, Vec<u8>)>` (three entries named `kernel.log`, `dhcpcd.log`, `dnsmasq.log`, omitting unreadable ones); `logs::Journal` running `journalctl` without a shell; `logs::autorun(root:&Path) -> Vec<(String, Vec<u8>)>` for `Autorun_Log*.txt` under `<root>/log`.

- [ ] **Step 1: Write the failing tests:** `resolve_accepts_root_relative`; `resolve_accepts_one_leading_slash`; `resolve_accepts_absolute_under_root`; `resolve_bare_name_only_at_root`; `resolve_inside_root`; `resolve_rejects_dotdot`; `resolve_rejects_absolute_outside`; `resolve_rejects_symlink_out` (a symlink in a temp store pointing outside); `resolve_rejects_nul`; `open_range_clamps_offset_past_end` (length 0); `thumbnail_for_file_and_folder`; `write_thumbnail_is_atomic_and_idempotent` (a reader thread never sees a partial file; a second call changes nothing); `config_defaults_and_invalid_value`; `zip_roundtrips_in_an_independent_reader` (Python `zipfile` via a test helper script, run from the Rust test through `python3 -I`; skip with a message if python3 is missing); `zip_crc_and_sizes`; `logs_omit_unreadable_sources` (fake `Sources`); `logs_never_contain_planted_secrets` (a temp "home" with a `wpa_passphrase` line and a licence file: the bundle's bytes do not contain them); `autorun_picks_only_matching_names`.
- [ ] **Step 2: Run to see them fail,** then **Step 3: implement,** then **Step 4: verify** `cargo test && cargo clippy --all-targets`.
- [ ] **Step 5: Commit:** `feat(image-filer): store, config, zip and log sources`.

---

### Task 3: FITS, AVI and JPEG

**Files:**
- Create: `daemons/image-filer/src/fits.rs`, `src/avi.rs`, `src/imaging.rs`
- Modify: `src/lib.rs`
- Test: unit tests inside each file, synthetic inputs built in the tests

**Interfaces:**
- Consumes: nothing from earlier tasks.
- Produces:
  - `fits::read(bytes:&[u8]) -> Result<Image, ImageError>` where `Image { pub width:u32, pub height:u32, pub planes:u8 /*1 or 3*/, pub data: Vec<f32> /*plane-major, BZERO/BSCALE applied*/ }`; supports `BITPIX` 8, 16, 32 and -32; `NAXIS` 2 or 3 with 3 planes; rejects a missing `END`, input over 128 MiB, `NAXIS1 * NAXIS2 * planes` over 32 Mi samples (checked with checked arithmetic before any allocation), unsupported `BITPIX`, short data, `BSCALE` 0 (`ImageError::{Unsupported, Malformed, TooLarge}`).
  - `avi::first_frame(bytes:&[u8]) -> Result<Image, ImageError>`: RIFF AVI, first `00db` or `00dc` chunk of the `movi` list, uncompressed 8-bit (`biCompression` 0, `biBitCount` 8) bottom-up rows padded to 4 bytes, treated as gray; anything else `Unsupported`.
  - `imaging::STRETCH` (the Global Constraints constants), `imaging::to_jpeg(img:&Image, long_edge:Option<u32>, quality:u8) -> Result<Vec<u8>, ImageError>` (percentiles from a 65 536-bin histogram, optional downscale by box filter, three planes as RGB, one as gray, via `jpeg-encoder`); `imaging::convert_lock() -> MutexGuard` is the one-conversion-at-a-time lock that `methods` takes around every conversion.

- [ ] **Step 1: Write the failing tests:** `fits_reads_16bit_with_bzero` (a 4 by 3 `BITPIX 16` with `BZERO 32768` gives the expected `f32`s); `fits_reads_8_and_32_and_float`; `fits_three_planes`; `fits_rejects_no_end`; `fits_rejects_huge_dimensions_without_allocating` (NAXIS 4e9: returns `TooLarge` quickly); `fits_rejects_short_data`; `fits_rejects_bscale_zero_and_bad_bitpix`; `avi_first_frame_gray`; `avi_rejects_compressed_and_lying_sizes`; `to_jpeg_starts_with_soi_and_has_size` (bytes `FF D8` ... `FF D9`, decoded size equals the input, checked by a minimal baseline header parse); `stretch_clips_percentiles` (a flat image and one with an outlier map as expected); `thumbnail_long_edge_is_256`; `no_nan_panics` (NaN and infinity pixels); `percentiles_match_a_sorted_reference` (the histogram result is within one bin of a sorted copy); `second_conversion_waits_for_the_first` (two threads: the second does not allocate or start until the first drops the lock).
- [ ] **Step 2: Run to see them fail,** **Step 3: implement,** **Step 4: verify** `cargo test && cargo clippy --all-targets`. The stretch comment ("Not optimal. A first version; can be better.") is in `imaging.rs` above `STRETCH`.
- [ ] **Step 5: Commit:** `feat(image-filer): FITS and AVI readers and the JPEG stretch`.

---

### Task 4: The methods

**Files:**
- Create: `daemons/image-filer/src/methods.rs`
- Modify: `src/lib.rs`
- Test: unit tests inside `methods.rs`

**Interfaces:**
- Consumes: `protocol::{Parsed, Request, ReplyKind, encode_header, text_reply, error_text}`, `store::Store`, `config::Config`, `zip`, `logs`, `fits`, `avi`, `imaging`.
- Produces: `pub struct Env { pub store: Store, pub config_path: PathBuf, pub sources: Box<dyn logs::Sources + Send + Sync> }`; `pub enum Body { Bytes(Vec<u8>), File{ file: std::fs::File, len: u64 } }`; `pub struct Response { pub header: [u8;80], pub body: Body }`; `pub fn handle(env:&Env, parsed:&Parsed) -> Response` (one function, one arm per method, exactly design §5.2: path confinement error 102; `get_img_file_in_jpg` by extension `.fit`/`.fits`/`.fts` (any case) or `.avi`, anything else 102; the `_thn.jpg` write only under `ThumbPolicy::Write` and only when none exists; `get_batch_stack_thumbnail` and `get_img_page_thumbnail` validate parameters (107, 105, 104) then answer with the text Task 0 recorded; `get_fits_file` compress true uses the container Task 0 recorded; a file that shrinks while streaming is detected by the server loop, not here).

- [ ] **Step 1: Write the failing tests** against a temporary store: `test_connection_text`; `thumbnail_of_file_and_folder_and_missing`; `get_img_file_offsets` (0, middle, past the end gives length 0 and byte 11 zero); `get_fits_file_plain_and_compressed` (the compressed payload inflates back to the file); `jpg_of_fits_writes_thumbnail_once`; `jpg_of_fits_writes_nothing_when_never`; `jpg_of_avi_first_frame`; `jpg_of_other_type_is_102`; `outside_root_is_102_for_every_name_taking_method`; `missing_params_codes` (105 for names, 104 for `page`, 107 and 105 for `frame_type`); `no_image_methods_text`; `server_log_zip_has_only_the_three_journal_entries`; `user_log_zip_with_and_without_log_folder`; `two_requests_one_missing_thumbnail_make_one_file` (threads).
- [ ] **Step 2: Run to see them fail,** **Step 3: implement,** **Step 4: verify** `cargo test && cargo clippy --all-targets`.
- [ ] **Step 5: Commit:** `feat(image-filer): the nine methods`.

---

### Task 5: The server and `main`

**Files:**
- Create: `daemons/image-filer/src/server.rs`, `tests/server.rs`, `tests/fuzz.rs`
- Modify: `src/main.rs`, `src/lib.rs`
- Test: loopback integration tests

**Interfaces:**
- Consumes: `methods::{Env, Response, Body, handle}`, `protocol::{LineReader, parse, text_reply}`.
- Produces: `pub fn bind(addr:&str) -> io::Result<TcpListener>` (plain bind, no `SO_REUSEADDR`); `pub fn serve(listener:TcpListener, env:Arc<Env>, opts:Options)` with `Options { max_connections: 16, idle: Duration (15 s), loopback_exempt: true }`; `pub fn spawn(...) -> Running` for tests. `main` flags: `--listen`, `--image-root`, `--config`; bind retry 40 times at 500 ms; `READY=1` after the bind (`notify_ready()` as discovery).

- [ ] **Step 1: Write the failing loopback tests** (`tests/server.rs`): `test_connection_roundtrip_bytes`; `several_requests_in_order_on_one_connection`; `split_request_across_writes`; `idle_client_closed_after_timeout` (a short idle option); `loopback_exempt_from_idle_close` is covered by option flip; `connection_cap_refuses_the_17th`; `file_shrinking_mid_stream_closes_the_connection`; `slow_reader_does_not_block_others`; `bind_fails_when_port_held` (no sharing); `unknown_method_and_malformed_replies`. `tests/fuzz.rs`: `fuzz_never_panics_and_server_survives` (1 500 random and structured byte streams, including a 1 MiB line, NULs, invalid UTF-8, deep JSON; after them a valid request still answers).
- [ ] **Step 2: Run to see them fail,** **Step 3: implement** (thread per connection, shared `LineReader` per connection, streaming for `Body::File` in 64 KiB chunks, read timeout implements idle close, send errors drop the connection), **Step 4: verify** `cargo test && cargo clippy --all-targets`.
- [ ] **Step 5: Mutation checks** (record each as `mutation: <change> -> <test that failed>` in the ledger): remove the `Outside` check; drop the byte-11 zero rule; let the thumbnail write skip the rename; raise the cap to 17; remove the idle close.
- [ ] **Step 6: Commit:** `feat(image-filer): the TCP server and main`.

---

### Task 6: The unit, the image and the wiring, conformance and black-box tests

**Files:**
- Create: `os/overlay/etc/systemd/system/freestar-image-filer.service`, `tools/tests/test_image_filer_daemon_wiring.py`, `tools/tests/test_image_filer_blackbox.py`, `tools/tests/test_image_filer_conformance.py`
- Modify: `os/build.sh` (cross-build into `/build/rust-image-filer`, install 0755 at `/usr/lib/freestar/freestar-image-filer`, enable the service), `daemons/image-filer/README.md` (full: status, methods, the config, the stretch note, the IJG credit, the two "no image" methods, the safe-deviations list), `daemons/README.md` (table row, "Not started" line), `os/README.md` (a section), `docs/validation/userspace.md` if a line needs adjusting

**Interfaces:**
- Consumes: the built binary and the crate's `spec/` copies.
- Produces: the unit (`Type=notify`, `NotifyAccess=main`, `Before=freestar-stock-world.service`, `After=boot-Image.mount home-pi.mount local-fs.target`, `User=pi`, `NoNewPrivileges=yes`, `ProtectSystem=full`, `ReadWritePaths=/boot/Image`, `SupplementaryGroups=systemd-journal`, `ExecStart=/usr/lib/freestar/freestar-image-filer --image-root /boot/Image`, `Restart=always`, `RestartSec=2`, `StartLimitIntervalSec=0`, no capabilities).

- [ ] **Step 1: Write the failing tests:** wiring (unit lines above, no capability lines, `build.sh` builds and enables it, `daemons/README.md` row, the README names the IJG credit and the stretch caveat and the thumbnail switch); black-box (starts the built binary against a temp store and speaks to it: `test_connection`, a thumbnail, a FITS to JPEG, a path escape, a hostile line); conformance (only the nine 4801 methods: every example request in their `catalog/files/methods/*.yaml` cards is answered with the documented status or text; plus one test that the 4800-only methods `begin_streaming`, `get_camera_img` and `get_current_img` get `unknown mothod` on 4801); the README test checks that it contains the IJG credit sentence and that the vendored `jpeg-encoder` and `miniz_oxide` directories each hold their licence files.
- [ ] **Step 2: Run to see them fail,** **Step 3: implement** the unit, the `build.sh` edits and the READMEs, **Step 4: verify** `cd tools && uv run pytest -q` (the full suite), then the reproducible build: `os/check-reproducible.sh out/p2 out/repro-f` and, with Docker (`debian:trixie-slim` with `squashfs-tools`), assert in the root image: the binary is 0755; the unit is enabled; **the group `systemd-journal` is in `/etc/group`** (without it the unit fails with `216/GROUP` and loops while the stock imager keeps 4801); and `dhcpcd.service` and `dnsmasq.service` exist as units there (those names came from the stock root). If the group or a unit is missing, rule: drop `SupplementaryGroups` and the bundle's journal sources and say so.
- [ ] **Step 5: Commit:** `feat(os): build and start freestar-image-filer before the stock world`.

---

### Task 7: The on-unit test plan (document only)

**Files:**
- Create: `docs/superpowers/plans/2026-12-07-image-filer-daemon-on-unit.md`

**Interfaces:**
- Consumes: the built package and the Task 0 reference.
- Produces: an owner-present plan, in the style of `2026-12-07-discovery-daemon-on-unit.md`: bind-first with the imager alive (4700 and 4801 behaviour); byte-compare against Task 0's recorded lengths and SHA-256 (the captures themselves are deleted; compressed replies by their inflated bytes) for the Lunar thumbnail, `test_connection`, `get_img_file` ranges, `get_fits_file`, and the error texts; a real FITS the owner supplies from the NAS or the external drive (placed in the store only with permission, then removed, with its `_thn.jpg`) for `get_img_file_in_jpg`, the thumbnail write and the `"never"` switch; both log zips opened and checked for secrets (entries and sizes only); the app's album, big photo and log upload with the owner present and **no firmware update accepted**; the idle close; restarts; the second-instance check; `journalctl -k -n 1` as `pi` on the Freestar boot (the journal must be readable through the group, the stock-boot refusal does not apply); cleanup (remove `enabled`, reboot to stock, p3 `9752a118…`, delete scratch). Records go to `docs/validation/updates.md` as names and booleans only.

- [ ] **Step 1: Write the document** with every step's expected output, owner-present steps marked, and the real-FITS request to the owner placed at the step that needs it.
- [ ] **Step 2: Verify** the plan names every command's state (stock or Freestar) before it hands one over, then commit: `docs(plan): on-unit test plan for the image-filer daemon`.
