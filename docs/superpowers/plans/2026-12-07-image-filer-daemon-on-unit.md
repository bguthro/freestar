# Image-filer daemon on the unit: bind-first, parity with the stock replies, the app

> Not an implementation plan: a test plan for the owner and Claude to run together on the scope, after the host
> work in `2026-12-07-image-filer-daemon.md` (Tasks 0 to 6). Results go in `docs/validation/updates.md`
> (OBSERVED, dated), as names and booleans only. Nothing here changes code unless a test fails.

**Goal:** see on the unit what host tests cannot: (1) `freestar-image-filer` holds TCP 4801 before the stock imager
can, and the imager carries on with 4700; (2) our replies match the stock replies recorded on 2026-12-07 in
`docs/validation/image-filer-reference.md` (lengths, SHA-256, texts); (3) a real FITS file converts, writes one
thumbnail, and obeys the `"never"` switch; (4) both log bundles open and hold no secret; (5) the phone app's album,
big photo and log upload work with the owner present; (6) the idle close, restarts and a second instance behave;
(7) `pi` can read the journal on a Freestar boot through the `systemd-journal` group.

**Spec:** `docs/superpowers/specs/2026-12-07-image-filer-daemon-design.md`.

## Constraints (all standing rules apply)

- Owner present for the whole session; every step that reboots is announced first.
- Never write p1 or OTP. p3 only via `freestar install` / rollback, and it must read `9752a118…` before and after
  (`sudo sha256sum /dev/mmcblk0p3`).
- No slews, no imaging. The **phone app is used only in Task H**, with the owner, under Freestar (ZWO upgrades are
  blocked there); **never accept a firmware update**.
- Never hand over a command whose effect depends on Freestar versus stock; state which world first (`findmnt /`: p6
  is stock, the squashfs root is Freestar), and change nothing after a command is handed over.
- The image store is `/boot/Image` (exFAT, p8). Files the owner supplies go in **only with their permission**, are
  removed at the end together with any `_thn.jpg` we caused, and are never committed.
- Names and booleans only in notes and in the repo: no log contents, no `sn`, `ssid`, hash of a secret or password.
  Reply bytes are kept only in the scratchpad and deleted at the end.
- `enabled` in `~/freestar` is set only for the install's reboot and **removed at the end**.

## Task 0: the stock reference is already recorded (stock boot)

- [ ] `findmnt /` is p6 (stock). Nothing to capture: the structure, texts, lengths and SHA-256 of the stock replies
  are in `docs/validation/image-filer-reference.md` (the payloads themselves were deleted). Only the one new stock
  fact we need here: `ss -tlnp | grep -E ':(4700|4801)'` shows the stock imager (`zwoair_imager`) owning both.
  Expected: two listeners, one process.

## Task A: the release (host)

- [ ] Tree clean at the commit to ship. `os/build.sh out/p2 out/os-e`, then `freestar-release build` and
  `freestar-release verify` as for the other daemons. Expected: `OK <version>`.
- [ ] In the built root image (host, no unit): the binary is 0755, `freestar-image-filer.service` is enabled, `/etc/group`
  has `systemd-journal`, and `dhcpcd.service` and `dnsmasq.service` exist. Expected: all true (recorded in
  `docs/validation/updates.md` by Task 6; repeat for the shipped build).

## Task B: install it the real way (owner present)

- [ ] Arm one boot (`touch ~/freestar/boot-freestar`), announce, reboot into Freestar (`findmnt /` is the squashfs
  root). Under Freestar `touch ~/freestar/enabled`, `freestar-upload 192.168.11.124 PKG`. Expected: the unit reboots
  into the new release, confirmed within a minute, p3 `9752a118…`.
- [ ] Record `freestar status`, `systemctl status freestar-image-filer`, the journal since boot (names only).

## Task C: bind-first, read access and the journal group (Freestar boot)

