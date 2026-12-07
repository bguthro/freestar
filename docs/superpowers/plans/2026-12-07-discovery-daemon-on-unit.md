# Discovery daemon on the unit: bind-first, field-by-field parity, the app

> Not an implementation plan: a test plan for the owner and Claude to run together on the scope,
> after the host work in `2026-12-07-discovery-daemon.md` (Tasks 1 to 4). Results go in
> `docs/validation/updates.md` (OBSERVED, dated). Nothing here changes code unless a test fails.

**Goal:** see on the unit what host tests cannot: (1) `freestar-discovery` holds UDP 4720 before the
stock imager can and the imager carries on; (2) `pi` can read every source (no omitted field);
(3) our reply matches the stock reference field by field; (4) `tcp_client_num` follows real
connections to 4700; (5) hostile datagrams get silence and the daemon stays up; (6) the phone app
lists the scope and copes with the fields we omit; (7) what the stock imager writes when the
connection lock is enabled (settles design §7, lock-without-password).

**Spec:** `docs/superpowers/specs/2026-12-07-discovery-daemon-design.md` (§6 sources, §7 lock and
`is_verified`).

## Constraints (all standing rules apply)

- Owner present for the whole session; every step that reboots is announced first.
- Never write p1 or OTP. p3 only via `freestar install` / rollback, and it must read `9752a118…`
  before and after (`sudo sha256sum /dev/mmcblk0p3`).
- No slews, no imaging. The **phone app is used only in Task H**, with the owner, under Freestar
  (ZWO upgrades are blocked there); never accept a firmware update.
- Never hand over a command whose effect depends on Freestar versus stock; state first
  (`findmnt /`), and change nothing after a command is handed over.
- Names and booleans only in notes and in the repo: never the `sn`, `ssid`, `bssid`, hash or any
  password. Scan replies are kept only in the scratchpad (never committed) and deleted at the end.
- `enabled` in `~/freestar` is set only for the install's reboot and **removed at the end**.

## Task 0: the stock reference (stock boot, before anything of ours)

- [ ] `findmnt /` is p6 (stock). From the Mac, one unicast scan to the scope's UDP 4720
  (`{"id":7,"method":"scan_iscope","params":""}` + CRLF), save the datagram bytes to the scratchpad
  as `ref.raw`. Expected: ~340 bytes, no terminator, source port 4720.
- [ ] Record on the scope what ZWO's responder reads from: `ss -ulnp | grep 4720` (owner process).

## Task A: the release (host)

- [ ] Tree clean at the commit to ship. `os/build.sh out/p2 out/os-d`, then
  `uv run --project tools --with cryptography python os/update/freestar-release build --root
  out/os-d/root-<version>.sqfs --zimage out/p3ci/zImage --out out/pkg-d` and `freestar-release
  verify`. Expected: `OK <version>`.

## Task B: install it the real way (owner present)

- [ ] Arm one boot (`touch ~/freestar/boot-freestar`), announce, reboot into Freestar; under Freestar
  `touch ~/freestar/enabled`, `freestar-upload 192.168.11.124 PKG`. Expected: the unit reboots into
  the new release, confirmed within a minute, p3 `9752a118…`.
- [ ] Record `freestar status`, `systemctl status freestar-discovery`, the journal since boot.

## Task C: bind-first and read access

- [ ] `ss -ulnp | grep 4720`: exactly one owner, `freestar-discovery`, user `pi`. The stock imager is
  still running (`pidof zwoair_imager`, same PID after a further 2 minutes) and its 4700 and 4400 link
  are up.
- [ ] The journal has **no** `omitting ...` lines. If any appears, a source is unreadable by `pi`
  (the design's first risk): stop, note which file, fix the design before going on.
- [ ] `grep Cap /proc/$(pidof freestar-discovery)/status`: `CapEff` all zero, `NoNewPrivs: 1`.

## Task D: parity with the stock reference

- [ ] Scan the scope once (unicast, as Task 0); save as `ours.raw`. Compare with `ref.raw` and
  report only booleans: same top-level key order; same `result` key order; per field: present in
  both, equal (except `Timestamp`, and `tcp_client_num` which may differ); `password` is expected to
  be **absent** in ours and present in the reference (a deliberate deviation); length difference.
  Expected: every other field present and equal.
- [ ] Repeat with the stock world stopped (`sudo systemctl stop freestar-stock-world`): same reply.
  Start it again (`systemctl start --no-block freestar-stock-world`).

## Task E: `tcp_client_num`

- [ ] With no connection to 4700 from the Mac: 0. Open one TCP connection to 4700 from the Mac and
  hold it: 1 (the reply and `ss -tn sport = :4700` agree). Open a second connection from the same
  Mac: still 1 (distinct IPs). If a second host is available, 2. Close them: 0 again.

## Task F: hostile datagrams

- [ ] From the Mac: no-terminator request, an unknown method, junk, a 60 KB datagram, a `[]` batch:
  all get no reply, and a valid scan afterwards still works; `systemctl status` shows the same PID;
  the journal has no panic. A request with no `id` gets one small `code 200` reply.

## Task G: restart behaviour

- [ ] `sudo systemctl restart freestar-discovery`: back and answering within ~3 s; READY after the
  bind. Start a second instance by hand (`sudo -u pi /usr/lib/freestar/freestar-discovery`): it must
  not exit, must not share the port (it retries), and our answers are unaffected; kill it.

## Task H: the phone app (owner)

- [ ] Owner opens the Seestar app on the phone, on the scope's Wi-Fi, under Freestar. Expected: the
  scope is listed with the right name and model; connecting works. Record whether the app showed any
  "not activated" or lock prompt, and what it did without a `password` member. Decline any firmware
  update offered (it is blocked, and the attempt must not change anything).

## Task I: the lock (stock boot, owner)

- [ ] Reboot to stock. Owner enables the connection lock in the app and sets a password; Claude
  records, by names only, which of `setting2/imager/connect_lock/is_enable` and `/password` now
  appear in `ASIAIR_imager.xml`, and whether the stock scan reply's `connect_lock`/`password` change.
  Owner then disables the lock again. **Answers design §7** (lock enabled with no stored password).

## Task J: back to a known state

- [ ] Remove `~/freestar/enabled`, reboot to stock, `freestar status` shows stock, p3 `9752a118…`.
  Delete `ref.raw`, `ours.raw` from the scratchpad. Update `docs/validation/updates.md` and
  `daemons/discovery/README.md` status.
