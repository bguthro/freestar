# freestar-fileserver

Freestar's open replacement for ZWO's `zwoair_file_server`: the plain HTTP server on **TCP 80**
that serves the album's downloads (images, FITS files, MP4s, thumbnails) from the owner's image
store, and the `/ai_process` upload routes. Design: `docs/superpowers/specs/2026-12-07-fileserver-daemon-design.md`;
plan: `docs/superpowers/plans/2026-12-07-fileserver-daemon.md`. Behaviour comes from `seestar-spec`
(`spec/files-and-album.md`, "HTTP 80" and "HTTP download limiting"), with its rule numbers in the
code's comments. It reads no ZWO binary, script or decompilation.

Status: built, host-tested, and run on the unit 2026-12-07 (bind-first, downloads, uploads; see `docs/validation/updates.md`).

## What it does

| Request | Behaviour |
|---|---|
| `GET /(.*)`, `HEAD` | A file under `/boot/Image` (read-only): `200`, `application/octet-stream`, `Accept-Ranges`, an unquoted `ETag` (path, size, mtime), `Range` and `If-Range` (single ranges; `206`, `416`). A path that escapes the root is `403 Access forbidden`; a missing file `404 File not found`. |
| `GET /ai_process/(.*)` | The upload directory first, then the image store (this is how `upload.txt` is served). |
| `PUT /ai_process/(.*)` | Streams the body to a file under `/tmp/zwo/Image`. |
| `POST /ai_process` | `multipart/form-data` with a `file` field into the same directory. |
| anything else | `404 File not found` |

Downloads are paced by the file `/tmp/zwo/http_download_rate_limit` (bytes per second, 65536 to
67108864, read again at most every 20 s; no file means no limit). Connections: 5 requests each,
5 s keep-alive and read/write timeouts, at most 16 at once.

## Deliberate deviations from ZWO's server

- A directory request is `404` (ZWO sends a broken `200` with no body, spec R19b).
- Uploads have caps (ZWO has none; the directory is RAM): 64 MiB per file, 128 MiB in total,
  `413` beyond. A file is written under a hidden name and renamed when complete, so a dropped
  connection leaves nothing. The spec gives no success status or body for uploads: `200` with an
  empty body. These are our calls and a gap to report to the spec's maintainers.
- Strict upload framing: `Transfer-Encoding` is refused (`501`), a missing or conflicting
  `Content-Length` is `411` or `400`.
- A request head is at most 8 KiB and 32 headers (`431`).

## Layout

| Path | What |
|---|---|
| `src/protocol.rs` | path resolution, ETag, Range, the rate-limit file, the token bucket, the multipart reader (pure) |
| `src/server.rs` | accept loop, connection limit, keep-alive, the routes, uploads (request heads are parsed by `httparse`) |
| `src/main.rs` | arguments, bind retry, `READY=1` |
| `tests/server.rs` | loopback tests of every status and header |
| `tests/fuzz.rs` | a deterministic fuzz pass |
| `spec/` | the vendored seestar-spec chapter (CC0; `REVISION`) |
| `vendor/` | the one dependency, `httparse` (the build is offline) |

## Run and test

```sh
cargo test                       # unit, loopback and fuzz tests
cargo clippy --all-targets -- -D warnings
cd ../../tools && uv run pytest tests/test_fileserver_blackbox.py tests/test_fileserver_daemon_wiring.py
```

On the device it runs as `freestar-fileserver.service` (`os/overlay/etc/systemd/system/`), as
user `pi` with only the capability to bind port 80, before the stock world so that it holds the
port first. Options: `--listen ADDR:PORT` (default `0.0.0.0:80`), `--image-root DIR`
(`/boot/Image`), `--tmp-root DIR` (`/tmp`: the stock world's `/tmp` is the host's).