- [ ] `ss -tlnp | grep 4801`: exactly one owner, `freestar-image-filer`, user `pi`. The stock imager is still running
  (`pidof zwoair_imager`, same PID after a further 2 minutes) and still owns 4700; its 4801 bind failed and it carried
  on (record the imager's log line, names only).
- [ ] `grep Cap /proc/$(pidof freestar-image-filer)/status`: `CapEff` all zero, `NoNewPrivs: 1`; `id` of the process
  shows the `systemd-journal` group.
- [ ] As `pi` on this Freestar boot: `journalctl -k -n 1` prints a line (the stock-boot refusal does not apply here).
  **If it is refused, the group is missing or not applied: stop and fix the unit before going on.**
- [ ] The service journal has no `log source ... is not readable` lines for the kernel, `dhcpcd` or `dnsmasq`.

## Task D: parity with the stock replies (Freestar boot, from the Mac)

For each reply report only booleans and lengths. Compare with `image-filer-reference.md`.

- [ ] `test_connection`: payload `server connected!`, header bytes as recorded (imgType 0, dataType 0).
- [ ] `get_img_thumbnail` for `MyWorks/Lunar_video/2026-02-28-222632-Lunar.mp4`, with a leading `/`, as
  `/boot/Image/MyWorks/...`, as the array form, and for the folder name: the `_thn.jpg`, **11 013 bytes, SHA-256
  `4caf9192…55c9`**, imgType 4. A bare file name, a missing file and `..` escapes: `file not exist`.
- [ ] `get_img_file` of the `.jpg` at offset 0, 1 000, and past the end (length 0); of the `.mp4`: imgType 6,
  1 001 922 bytes whole, ranges byte-equal to the file. A folder name: `file not exist`.
- [ ] `get_fits_file` of the mp4, `compress:false` (raw, dataType 2) and default (ZIP, dataType 3: one entry named
  the base name whose inflated bytes equal the file); a missing file: `open file failed`.
- [ ] The dispatcher texts: `unknown mothod` (id kept), `can't parse`, `can't find id field`, `can't find method
  field`, `invalid id type`; and the two unresolved methods: `no image` and `out of limit`.
- [ ] `begin_streaming`, `get_camera_img`, `get_current_img` on 4801: `unknown mothod`.
- [ ] Repeat the first two bullets with the stock world stopped (`sudo systemctl stop freestar-stock-world`): same
  replies. Start it again (`sudo systemctl start --no-block freestar-stock-world`; without `sudo` it is refused and the stock world stays stopped).

## Task E: a real FITS file (owner supplies it)

> **Request to the owner, at this step:** please dig out one real FITS file from the Seestar (from the NAS, or the
> external drive): a stacked or sub frame, ideally one with its `_thn.jpg` if you have it. A second, from a different
> target, is welcome. Tell me where it is; I copy it onto the scope's image store **only after you say yes**, and
> remove it, with anything we generated beside it, at the end.

- [ ] With permission, copy the file to `/boot/Image/MyWorks/Scratch/` (a folder we create and later remove). Note
  its size and name (not contents).
- [ ] `get_img_file_in_jpg`: a JPEG comes back (starts `FF D8`, ends `FF D9`), imgType 4. The owner views it: **is it
  right way up, and does the stretch look sensible?** (The stretch is a second version, fitted to ZWO's JPEGs on the host; record what looks wrong so the
  next one can be better. Rows keep file order (checked on the host against ZWO's JPEG of a real stack); if the picture is upside down, that is the
  one-line fix, found here.)
- [ ] `ls /boot/Image/MyWorks/Scratch/`: exactly one new file, `<name>_thn.jpg`, owned by `pi`, long edge 264 px; a
  second request leaves it unchanged (same mtime). No temporary dot-files remain.
- [ ] The switch: write `{"thumbnails":"never"}` to `/home/pi/freestar/image-filer.json`, delete the generated
  `_thn.jpg`, request the JPEG again. Expected: a JPEG comes back and **no** `_thn.jpg` appears. Set it back to
  `"write"` (or remove the file) and repeat once: it reappears.
- [ ] Time and memory for the conversion (names and numbers only): seconds for the full-size JPEG and
  `VmHWM` of the process afterwards. Expected: well under the unit's RAM; a second request while one runs waits.
- [ ] `get_fits_file` of the real FITS, compressed: the ZIP's inflated bytes equal the file (SHA-256 compared on the
  Mac against the original).

## Task F: the log bundles (Freestar boot)

- [ ] `get_server_log`: a ZIP; list **entry names and sizes only**. Expected: `tmp/zwo/log/dmesg.txt`, `dhcpcd.txt`,
  `dnsmasq.txt` and the stock world's `log_*.txt`; no `wpa_supplicant`, `hostapd`, `dump/`, `svr_log_bk/` or anything
  from `/home/pi`. Grep the inflated entries on the Mac for the scope's `ssid`, its Wi-Fi passphrase and the licence
  serial and report only `found: false`. Compare the entry-name set with the stock's 206-entry bundle and note the
  difference (ours is deliberately smaller).
- [ ] `get_user_log`: with no `/boot/Image/log` folder: `open file failed`. With the owner's permission create
  `log/Autorun_Log_test.txt` (a few bytes) and request again: a ZIP holding exactly that entry; remove both after.

## Task G: hostile input, idle, restarts, the second instance

- [ ] From the Mac: a line of junk, a 1 MB line with no terminator, `[`×100 000, invalid UTF-8 in a name, a 5-byte line,
  a connection that sends nothing. Each ends without a reply or with a text error; a valid request afterwards still
  works; `systemctl status` shows the same PID; the journal has no panic.
- [ ] Idle close: open a connection from the Mac and send nothing; it is closed after about 15 s (stock does the same).
  A connection from the scope itself (loopback) is not closed.
- [ ] 17 connections from the Mac held open: the 17th is closed at once, the other 16 keep working; releasing one
  lets a new one in.
- [ ] `sudo systemctl restart freestar-image-filer`: answering again within ~3 s; READY after the bind.
- [ ] A second instance by hand (`sudo -u pi /usr/lib/freestar/freestar-image-filer`): it does not exit, does not share
  the port (it retries), and our answers are unaffected; kill it.

## Task H: the phone app (owner)

- [ ] Owner opens the Seestar app on the phone, on the scope's Wi-Fi, under Freestar. Open the album: the Lunar
  video's thumbnail appears; open the big photo / the video; **with the Task E file in place, its thumbnail and photo**.
  Record, for each, whether it worked. Then Settings, upload the log (the app fetches `get_server_log` and
  `get_user_log` itself): record whether it completed. Decline any firmware update offered (it is blocked, and the
  attempt must not change anything).
- [ ] If any app action fails, capture the request line from the service journal (names only), then compare with
  Task D's rows before concluding.

## Task I: back to a known state

- [ ] Remove the Task E files and everything we caused beside them (`MyWorks/Scratch/`, `log/Autorun_Log_test.txt`
  and the folder if we created it), and `/home/pi/freestar/image-filer.json` if we created it. `ls /boot/Image`
  shows the Lunar entry only again; its `_thn.jpg` still hashes `4caf9192…`.
- [ ] Remove `~/freestar/enabled`, reboot to stock, `findmnt /` is p6, `freestar status` shows stock, p3 `9752a118…`.
  Delete the scratch reply files. Update `docs/validation/updates.md` and `daemons/image-filer/README.md` status;
  fix any stretch or orientation finding as a separate commit.
