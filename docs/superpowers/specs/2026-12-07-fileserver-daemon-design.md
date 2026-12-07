# freestar-fileserver: the open replacement for `zwoair_file_server`

Status: draft for the owner's approval, 2026-12-07. Goal set by the owner: shrink the stock
world; this is the second open daemon after `freestar-updater`
(`2026-12-06-updater-daemon-design.md`).

## 1. What it is

ZWO's `zwoair_file_server` is the plain HTTP server on TCP 80 (OBSERVED 2026-12-07, `ss` on the
unit: `0.0.0.0:80`, process `zwoair_file_ser`). It serves the album's downloads (images, FITS,
MP4, thumbnails) from the owner's image store, and, on newer firmware, takes two upload routes
and the telemetry journal. `freestar-fileserver` is a clean-room Rust replacement, written from
`seestar-spec` (CC0) only: `spec/media/files-and-album.md`, "HTTP 80" (R18 to R19d) and "HTTP
download limiting" (R15), plus the 9.75 notes on `/ai_process`. It starts before the stock
world, holds port 80 first, and ZWO's file server then has nothing to bind. When the guider and
the imager are open too, the stock world goes away; each daemon shrinks it.

## 2. Goals, non-goals, anti-goals

**Goals**
- G1: the same downloads as ZWO's server, byte for byte where the spec pins them (§5), so an
  app that lists an album and downloads from it cannot tell the difference.
- G2: all three routes (§5.3 to §5.5), so that `zwoair_file_server` has no reason to run.
- G3: bind-first, the same pattern as the updater (`Type=notify`, `Before=freestar-stock-world`).
- G4: no new privilege. It runs as `pi`, reads the image store, and writes only one temporary
  directory.

**Non-goals**
- Authentication. The spec records none (R19d); the transport (LAN) is the access control, as
  on stock. We do not add auth that the app could not answer.
- TLS, HTTP/2, compression, directory listings, the Samba share (it is `smbd`, from the base
  image).
- The 4801 file socket and 4800/4804 image sockets: they belong to the imager (R1 of the same
  chapter).

**Anti-goals**
- Reading a ZWO binary, script or decompilation. A gap in the spec goes back to the spec's
  maintainers (§9); it is not filled from a binary.
- Anything that can lose or alter the owner's images: the download routes are read-only.

## 3. Constraints

All standing rules apply (clean room, no ZWO binary committed or built, no Seestar app as a test,
ask before reboots, p3 read back `9752a118…`, no home paths or serial numbers in documents).
Conventions are those in `daemons/README.md`. Specific to this daemon:
- Port 80 needs a privilege: `AmbientCapabilities=CAP_NET_BIND_SERVICE` on a `User=pi` service,
  nothing else.
