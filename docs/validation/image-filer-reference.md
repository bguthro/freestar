# TCP 4801 on the stock imager: reference replies (OBSERVED 2026-12-07)

Plan: `docs/superpowers/plans/2026-12-07-image-filer-daemon.md`, Task 0. Boot: **stock** (root on p6), stock
imager listening on 4801, p3 untouched. One request per connection, from a laptop on the LAN, owner present.
The image store held one album entry: `MyWorks/Lunar_video/` with a 1 001 922-byte `.mp4` and its 11 013-byte
`_thn.jpg`. Two requests wrote scratch files on the unit with the owner's approval: `get_fits_file` with
compression, and `get_server_log` (both under the stock world's `/tmp`). Recorded here: structure, texts,
lengths and SHA-256 of non-secret payloads only; the captures were deleted. `Name` below is the file's base
name; `T` is the Lunar `_thn.jpg` (length 11 013, SHA-256 `4caf91920a2c9f7f8835c72b254e516a9e3502c344db02ba0ea550b846e055c9`).

## Header, as sent

Every reply: magic `03 C3`, version 2, header length 80, payload length, byte 10 = first payload byte, byte 11 =
last payload byte (0 when the payload is empty), byte 12 = 0, imgType, dataType, byte 15 = low byte of the
request id (0 for an unparseable request), width and height 0, bytes 20 to 23 zero, **hfd 1000 on every binary
reply and 0 on text**, image id: **-1 on imgType 6 replies, 1 or 2 on the imgType 4 replies (varied between
calls), 0 on text**, bytes 30 to 79 zero. No bytes follow a payload.

## Replies

| Request | imgType / dataType | Payload |
|---|---|---|
| `test_connection` | 0 / 0 | text `server connected!` (17 bytes) |
| `get_img_thumbnail` of the `.mp4`, by root-relative name, by one leading `/`, by `/boot/Image/...` absolute name, and by array form | 4 / 2 | `T` (all four identical) |
| `get_img_thumbnail` of the folder `MyWorks/Lunar_video` | 4 / 2 | `T` |
| `get_img_thumbnail` by bare file name (no folder), by a missing name, by a name with `..` out of the store | 0 / 1 | text `file not exist` (14 bytes) |
| `get_img_thumbnail` or `get_img_file` with no `name` | 0 / 1 | text `expected string param` |
| `get_img_file` of `T`, offset 0 or absent | 4 / 2 | `T` |
| `get_img_file` of `T`, offset 100 | 4 / 2 | 10 913 bytes, SHA-256 `dc1661c49700f6b3436bd3fa2a17438a5f45af7d791c241a43f85fa00cf20396` |
| `get_img_file`, offset 20 000 (past the end) | 4 / 2 | payload length 0, bytes 10 and 11 zero |
| `get_img_file` of a missing file | 0 / 1 | text `file not exist` |
| `get_fits_file` of `T`, `compress` false | 6 / 2 | `T` |
| `get_fits_file` of `T`, `compress` true **or absent** | 6 / 3 | a ZIP archive (`PK`), one entry named `Name` (the base name, no folder), 11 013 bytes, deflate; the entry inflates to `T`. The archive bytes differ between calls |
| `get_fits_file` of a missing file | 0 / 1 | text `open file failed` (16 bytes) |
| `get_fits_file` with no `name` | 0 / 1 | text `expected string param` |
| `get_img_file_in_jpg` of the `.mp4` and of `T` | 0 / 1 | text `invalid params` |
| `get_img_file_in_jpg` of a missing file | 0 / 1 | text `file not exist` |
| `get_batch_stack_thumbnail` with no params, `{"frame_type":"light"}`, `{}`, or the string `"x"` as params | 0 / 1 | text `no image` (8 bytes) |
| `get_batch_stack_thumbnail` with `{"frame_type":"banana"}` | 0 / 1 | text `fail to operate` |
| `get_img_page_thumbnail` page 0 or page 1 | 0 / 1 | text `out of limit` (12 bytes) |
| `get_img_page_thumbnail` with no `page` | 0 / 1 | text `expected int param` |
| `get_user_log` (no `log` folder in the store) | 0 / 1 | text `open file failed` |
| `get_server_log` | 6 / 3 | a ZIP of 206 entries, about 3.4 MB. Entry paths start `tmp/zwo/log/` (`dmesg.txt`, `dhcpcd.txt`, `dnsmasq.txt`, `log_imager*.txt`, `log_guider.txt`, `log_httpserver.txt`, `log_updater.txt`, `updater/`, `dump/`, `wpa_supplicant.log`, `hostapd.log`) and `tmp/zwo/svr_log_bk/` (older logs, `Alpaca/`). Deflate and stored entries both occur |
| unknown method, or a method differing in case (`Test_Connection`), or a 4800-only method (`begin_streaming`) | 0 / 1 | text `unknown mothod`, id byte = the request id |
| a line that is not JSON | 0 / 1 | text `can't parse`, id 0 |
| a request with no `id` | 0 / 1 | text `can't find id field`, id 0 |
| `"method"` not a string (`7`) or absent | 0 / 1 | text `can't find method field`, id 0 (**not** `invalid method type`) |
| `"id"` a string | 0 / 1 | text `invalid id type`, id 0 |

## Where this differs from the spec or the design (to be ruled on in the plan)

- Missing file and a name outside the store give `file not exist` (not a numeric 102 text) for the thumbnail,
  `get_img_file` and `get_img_file_in_jpg`; `get_fits_file` and `get_user_log` give `open file failed`.
- `get_img_file` of a JPEG is imgType 4, not 6; `get_fits_file` is 6.
- The two unresolved methods do not validate parameters (only `frame_type` as a string outside the four names
  fails), and the page method answers `out of limit`, not `no image`.
- A non-string `method` gives `can't find method field`.
- `get_server_log` holds the stock world's `log_*.txt` files, the unit's `dmesg`/`dhcpcd`/`dnsmasq` captures, and
  also `wpa_supplicant.log` and `hostapd.log`.
