# File server daemon on the unit: bind-first, downloads, uploads

> Not an implementation plan: a test plan for the owner and Claude to run together on the
> scope, after the host work in `2026-12-07-fileserver-daemon.md` (Tasks 1 to 4). Results go in
> `docs/validation/updates.md` (OBSERVED, dated). Nothing here changes code unless a test fails.

**Goal:** see on the unit what host tests cannot: (1) `freestar-fileserver` holds `*:80` before
ZWO's file server can, and ZWO's side carries on harmlessly; (2) real files in `/boot/Image` are
served byte-identically, with Range, If-Range, HEAD and the rate limit; (3) uploads land only in
the tmpfs directory and vanish at reboot; (4) traversal is refused and `/boot/Image` is never
written; (5) the owner's album still lists over SMB.

**Spec:** `docs/superpowers/specs/2026-12-07-fileserver-daemon-design.md` (§3 paths, §5 behaviour,
§7 service, §9 open questions).

## Constraints (all standing rules apply)

- Owner present for the whole session; every step that reboots is announced first.
- Never write p1 or OTP. p3 only via `freestar install` / rollback, and it must read `9752a118…`
  before and after (`head -c <saved boot.img size> /dev/mmcblk0p3 | sha256sum`).
- No slews, no imaging, **no Seestar app** (it forces a firmware upgrade). Do not run ZWO's updater.
- `/boot/Image` (the owner's p8) is read-only for us: take a listing with sizes and mtimes
  (`find /boot/Image -type f -printf '%s %T@ %p\n' | sort | sha256sum`) before and after; they must be equal.
- Never hand over a command whose effect depends on Freestar versus stock; state first
  (`findmnt /`), and change nothing after a command is handed over.
- Scope-side reads of ZWO scripts are for a researcher only; here we observe processes, ports and
  logs, never script text.
- `enabled` in `~/freestar` is set only for the install's reboot and **removed at the end**.

## Task A: the release (host)

- [ ] Tree clean at the commit to ship (`git status` empty; `git describe` shows the version; no tag
  needed). `os/build.sh out/p2 out/os-f`, then
  `uv run --with cryptography python os/update/freestar-release build --root out/os-f/root-<version>.sqfs
  --zimage out/p3ci/zImage --out out/pkg-f` and `freestar-release verify`. Expected: `OK <version>`,
  about 110 MB. (Already built once as `0.3.1-9-g2792f6f`; rebuild if HEAD moved. Two builds were
  byte-identical, sha256 `35c82874…`.)

## Task B: install it the real way (owner present)

- [ ] State: stock (`findmnt /` is p6), `current` confirmed, `previous` kept. Arm one boot
  (`touch ~/freestar/boot-freestar` on p5), announce, reboot into Freestar.
- [ ] Under Freestar: `touch ~/freestar/enabled`, upload with `freestar-upload 192.168.11.124 PKG`
  (the updater is already on the unit). Expected: `Receive complete`, `Update` `copy file`,
  `write disk`, `restart server`; the unit reboots into the new release; `pending` then confirmed
  within a minute; p3 `9752a118…`.
- [ ] Record: `freestar status`, `systemctl status freestar-fileserver`, the journal since boot.

## Task C: bind-first, observed

- [ ] `ss -ltnp | grep ':80 '`: expected `freestar-fileserver` on `*:80`, user `pi`; no
  `zwoair_file_server` listening on 80.
- [ ] `ps` in the stock world: is `zwoair_file_server` running, exited, or restarting? If it is
  restarting, the CPU of the stock world's idle daemons over a minute (`top -b -n 2`, ~60 s apart).
  Expected: no busy loop. **Answers design open question 2** (does ZWO's side retry in a loop). If it
  does and costs more than a few percent CPU, stop here and report; the fix is a design decision.
- [ ] Capabilities: `grep Cap /proc/$(pidof freestar-fileserver)/status`: only `cap_net_bind_service`
  effective; `NoNewPrivs: 1`.
- [ ] The daemon cannot write the owner's images: as the service user, `sudo -u pi touch
  /boot/Image/.fs-write-test` must fail (read-only via `ProtectSystem=full` applies to the
  *service*; a plain `sudo -u pi` shell is not sandboxed, so instead check the unit's view:
  `systemd-run --pty -p ProtectSystem=full -p User=pi touch /boot/Image/.fs-write-test`). Expected:
  "Read-only file system". Answers design open question 3. Remove any file this creates.

## Task D: downloads from the real image store

- [ ] Take the `/boot/Image` listing hash (constraint above) and keep it.
- [ ] Choose three real files of different sizes (a small JPEG or thumbnail, a FITS file, the largest
  MP4 under, say, 200 MB). For each: `curl -sS -o f http://192.168.11.124/<path>` from the host, then
  compare `sha256sum f` with `ssh pi@scope sha256sum /boot/Image/<path>`. Expected: identical.
- [ ] Headers on one of them (`curl -sI`): `Content-Type: application/octet-stream`,
  `Accept-Ranges: bytes`, `Content-Length` = size, an unquoted `ETag`.
- [ ] Range: `curl -r 100-199` returns 100 bytes equal to `dd`-extracted bytes from the original;
  `curl -r 99999999999-` is `416` with `Content-Range: bytes */<size>`; If-Range with the ETag gives
  `206`, with a wrong value `200` and the whole file.
- [ ] HEAD on a missing file `404 File not found`; GET on a directory (`/MyWorks`) `404`; GET `/` `404`.
- [ ] Rate limit: write `262144` to `/tmp/zwo/http_download_rate_limit` (the stock world's `/tmp` is
  the host's `/tmp`), download the 50 MB-ish file. Expected: about 4 times 64 KiB per second, so
  roughly 200 s for 50 MB; abort after 20 s and check `curl -w '%{speed_download}'` is near 262144
  (within 15 %). Remove the file; the next download is fast again within ~20 s.
- [ ] Concurrency: 20 parallel `curl` of a small file; expected all succeed (the 17th and later may
  be slow, none fail), the daemon's RSS stays small (`ps -o rss`).

## Task E: refusals, uploads, upload.txt

- [ ] Traversal: `curl --path-as-is` for `/../etc/passwd`, `/%2e%2e/etc/passwd`, `/..%2f..%2fetc/passwd`,
  `/MyWorks/..%00/x`. Expected: `403 Access forbidden` each, no file content.
- [ ] Upload: `curl -T small.bin http://scope/ai_process/test.bin` (PUT) and
  `curl -F file=@small.bin http://scope/ai_process` (POST). Expected: `200` each; the files exist only
  under `/tmp/zwo/Image/` (not under `/boot/Image`); `GET /ai_process/test.bin` returns them.
- [ ] Caps: PUT a 70 MB file: `413`, nothing left in `/tmp/zwo/Image` (no `.upload-*`); two 60 MB
  files then a third: `413` on the third (128 MiB directory cap). Free RAM (`free -m`) before and
  after; remove the test files.
- [ ] `GET /ai_process/upload.txt` with no such file: `404`; create `/boot/Image/ai_process/upload.txt`
  only if the owner agrees (it writes p8: say so and ask); otherwise skip and note it as not tested.
- [ ] After the stock world is up: the owner opens nothing in the app. SMB check: from the host,
  `smbclient -L` / mount the share and list the album folders. Expected: the same listing as before the
  session.
- [ ] Reboot (announced): `/tmp/zwo/Image` is empty again (tmpfs), the daemon is back, port 80 is
  ours before the stock world starts (journal ordering: `freestar-fileserver` ready before
  `freestar-stock-world`).
- [ ] Listing hash of `/boot/Image` equals the one taken at the start of Task D.

## Task F: leave it tidy and write it down

- [ ] End state: stock default (`rm ~/freestar/enabled`), the new release current and confirmed,
  previous kept, p3 `9752a118…`, p1/p2/p4 unchanged, no test files in `/tmp/zwo/`.
- [ ] `docs/validation/updates.md`: a section "The file server daemon on the unit", each row dated and
  marked OBSERVED, with the evidence lines; answers to design open questions 2 and 3 (and 4 if the
  `upload.txt` test was run).
- [ ] Update `daemons/fileserver/README.md` status and the `daemons/README.md` row to "run on the unit".

## Review focus

- A client that opens a connection and says nothing: closed at 5 s (host-tested; spot-check with `nc`).
- ZWO's own file server losing the bind race after a restart of our daemon: it would take port 80.
  `systemctl restart freestar-fileserver` while the stock world runs: the daemon retries for 20 s,
  and the window is real. Observe who gets port 80 and record it.
- Power loss at any point: nothing persistent was written except what the install did.