- On the host, the image store is `/boot/Image` (p8, exFAT, mounted `uid=1000`, `fmask=0022`;
  OBSERVED 2026-12-07). The stock world's `/tmp` is the host's own `/tmp`: `stock-world.sh` binds
  it into the world, so the spec's `/tmp/zwo/...` paths are `/tmp/zwo/...` for us (READ in
  `stock-world.sh`; OBSERVED 2026-12-07: `/tmp` is a tmpfs of 875 MiB, `/tmp/zwo` exists mode 0777,
  and `/tmp/zwo/Image` already exists, owned by `pi`). Both roots are options with those defaults.
  (An earlier draft of this section named `/run/freestar/stock-tmp`; that is the overlay's upper
  layer, not the world's `/tmp`. Corrected 2026-12-07 while wiring the unit.)

## 4. Approaches considered

| | Approach | Verdict |
|---|---|---|
| 1 | A hand-written HTTP/1.1 server, std only | Rejected as stated: the request-head parser is the riskiest piece to write ourselves. |
| 2 | A vendored server crate (`tiny_http`: 51 KB plus `ascii`, `chunked_transfer`, `httpdate`, `log`; last released October 2022) | Rejected: the spec pins keep-alive limits, an unquoted ETag and exact bodies, each of which would have to be checked against the crate; stale upstream. Not read in depth. |
| 3 | **`httparse` (45 KB, no dependencies, MIT or Apache-2.0) for parsing the request head, our own std server around it** | **Chosen by the owner, 2026-12-07.** Reuse for the part that is hard to get right; our code for the parts the spec pins. |

Scope: downloads first, uploads second, as two tasks in one plan; port 80 is taken over on the
unit only when both are done (§8).

## 5. Behaviour

Rule numbers are `files-and-album.md`'s. Labels: READ/INFERRED are the spec's; **OURS** marks a
call this design makes where the spec is silent or a ZWO behaviour is a defect.

### 5.1 Connections (R19)
- Listens on `0.0.0.0:80`. Keep-alive: at most 5 requests per connection, 5 s keep-alive
  timeout, 5 s read and write timeouts (READ values).
- A pool of at most 16 concurrent connections (the 9.75 server's worker pool, READ); a further
  connection waits in the listen backlog. OURS.
- Request head at most 8 KiB, at most 32 headers; more is `431`. OURS.

### 5.2 `GET /(.*)`, and `HEAD` (R19a)
1. Percent-decode the path once; reject NUL, a `..` segment, a backslash, or any resolved path
   that is not under the base directory: `403`, `text/plain`, body `Access forbidden`.
2. A missing file: `404`, `text/plain`, body `File not found`.
3. A directory, including `/` (R19b): `404`, `text/plain`, `File not found`. **OURS**: ZWO sends
   200 headers and no body, a defect that no client is meant to rely on.
4. `200`, `Content-Type: application/octet-stream`, `Accept-Ranges: bytes`, `Content-Length`,
   `ETag` = resolved path, decimal size, decimal mtime in seconds, concatenated, unquoted.
5. `Range` (a single `bytes=a-b`, `a-`, `-n`) gives `206` with `Content-Range`; `If-Range` that
   does not equal the current ETag sends the full file (READ). A range past the end is `416`
   with `Content-Range: bytes */size`; several ranges or a malformed one are ignored and the
   full file is sent (RFC 9110 permits ignoring `Range`). OURS where the spec is silent.
6. `HEAD` is `GET` without a body (OBSERVED 2026-10-10 to 10-12: `HEAD /` was answered).
7. The body is sent in chunks of 32768 bytes (9.75). A read error mid-body closes the connection;
   a client MUST treat a short body as a failed download (R19c).

### 5.3 Download rate limit (R15)
Once per 20 s at most, read `<tmp>/zwo/http_download_rate_limit`: a decimal integer in
bytes/second, 65536 to 67108864, trailing whitespace allowed. Out of range or not a number:
1048576. Missing file, or any error reading it: no limiting. A token bucket of capacity
rate/20 bytes paces body writes. The limit is read from a file the stock world or the owner
writes; the daemon never writes it.

### 5.4 `PUT /ai_process/(.*)`: streamed upload (R19, 9.75)
The path is resolved under the upload directory (`<tmp>/zwo/Image`), with the same traversal
check; the body is streamed to a new file. READ: "subject to path validation and I/O checks".
The spec gives no success status, body or limits. **OURS**: success is `200`, `text/plain`,
empty body; a bad path is `403 Access forbidden`; an I/O failure is `500`. The file is written
to a hidden temporary name and renamed on a complete body, so a dropped connection leaves nothing
(the same rule as the updater's staging). Limits (the upload directory is RAM): 64 MiB per file,
128 MiB for the directory in total, `413` beyond. These are deviations, since ZWO has none.

### 5.5 `POST /ai_process`: multipart upload (R19)
`multipart/form-data` with one field `file` (a missing field is `400`, text `No file uploaded`,
READ). One file per request, the file name from the part, validated as in §5.4 (a bare name, no
separators). Same status, limits and atomic write as §5.4. The multipart reader is ours (no
maintained synchronous crate exists), bounded, and fuzzed.

### 5.6 `GET /ai_process/upload.txt` (9.75, READ)
`/ai_process` is the upload directory served as static files, so this returns
`<tmp>/zwo/Image/upload.txt` if it exists; if not, it falls through to the image store's
`/boot/Image/ai_process/upload.txt`; if both are absent, `404 File not found`. (The iOS app GETs
this on connect, OBSERVED 2026-10-22.)

### 5.7 Everything else
Another method, or a path no route owns: `404`, `text/plain`, `File not found`. OURS (the spec
records no behaviour; `cpp-httplib`'s defaults were not examined).

## 6. Architecture

`daemons/fileserver/`, a crate `freestar-fileserver` (lib `freestar_fileserver`), laid out as
the updater is: `src/protocol.rs` (the pure layer: path resolution, ETag, Range, the rate-limit
file parser, the multipart reader; no sockets), `src/server.rs` (accept loop, pool, keep-alive,
`httparse` for the head, the routes), `src/main.rs` (arguments, bind retry, `READY=1`),
`tests/` (loopback integration), `spec/` (vendored CC0 catalog copy with `REVISION`; the HTTP
rules are prose, so the test cases cite them by rule number). Dependencies: `httparse` only,
vendored, built `--locked --offline` like the updater. `notify_ready` is a second copy of the
updater's; a third daemon would factor it out.

## 7. The service

`freestar-fileserver.service`: `Type=notify`, `Before=freestar-stock-world.service`,
`After=boot-Image.mount home-pi.mount local-fs.target`, `User=pi`,
`AmbientCapabilities=CAP_NET_BIND_SERVICE`, `CapabilityBoundingSet=CAP_NET_BIND_SERVICE`,
`NoNewPrivileges=yes`, `ProtectSystem=full` (`/usr`, `/boot` including `/boot/Image`, and `/etc`
are read-only to it), `Restart=always`, `StartLimitIntervalSec=0`. No `PrivateTmp`: the upload
directory is the real `/tmp/zwo/Image`, which is the world's too. It needs no root step: `/tmp` is
world-writable and the daemon creates `/tmp/zwo/Image` itself if the stock scripts have not yet
(it starts first). It retries the bind for 20 s so that a leftover ZWO instance cannot make it fail.
(An earlier draft had `ProtectSystem=strict`, a `ReadWritePaths=` and a root `ExecStartPre=`; they
were for a path that was wrong, see section 3.)

## 8. Testing and validation

- **Rust unit tests** for every pure function (traversal cases including percent-encoded and
  double-encoded `..`, ETag, Range grammar and edge cases, the rate-limit file, multipart with
  hostile inputs), written failing first.
- **Loopback integration tests**: every status and header in §5; keep-alive limits; a slow
  client freeing its slot; a body cut mid-download; the pool limit; uploads atomic and capped;
  key tests are checked by breaking the code on purpose, as for the updater.
- **A fuzz pass** over the request head and the multipart reader (a test that feeds random and
  truncated input and asserts no panic and bounded memory).
- **Image**: built and enabled in `os/build.sh` like the updater; wiring tests.
- **On the unit** (owner present, a plan of its own, like the updater's): bind-first on 80;
  `curl` of a real image from `/boot/Image` (read-only; compare size and sha256 with the file on
  p8 over SMB or SSH), a Range and an If-Range request, the rate limit via the flag file, uploads
  into the tmpfs directory only, and what ZWO's `zwoair_file_server` does when it cannot bind
  (CPU churn or a restart loop? design open question 2). The Seestar app is never opened.

## 9. Open questions, spec gaps

1. **Uploads are underspecified**: no success status or body, no limits, no statement of which
   method the iOS app uses, no overwrite rule. We choose (§5.4, §5.5) and report the gap to the
   spec's maintainers.
2. Whether ZWO's side retries `zwoair_file_server` in a loop once port 80 is held (answered for
   the updater: no loop). Observed on the unit.
3. Whether `/boot/Image` should be served read-only at the mount level for the daemon as well
   (`ProtectSystem=full` makes `/boot`, and so `/boot/Image`, read-only to it: to be confirmed on
   the unit, by trying to write there as the service).
4. `upload.txt`'s consumer and the clearing handshake are unresolved in the spec; the daemon
   only serves and stores the bytes.
5. The firmware number the unit runs (4700, needs the owner's okay).

## 10. Phasing

Plan, `docs/superpowers/plans/2026-12-07-fileserver-daemon.md`: (1) crate skeleton and the pure
protocol layer; (2) the server and GET/HEAD with Range and the limiter; (3) uploads and
`upload.txt`; (4) the image, unit and wiring tests; (5) the whole-branch review and fix pass; (6)
the on-unit plan, run with the owner. Port 80 is taken over on the unit only after (3) and (4).
