# Freestar P3: updates, rollback, and the unit

Plan: `docs/superpowers/plans/2026-12-05-freestar-p3-updates-and-wifi.md`.
Evidence labels as elsewhere in `docs/validation/`.

## What is done and how it was checked

| item | evidence |
|---|---|
| Boot counter, automatic rollback, per-release overlays (initramfs) | host tests, `tools/tests/test_initramfs.py` |
| Shutdown pivot: p6 remounted read-only, loop released, before reboot | host tests (fakes); not yet seen on the unit |
| Release packages (`freestar-release keygen/build/verify`), Ed25519 manifest | host tests, `test_release_package.py` |
| The gate: refuses bad signature, hash, model, arch, size, layout; names ZWO packages and runs nothing in them | host tests, `test_gate.py` |
| Installer from the unit's own p3; every step atomic or repeatable; `freestar rollback` | host tests, `test_install.py` |
| `freestar status/confirm/rollback/stock/install`, confirm unit, 10-minute unconfirmed watchdog | host tests, `test_freestar_cli.py` |
| Wi-Fi saves written back to p5 in stock's form, merged if p5 changed | host tests, `test_wpa.py` |
| P2 review leftovers (p8 required, block-device filter, rootfs wait limit) | host tests |
| Root image byte-reproducible | OBSERVED (2026-12-05): two builds of `a6a1f8a` both gave sha256 `d8a7a200f14596c22e9b8faab6a8537e7125605857ccc2562edcb37929bc4c46` (100,728,832 bytes) |

601 host tests pass at `b0e9eb7`; the final-review fixes add more (see git log).

## Not done

- **The OTA route (Tasks 1 and 7).** The research for the update path was
  stopped by an automated safeguard before it wrote anything, so the stand-ins
  that route an upload from `zwoair_updater` to the gate are not built. A
  release is delivered over SSH instead: copy it to the scope, then
  `sudo freestar install PKG` (same gate, same installer).

## Wi-Fi/BT firmware (Task 11)

- No public copy of the unit's files was found (2026-12-05): Armbian,
  Radxa, Orange Pi, CoreELEC, LibreELEC and Joshua-Riek firmware repos with
  their file history, and about 30 public `rkwifibt` copies, every branch.
  Public Wi-Fi firmware versions: 7.45.96.2, .27, .34, .61, .68, .91, .150,
  .201, .203; the unit's is .125 (Jan 2022). No public `nvram_ap6256.txt`
  (2,874 bytes, dated Mar 2023 on the unit) or `BCM4345C5.hcd` (59,708
  bytes) matches. The one match is `fw_bcm43456c5_ag_apsta.bin` (.61), which
  the unit has but doesn't load. The unit has no `clm_bcm43456c5_ag.blob`.
- So Freestar copies the unit's own files (owner's choice): `wifi-firmware.sh`
  makes `p6:/freestar/firmware/` from stock p6, and
  `/usr/lib/freestar/wifi-firmware.manifest` records the names and the test
  S50's checksums. Nothing is fetched or shipped.
- The copy is used only for a boot whose `try-open` lists `wifi-firmware`;
  stock p6's files stay the default.

### On the unit, owner present (OBSERVED 2026-12-05)

Release D (`20261205-f299622`), installed with `install-dev.sh` from stock
(p3 unchanged, `9752a118…`).

| boot | result |
|---|---|
| armed, nothing listed | "wifi-firmware: copied the unit's files to /run/freestar/system/firmware": the three files and the `nvram.txt` link, all three checksums equal to the manifest's. Wi-Fi from stock p6's files (`/run/freestar/wifi-firmware` → stock p6) with ZWO's driver; wlan0 and uap0 up; confirmed; no failed units. |
| armed, `try-open`: `bcmdhd`, `wifi-firmware` | both "ours, this boot only"; `/run/freestar/wifi-firmware` → `/run/freestar/system/firmware`; our driver (101.10.361.28) loaded the copy's `fw_bcm43456c5_ag.bin` (7.45.96.125) and `nvram_ap6256.txt`. wlan0 on 5240 MHz at 162 Mbit/s, uap0 on channel 48; the usual reconnect as hostapd starts; confirmed; no failed units. 20 pings 0% loss, avg 29 ms; 40 MB over SSH 4.0 s to the scope, 7.4 s from it. `try-open` consumed. |

So with both listed, Wi-Fi reads nothing from stock p6. Not yet run: ZWO's
driver with the copy (its `nvram.txt` link).

Incident, same session: with the scope on stock software, `sudo rm -rf
/freestar` (a command I had written for a Freestar boot, where `/freestar`
is a stray folder in the release's writable layer) deleted p6:/freestar:
releases A, B and C with their boot images, their writable layers,
`overlay.p2` and the log. Nothing else on p6 or p5 changed, p3 kept our
kernel, and the next boots were stock. D was then installed fresh. Lesson:
`install-dev.sh` is for a scope on stock software (under Freestar it writes
into the release's writable layer); and a command naming `/freestar` means
different folders under stock and Freestar.
## `bcmdhd` from public source (Task 10)

- Stock's is 101.10.361.29 (`r892223-20221214-2`). No public tree with it
  was found (GitHub code search and the Rockchip-layout kernel trees of
  Rockchip, Armbian, Radxa, FriendlyElec and Orange Pi, 2026-12-05). Public
  versions of the same line: .20 (Rockchip `develop-5.10`), .24, .25, .28
  (Rockchip's commit `ad51c37f`, in FriendlyElec's and iocodev's 4.19
  trees), .32 and .34 (packaged for other chip vendors); newer code lines
  (101.10.591) are in 6.1 trees.
- Pinned: .28, the nearest earlier one, from the commit `ad51c37f`
  (`tools/kernel/bcmdhd.lock`).
- Built 2026-12-05 in the gcc6 container with no warnings: vermagic
  `4.19.111 SMP preempt mod_unload ARMv7 p2v8`, no module dependencies,
  sha256 `26bba0cb2f7aba4d4026fc4761a60ebaf3de8a4a805664bd87f84bc88db35167`.
  READ (our module and its source): it has the parameters seen on stock
  (`firmware_path`, `nvram_path`, `clm_path`, `op_mode`); its base paths are
  `/vendor/etc/firmware/fw_bcmdhd.bin` and `nvram.txt` (from the kernel
  config); and its chip table maps 4345 rev 9 to `bcm43456c5_ag`, which is
  the `fw_bcm43456c5_ag.bin` stock loads.
- Loaded only for a boot whose `~/freestar/try-open` lists `bcmdhd`
  (`os/README.md`), so it is opt-in.

### On the unit, owner present (OBSERVED 2026-12-05)

Release C (`20261205-bab0a82`) installed with `install-dev.sh`, p3 = B's
boot image (sha256 `9752a118…`, read back OK; the initramfs is unchanged
since B). Three armed boots: ZWO's driver, ours, ZWO's again.

| | ZWO's (101.10.361.29) | ours (101.10.361.28) |
|---|---|---|
| loaded by | `early-modules.sh`, stock p6 | `early-modules.sh`: "bcmdhd: ours (/usr/lib/freestar/modules/bcmdhd.ko), this boot only"; `try-open` consumed from p5 |
| chip firmware | 7.45.96.125 (`g9814eece`) | same |
| files | — | `fw_bcm43456c5_ag.bin`, `nvram_ap6256.txt`, `clm_bcm43456c5_ag.blob` (stock's `nvram.txt` is a link to `nvram_ap6256.txt`: the same file) |
| MAC addresses | wlan0 `c0:f5:…`, uap0 `c2:f5:…` | same |
| wlan0 | 5 GHz (5240 MHz), 180 Mbit/s, same IPv4 | same |
| uap0 (the scope's AP) | up, channel 48, 40 MHz | same |
| wpa_supplicant | connected, then disconnected by the scope (reason 3) about 5.5 s later as hostapd started, reconnected 2.5 s after | same, both times |
| ping (20) | 0% loss, avg 64 ms | 0% loss, avg 80 ms (min 32, max 158: power-save spread) |
| 40 MB over SSH, to / from the scope | 4.0 s / 8.8 s | 4.0 s / 9.0 s |
| release confirmed, `zwoair_imager` running, no failed units | yes | yes |
| driver errors at load | `config.txt` missing (ignored), preserve log, country-code event, 6 GHz bw_cap, roamscan | `config.txt` missing, preserve log, country-code event, rtt proxd |

The next boot after ours loaded ZWO's again, as designed.
- Found on the way: nothing copied `~/freestar/try-open` to `/run`, so the
  one-boot `ak09915` trial never took effect. `early-modules.sh` does it now.

## The unit, 2026-12-05 (OBSERVED)

- Old P2 roots removed from `p6:/freestar/roots/` (all but
  `p2-20261205-36a2de4`) to free space: 397 MB → 880 MB free on p6.
- P2's writable layer moved aside to `p6:/freestar/overlay.p2` (kept). It held
  the P2 root's `ld.so.cache` and dpkg state; a new release starts empty
  (spec §5.2).
- Release A, root `20261204-b357e80` (with the final-review fixes),
  installed with `os/dev/install-dev.sh`; `current` = `20261204-b357e80`.
  (An earlier A, `20261204-13cedd0`, was installed first and replaced before
  it ever booted; its root is still in `roots/` and the next install prunes it.)
- p3 = the unit's stock `boot.img` with A's kernel (P3 initramfs), sha256
  `9752a118fd452a750ab51c3852ca40484f7fab22ab9910422f7e1977d9bbd695`, read
  back OK. p6 is 86% full (672 MB free).
- `os/dev/install-remote.sh` (P2) still made an empty `overlay/`; removed
  from the script and the unit.

## Wi-Fi on stock (OBSERVED 2026-12-05, runtime only)

- `bcmdhd` 101.10.361.29 (`wlan=r892223-20221214-2`, `20251017-ACS`), built from
  `drivers/net/wireless/rockchip_wlan/rkwifi/bcmdhd_wifi6`. Module parameters
  `firmware_path`, `nvram_path`, `clm_path` empty; `op_mode=0`.
- Chip 4345 rev 9; firmware 7.45.96.125 (`g9814eece`); CLM 9.2.9.
- Paths the driver chose: firmware `/vendor/etc/firmware/fw_bcm43456c5_ag.bin`
  (606,190 bytes, sha256 `4e0d27ab7486d419f2e2c2ef473dad775df9a046428cf0bd2c46fbd80c5c7da9`),
  nvram `/vendor/etc/firmware/nvram.txt` (2,874 bytes, `#AP6256_NVRAM_V1.4_06112021`),
  CLM `clm_bcm43456c5_ag.blob`, config `config.txt`.
- Other files: `fw_bcm43456c5_ag_apsta.bin` sha256
  `7978727a783db09f44de2e87b3348adf0fa0b1c6f85ee093545f94f0e57f180f`;
  `nvram_ap6256.txt` sha256
  `5296a5d739f28a2a4467b7bfa25bf6ec1331abfcdf12265f72d72aad5ea2eecd`;
  `BCM4345C5.hcd` sha256
  `75c05deecd707bdb174b6706e3aa84cffef0f4e29fd47f3200434465f51df2a6`.
- Stock `wpa_supplicant` v2.8.20260317.
- 4.19's partition uevent has `PARTN` and `PARTNAME`, no `PARTUUID`.

## On the unit, owner present (OBSERVED 2026-12-05)

Times are from the scope's clock; "confirmed" means `freestar status` showed
`tries: 0` and `pending: no`, and the confirm unit had finished.

| step | result |
|---|---|
| One armed boot of A (`b357e80`) | Freestar (Debian 13), `boot.log`: `FREESTAR 20261204-b357e80 (try 1)`. SSH about 30 s after the reboot; confirm unit finished 19 s after boot; wlan0 and uap0 up; `zwoair_imager` running. Flag consumed. |
| `touch enabled`, reboot, nothing armed | Freestar again, confirmed. p6 mounted with no journal recovery: the shutdown pivot left it clean. |
| B (`93e3181`, package sha256 `c6f377fe…8b51`) copied with `scp` (the scope has no `rsync`), `sudo freestar install` | gate and install took 20 s (`INSTALL` 13:33:57, `INSTALLED` 13:34:17); `pending: yes`, `previous` A; rebooted itself. B booted (try 1) and logged `CONFIRMED` 36 s after the install finished. The prune removed the unbooted `13cedd0` and P2 roots. |
| `sudo freestar rollback` | `ROLLBACK 93e3181 -> b357e80`; A booted and confirmed. |
| `sudo freestar rollback` again (roll forward) | B booted and confirmed; no failed units. |

Not exercised in this session: automatic rollback after two unconfirmed boots,
the 10-minute watchdog, the stock-once fallback, and Wi-Fi write-back. They
were exercised later: see "The safety mechanisms on the unit" (2026-12-06).

Then (same day): B (`20261204-93e3181`) current and confirmed, A previous,
`enabled` set (Freestar boots by default). p6 599 MB free, p5 252 MB free.
To go back to stock: `sudo freestar stock`, then restore stock p3
(`os/dev/install-dev.sh HOST - --flash-boot out/stock/boot.img`, sha256
`b61262ba…`).

Back to stock afterwards, at the owner's request: `sudo freestar stock`
(the scope then booted stock userspace on our kernel), then stock p3
written back with `install-dev.sh` (read back `b61262ba…`) and a reboot.
OBSERVED: Raspbian 10, ZWO's kernel (`jerry@ubuntu`, gcc 6.3.1), no
`/run/freestar`, wlan0 and uap0 up, `zwoair_imager` running, p3 sha256
`b61262ba…`. `p6:/freestar/` is left in place (B and A, `overlay.p2`);
`touch /home/pi/freestar/enabled` alone does nothing until p3 holds our
kernel again.

## After the owner upgraded the unit with ZWO's updater (OBSERVED 2026-12-06)

The owner ran ZWO's own upgrade on the unit (the unit was on Freestar D
before, `20261205-f299622`, with our `bcmdhd` and `ak09915` loaded by
`try-open`). Everything below is read-only: a baseline taken just before and
the same checks just after. Names and times only; no ZWO script was read.

| | before | after |
|---|---|---|
| Running | Freestar D (Debian 13) | stock (Raspbian 10), root p6 |
| p3 (our kernel) | `9752a118…` | `9752a118…` (unchanged) |
| Wi-Fi firmware, nvram, BT firmware | `4e0d27ab…`, `5296a5d7…`, `75c05dee…` | same three, in stock p6 |
| Stock `bcmdhd` | 101.10.361.29 | 101.10.361.29, file dated 2025-10-27 (not touched) |
| `p6:/freestar` | D, its overlay, `firmware/` copy | all there; `current` = D, `tries` 0 |
| Stock p6 files changed after the baseline | n/a | only `/etc/ld.so.cache`, plus D's own overlay |
| `/home/pi/ASIAIR` (p5) | not recorded | every file in `bin/`, `lib/`, `source/`, `config` dated 2026-12-06 07:27 |
| Other | n/a | `boot.log` has no new line; p5 and p6 both replayed their journal at boot |

Reading: the upgrade replaced only ZWO's application directory on p5. It did
not touch the kernel (p3), stock p6, the Wi-Fi/BT firmware, `bcmdhd`, or
anything of Freestar's. Our p3 still holds, and the unit boots stock userspace
on our kernel, as before the upgrade. The pinned firmware manifest still
matches the unit.

Unresolved: the ZWO app version before and after (it was not recorded before,
and reading ZWO's scripts is the researcher's job, not ours). The journal
replay on p5 and p6 says the reboot was not a clean shutdown; no data was
lost that we can see.

Consequence for Freestar: the stock userspace Freestar runs on top of is
`/home/pi/ASIAIR` on p5, so a ZWO upgrade changes what Freestar launches
without changing its files. `freestar` has no check for that yet.

### The upgrade ran inside Freestar's stock world, so it half-applied (OBSERVED 2026-12-06)

The earlier section's "only the ZWO app directory changed" has a cause. The
upgrade was started while Freestar D was running, so ZWO's updater ran in the
stock world, where writes to the stock root land in a tmpfs layer that
vanishes at stop (design §6) and the eMMC block devices are not present.
From the host journal (`sudo` command lines only; no ZWO script was read):

| What the updater did | Where it landed | After the reboot |
|---|---|---|
| Unpacked the update, stopped ZWO's daemons, `apt install` of its `.deb` files, `rsync` of its system files into `/`, `/etc/zwo` and `/etc/iqfiles`, new NPU init scripts, `updateEngine` copied to `/usr/bin` | stock-world tmpfs (p6 view) | gone |
| `mv` of `zwo-beeper.ko` and `pwm_gpio.ko` into stock's `/lib/modules`, `depmod` | stock-world tmpfs | gone: p6 still has the old `pwm_gpio.ko` and no `zwo-beeper.ko` |
| New `/home/pi/ASIAIR` (`bin`, `lib`, `source`, `config`) | p5, which is shared | kept |
| `ln -s ../../mmcblk0pN /dev/block/by-name/*` | the world's `/dev`, which has no `mmcblk*` nodes | gone, and the links pointed nowhere; no `updateEngine` run appears in the journal, so no partition write was attempted |
| Finished with `reboot -f` | | journals replayed on p5 and p6 |

Partitions p1 to p4 were read afterwards: p3 `9752a118…` (ours, unchanged),
p1 `2c766415…`, p2 `0558d40d…`, p4 `00e46300…`. No before-values exist for p1,
p2, p4, but the world has no device node to write them through.

So the unit is half-upgraded: the new ZWO app on p5, the old everything-else on
p6 (kernel, modules, libraries, NPU scripts, model files, ESP firmware).

Fallout on the first Freestar boot after it (D, try 1):
- `freestar-stock-world` failed: ZWO's start path ran its NPU init (`start_rknn.sh: Permission denied`, the same line as on D's earlier boots, so not new), then tried `insmod zwo-beeper.ko`, which is not on p6, and exited 1.
- `freestar-confirm` did not run (dependency failed); Wi-Fi, the access point, SSH and the camera modules did come up. `zwoair_*` is not running.

Not yet known: whether stock software booted by itself on this half-upgraded
unit fails the same way (our `stock-world.sh` runs under `set -e`; ZWO's own
start path may carry on). That needs one more reboot, to stock.

Consequences for Freestar, to decide with the owner:
1. A ZWO upgrade must be run on stock software, never under Freestar: under Freestar it keeps the p5 half and drops the p6 half.
2. Freestar could refuse or flag it: an updater run in the stock world can be detected from the host (its tarball in the world's `/tmp/zwo/update`), and `freestar` could warn at the next boot that p5's app is newer than p6's. Nothing is built.
3. The way out of this state is to run the upgrade again on stock software (it then writes p6, and p3 with ZWO's kernel, so Freestar's p3 would be replaced and need reinstalling).

### Getting the upgrade offered again (OBSERVED 2026-12-06)

On stock software the app reported "up to date" and would not run the
upgrade: the version it checks is in the new app on p5, which the half-upgrade
kept. Fix, at the owner's approval: put back the pre-upgrade `/home/pi/ASIAIR`
from our own 2026-12-04 `freestar-backup` (its `pi` image checked against the
manifest, `a9e8d3c7…`). The backup's `uboot`, `misc` and `recovery` hashes
equal the unit's p1, p2 and p4 as read after the upgrade, so those three never
changed. Steps:
1. The current (new) `ASIAIR` saved to the NAS first (tar, sha256 `241913f9…` read back on the NAS).
2. The old tree extracted from the image with `debugfs` (owners kept: root, two directories uid 1000), sent to the scope, a dry-run `rsync` listed what would change: 14 files with different content, 8 new files to remove (`source/`, `crashpad_handler`, `crash_upload.sh`, four libraries), and ownership on the rest.
3. Applied with `rsync -a --delete --numeric-ids`, only under `/home/pi/ASIAIR`. A second dry run listed nothing, and the sha256 over every file matches the backup's (`1e9a46e1…`). Nothing else on p5 was touched.

No ZWO file was edited; the directory is a copy of our own backup. The running
daemons still hold the new app in memory until the next boot.

### After the upgrade run properly on stock (OBSERVED 2026-12-06)

The owner ran ZWO's upgrade again, this time with stock software booted.
Read-only comparison with the baseline:

| | baseline | after |
|---|---|---|
| p1, p2, p3, p4 (first 16 hex of sha256) | `2c766415…`, `0558d40d…`, `9752a118…`, `00e46300…` | all four unchanged: this release writes no partition below p5; the kernel stays ours |
| Stock p6 `/lib/modules/.../misc` | `pwm_gpio.ko` (2023, 162828 bytes), no `zwo-beeper.ko` | new `pwm_gpio.ko` (217544 bytes) and `zwo-beeper.ko` (172748), both dated 2026-11-26 |
| Stock p6 other | old `/etc/zwo` models, NPU scripts | new `.rknn` models and `test_asiair_file.sh` in `/etc/zwo`, new NPU scripts, `updateEngine` and `ffmpeg` in `/usr/bin`, `modules.dep` rebuilt, dpkg status updated; `/etc/version` still reads `Seestar_v1.6 20230920` |
| `/home/pi/ASIAIR` (p5) | restored 2026-12-04 copy | new app again, plus `source/` |
| Wi-Fi/BT firmware, stock `bcmdhd` (101.10.361.29, `2af82137…`) | pinned | unchanged; the manifest still matches |
| `/freestar` on p6 | D, `firmware/` copy | untouched (the upgrade does not write there) |
| Running | `zwoair_*` up | `zwoair_*` up, no failed units; `zwo_beeper`, `pwm_gpio`, `eaf`, `pwrled_gpio` loaded and the new modules' vermagic equals ours (`4.19.111 SMP preempt mod_unload ARMv7 p2v8`), so ZWO's new modules load on our kernel |

Reading: with stock software running, the upgrade completes: it updates p6
and p5 and leaves the partitions below them, Freestar's files and our kernel
alone. Ledger of consequences for Freestar:
- Our pinned firmware and `bcmdhd` facts hold across this release.
- ZWO's `pwm_gpio.ko` differs from the unit's factory build; `pwm_gpio.md` covers both builds. `zwo-beeper` has an open driver (`drivers/zwo/zwo-beeper`, host-tested only since 2026-12-03).
- Not yet run: Freestar D on this fully upgraded unit (the next step).

### Which ZWO release this is (owner's statement, 2026-12-06)

The upgrade installed ZWO package **v3.5.0** (the owner's statement; the unit's
`/etc/version` file still reads `Seestar_v1.6 20230920` and the app's own
version query was not answered, so it is not read from the unit).
That is the release `docs/specs/drivers/README.md` names as the reference
binaries, and the newest of the v2.6.1 to v3.5.0 range the specs compare.
Every driver module on the unit has the sha256 its spec records
(`pwm_gpio` `76db4e23…b8e8`, `zwo-beeper` `51a018e2…`, `eaf` `7039f119…`,
`pwrled_gpio` `432c7108…`, `imx462` `df5ddeb3…`, `video_rkcif` `9f9fc634…`,
`ak09915` `c60a274d…`; OBSERVED on the unit 2026-12-06). So the open drivers
were specified from this release's modules: nothing to re-spec. The earlier
note that `pwm_gpio` "changed" was against the unit's factory build, which
`pwm_gpio.md` already covers.

Still open: whether v3.5.0's `zwoair_imager` uses driver commands the specs do
not list. The specs record the v3.5.0 consumers as read from its code (for
`pwm_gpio`, commands 1 to 8), so this is the same release the specs read.

### The beeper after the upgrade (OBSERVED 2026-12-06)

ZWO's `zwo_beeper` module is loaded (refcount 0) but nothing binds to it: the
unit's device tree has no beeper node, there is no `/dev/zwo-beeper`, no
`zwo-beeper` platform device, and no beeper line in `dmesg`. The spec says the
node arrives with the package's boot images, which are written only when the
running kernel is older than the package's; this unit keeps our p3, so none
was written. The PWM controller (`ff430020.pwm`) is present and unrequested.
Consequence: our open `zwo-beeper` can still only be tested on a computer. A
hardware test needs a device tree with the node (and a buzzer on the board,
which the spec lists as unresolved for this S50), and beeping is a physical
action that needs the owner's approval. The first Freestar failure was not a
missing driver: it was the lost p6 writes (above).

## Freestar 0.3.0 on the fully upgraded unit (OBSERVED 2026-12-06)

First release under the new version scheme (`v0.3.0`, commit `52b1177`; root
`root-0.3.0.sqfs`, 109641728 bytes, installed with `install-dev.sh` while the
unit ran stock software, p3 left as ours, `9752a118…`). One armed boot, then
read-only checks, on the unit holding ZWO v3.5.0 (see above).

| Check | Result |
|---|---|
| Boot | Debian 13 on the overlay root; `boot.log`: `FREESTAR 0.3.0 (try 2)` |
| Release state | `confirm` ran and exited 0 about 20 s after boot; `current 0.3.0`, `pending no`, `tries 0` |
| Units | no failed units; `freestar-stock-world` active (it failed on the half-upgraded unit) |
| ZWO's daemons | `zwoair_updater`, `_guider`, `_imager`, `_file_server` running |
| `zwo-beeper.ko` | now on p6; ZWO's start path loads it (`zwo_beeper` loaded, nothing bound: no beeper node, as before) |
| Network | wlan0 on the home network, uap0 up (stock `bcmdhd` and firmware, as default) |
| Upgrade block | in the world, `/tmp/zwo/update` is an empty `tmpfs (ro,size=4k)`; `touch` there as root fails with "Read-only file system". On the host the directory is not mounted and root can write; the journal carries "ZWO upgrades are blocked while Freestar runs". |

Not exercised: ZWO's real updater against the block (v3.5.0 is the newest
release, so the app offers nothing), and what a newer release would do. The
only evidence that the updater unpacks first into `/tmp/zwo/update` is the
journal of the one upgrade observed (2026-12-06).

Found: "try 2". `os/dev/install-remote.sh` did not clear `p6:/freestar/tries`
(`freestar install` does), so 0.3.0 inherited the unconfirmed D attempt from the
earlier boot, and a third unconfirmed boot would have rolled back. Fixed with a
test (the dev installer removes `tries` after setting `current`).

Also: `previous` is None (no earlier release of this series is installed
besides `20261205-f299622`, which is on p6 but is not a recorded previous),
so `freestar rollback` has nothing to go back to.

State afterwards: Freestar 0.3.0 running for this boot only (not enabled); the
next power-up runs stock software on our kernel.


## The safety mechanisms on the unit (OBSERVED 2026-12-06)

Plan: `docs/superpowers/plans/2026-12-06-p3-on-unit-validation.md`. Owner
present. Two real builds, `0.3.0-3-g8e38b3e` (R1) and `0.3.0-4-g626bdcf` (R2),
packaged with the repo's release key (`freestar-release verify`: OK, both), the
zImage whose boot image is `9752a118…`, copied to the scope's `/tmp` and
installed with `freestar install`. Times are the unit's UTC log stamps.

| Mechanism | What was done | Observed |
|---|---|---|
| Install of a real package | `freestar install R1` over 0.3.0 | `INSTALL` 14:17:31, `INSTALLED` 14:17:52 (21 s); `previous 0.3.0` (the "None" display is fixed on this path); both roots had saved boot images |
| Confirm | armed boot into R1 | `FREESTAR R1 (try 1)` 14:22:55, `CONFIRMED` 14:23:16 (21 s); `pending no`, `tries 0` |
| 10-minute watchdog | R2 installed with `--no-reboot`; a drop-in in R2's own layer (`ExecStartPre=/bin/false` on `freestar-confirm.service`) so it cannot confirm; `enabled` set | boot 1 (`try 1`) 14:25:43; `UNCONFIRMED timeout … rebooting` 14:36:06 (10 min 23 s after boot); boot 2 (`try 2`) 14:36:12; timeout again 14:46:44 (10 min 32 s) |
| Automatic rollback | none: boot 3 | `tries 2` with `pending`: `ROLLBACK R2 -> R1` 14:46:58, p3 rewritten from `roots/R1.boot.img`, `FREESTAR R1 (try 1)` 14:47:00; `current R1`, `previous R2`, `pending no`, `tries 0`; p3 `9752a118…` before and after; R1 healthy (stock world active, imager running, no failed units) |
| Stock once | on confirmed R1, `tries` set to 2 (no `pending`), one armed boot | `FALLBACK confirmed release failing: R1 (stock this boot only)` 14:51:41, `STOCK (fallback)`; Raspbian, no `/run/freestar`, `tries` file gone, `current` unchanged |
| Freestar after it | armed again | `FREESTAR R1 (try 1)` 14:52:43; `tries 0`: the fallback did not switch Freestar off |
| Wi-Fi write-back | `wpa_cli -i wlan0 save_config` under R1 | `freestar-wpa-writeback.service` ran, exit 0. p5's file byte-identical to before (`f93efad1…`, one network); the host's run copy keeps a `mesh_fwding=` line that p5's does not get (the line stock's older wpa_supplicant rejected on 2026-12-05) |
| Wi-Fi on stock afterwards | unarmed reboot | stock up, wlan0 on the home network (192.168.11.124), uap0 up, imager running, p5 file still `f93efad1…` |

End state: stock is the default (no `enabled`); R1 current and confirmed, R2
previous (both roots and boot images on p6, 579 MB free, 88% used); p1 `2c766415…`,
p2 `0558d40d…`, p3 `9752a118…`, p4 `00e46300…`, all as in the baseline. The
temporary copy of the Wi-Fi file made for the test was removed from p5.

Not tested: write-back of a *new* network (it would change the owner's real
credentials); a power cut during the 10 minutes; `freestar install` while the
current release is unconfirmed (the README says it refuses).

Findings:
1. **`freestar install` reboots into an ordinary boot.** After the first
   install the unit came up on stock (no `boot-freestar`, no `enabled`), with
   `pending` set and `tries 0`; a second, armed boot started the release. Not a
   bug, but a trap: to boot a freshly installed release, arm one boot or set
   `enabled` first. `os/README.md` now says so.
2. **`install --no-reboot` still prints "rebooting into it".** The message is
   wrong when the flag is used; nothing reboots. Cosmetic, not fixed.
3. **Space.** The two releases plus their layers took p6 from 706 MB to 579 MB
   free. Each release's journal grows in its own layer with no size cap (no
   `SystemMaxUse`); noted, not changed.
4. **A monitor of mine waited for a second `CONFIRMED` line after the rollback.**
   There is none: rollback clears `pending` and `tries`, and a release that was
   already confirmed is not confirmed again.


## A public source for the same chip's firmware (READ 2026-12-06)

The owner pointed at LineageOS `android_hardware_amlogic_kernel-modules_dhd-driver`,
commit `b002bfa0` (2022-10-14, "wifi_bt: update firmware of AP6256", by a Khadas
developer). It changes the three AP6256 files for `bcm43456c5_ag`, our chip. The
files were fetched into a scratch folder and compared by hash and embedded
version string only (nothing committed, nothing read beyond that).

| File | In the commit | Unit's (manifest) | Same? |
|---|---|---|---|
| `BCM4345C5.hcd` (Bluetooth) | 59708 bytes, `75c05dee…` | 59708 bytes, `75c05dee…` | **byte-identical** |
| `fw_bcm43456c5_ag.bin` (Wi-Fi) | 611103 bytes, `06d3bebe…`, firmware **7.45.96.150** | 606190 bytes, `4e0d27ab…`, **7.45.96.125** (Jan 2022) | no: newer (the commit's parent holds 7.45.96.34) |
| `nvram_ap6256.txt` | 2732 bytes, `588430b4…` | 2874 bytes, `5296a5d7…` | no: a different board's tuning |

Reading (INFERRED where marked): the Bluetooth patch now has a public copy to
point at. The Wi-Fi firmware is a newer build for the same chip, not a drop-in
match for the unit's. The nvram is board-specific (power and antenna tuning for
the Khadas board) and must stay the unit's own. The repo has no `apsta` or
`p2p` variants, only the one `.bin`, and no licence file (the GitHub licence
field is empty), so redistribution rights are unresolved; the same holds for
the unit's own copy. Not tried on the unit: a different firmware changes the
radio that carries the owner's only way in, so a trial would be one armed
`try-open` boot with the unit's own copy as the way back, and only for a
reason (a known fault the newer build fixes; none is known).

Also seen: the same repo carries a `bcmdhd.101.10.361.x` tree, "wlan=r892223",
whose history begins at version 34 (2023-09-14). Stock's driver is `.29`; no
`.29` commit exists there, so it still has no public source (Task 10 pins `.28`).

## The updater daemon on the unit (OBSERVED 2026-12-06, owner present)

`freestar-updater` (daemons/updater, release `v0.3.1`) replaces `zwoair_updater` on TCP 4350/4361.
Package `freestar-0.3.1.iscope.sign` (117 MB) built from the tagged tree and verified (`OK 0.3.1`);
the image build is reproducible (two builds, one sha256).

| Test | Result |
|---|---|
| Install v0.3.1 the real way (`enabled` set, `freestar install PKG`) from `0.3.0-3` | `INSTALLED` 00:38:23Z, rebooted into Freestar, `CONFIRMED 0.3.1` 00:39:03Z (40 s after the install's reboot); `previous` `0.3.0-3-g8e38b3e`. The release carrying the daemon needs no `--check` on the old CLI: the gate runs inside `install`. |
| Bind-first | `ss -ltnp`: `freestar-updater` on `0.0.0.0:4350` and `4361`, started 19:38:49 local before the stock world's `4700` listener; `NRestarts=0`. |
| ZWO's side | no `zwoair_updater` process at 77 s after boot; the four other stock-world daemons stable (ages 1:04 to 1:17), busiest `zwoair_imager` about 2% CPU in a 10 s `top`. No retry loop observed (design open question 2: answered, none). Why ZWO's start path does not run it was not read (scripts are a researcher's job). |
| Passive greeting (our own port) | `{"Event":"Version","Timestamp":...,"name":"ASI AIR updater"}` |
| Dummy ZWO-format package (our bzip2 tar, no ZWO code), uploaded with `freestar-upload` | `Receive complete`, `Update fail a ZWO firmware package: refused on a Freestar scope ... (code 525)`, exit 1; `freestar status` and `~/freestar` identical before and after; staging empty. Repeated after the stall test: the same. |
| Wrong MD5 (2 MB random, MD5 of other bytes) | `Receive md5 verify_fail` at 0.2 s, `Update fail md5 verify_fail 525`; nothing installed, staging empty. |
| Stalled upload (50% sent, connection held open) | `Receive recv timeout` at 10.1 s, `Update fail recv timeout 204`; staging empty; a new upload worked at once. |
| Real upload of `0.3.2-test` (the same root re-signed, never tagged) | `Receive complete`, `Update working` `copy file`, `write disk`, `restart server`; client exit 0 after 152 s (117 MB, with heartbeats; the link outlasted the 15 s idle limit); scope back and `CONFIRMED 0.3.2-test` 00:54:03Z, 190 s after the upload began; `previous` `0.3.1`. |
| End state | `enabled` removed (stock is the default); `current` `0.3.2-test` confirmed, `previous` `0.3.1`; p3 read back `9752a118...` (the saved image's size from p3, hash matches the saved image). p1, p2, p4 untouched. The `0.3.2-test` root is the same bytes as `0.3.1`: it is a test label only. |

Not tested: whether the Seestar app offers an upgrade to a Freestar scope (design open question 4;
needs the app, which forces a firmware upgrade, so it is never a test step), the unit's firmware
number (a read of ZWO's port 4700, not done), and a client that insists on ZWO's signature trailer.

### An untagged development build, uploaded (OBSERVED 2026-12-07)

`0.3.1-2-ge3f5a2e` (clean HEAD, named by `git describe`, no tag; `OK` from `freestar-release verify`;
117 MB) uploaded with `freestar-upload` to the running `0.3.2-test`: `Receive complete`, `Update working`
`copy file`, `write disk`, `restart server`; client exit 0 after 152 s; `CONFIRMED` 01:14:44Z, back
182 s after the upload began; `previous` `0.3.2-test`. The new daemon (with the `--check` timeout and
the failed-reboot report) holds 4350/4361 (`NRestarts=0`) and the CLI offers `install --check`. p3 read back
`9752a118...`. `enabled` removed afterwards (stock is the default). A tag is not needed to install a build.

## The file server daemon on the unit (OBSERVED 2026-12-07)

`freestar-fileserver` (`daemons/fileserver`), image `0.3.1-12-g0054d0d` (clean tree, two builds
byte-identical for the earlier `0.3.1-9`; this one built once), installed on the S50, booted into
Freestar, and exercised from the host over the LAN. Plan: `docs/superpowers/plans/2026-12-07-fileserver-daemon-on-unit.md`.

**A defect found on the unit.** The first upload (`0.3.1-11-g857bfbb`, 117 MB) failed twice with
`Update fail the package check timed out (code 525)`. `freestar install --check` of that package takes
62.5 s on the unit (59 s CPU: signature and hash verification on the ARM core), over the updater's 60 s limit;
earlier packages had passed by a small margin. Nothing was installed, but each timed-out check left a ~108 MB
`check-*` directory on p6 (92% full); the two were removed by hand. Fixed: the daemon waits 180 s and the
upload client 240 s (test `test_the_package_check_gets_room_for_a_real_release_on_the_scope`). The running
updater had the old limit, so `0.3.1-12` was installed with `freestar install` over SSH; `previous` kept
`0.3.1-2-ge3f5a2e`. The stale `check-*` directories are still not cleaned by the daemon (deferred minor).

| Check | Result |
|---|---|
| Bind-first | `freestar-fileserver` active 22:10:52, the stock world 13 s later (again 22:17:17 and 22:17:29 after a reboot); `*:80` is ours. |
| Privileges | runs as `pi`; `CapEff` `0x400` (`CAP_NET_BIND_SERVICE` only); `NoNewPrivs 1`; 2 threads, RSS 1.7 MB idle. |
| ZWO's side (design question 2) | `zwoair_file_server` is not running in the stock world and does not retry: CPU 93% idle, no loop. (Guider and imager run normally.) |
| `/boot/Image` read-only (question 3) | in the service's mount namespace `touch /boot/Image/.x` fails `Read-only file system`; from the host view the same touch works (control, removed). |
| Downloads | the album's mp4 (1,001,922 B), its thumbnail and a 4 KB file: sha256 identical to the unit's copies. Headers `application/octet-stream`, `Accept-Ranges: bytes`, unquoted ETag (path, size, mtime seconds). |
| Range / If-Range | `bytes=100-199` gives 206 with the right bytes; `bytes=99999999999-` 416 with `bytes */1001922`; If-Range with the ETag 206, with a wrong value 200 and the whole file. |
| Errors | missing file 404 `File not found`; a directory and `/` 404; five traversal forms (`/../`, `%2e%2e`, `..%2f`, `%00`, `/MyWorks/../../`) all 403 `Access forbidden`. |
| Rate limit | file `65536`: 1 MB at 65,421 B/s (15.3 s); file removed: 4.3 MB/s. |
| Concurrency | 20 parallel downloads: 20 x 200. |
| Uploads | PUT and POST (`file` field) 200; read back identical; the files exist only under `/tmp/zwo/Image`; PUT outside `/ai_process` 404; `/ai_process/../` 403; POST without a multipart file 400. |
| Caps | 70 MB PUT 413 (answered before the body, `Expect: 100-continue`); two 60 MB 200; a third 413; no `.upload-*` left; RAM used matched the stored files. |
| Reboot | `/tmp/zwo/Image` empty after it; port 80 ours before the stock world. |
| The owner's images | the `/boot/Image` listing hash (105 files, sizes and mtimes) `e8952ccb…` identical before and after. |
| SMB | the `EMMC Images` share lists and mounts read-only as guest; `MyWorks`, 103 files. |
| End state | p3 `9752a118…`; `enabled` removed (stock default); `0.3.1-12-g0054d0d` current, `0.3.1-2-ge3f5a2e` previous. |

Not tested: `GET /ai_process/upload.txt` with a real file (it needs a file written to the owner's p8;
the no-file case is 404); restarting the daemon while the stock world runs and watching who gets port 80;
the 5 s idle close with `nc`. The image store holds one album entry, so downloads were 1 MB, not tens of MB.

## Port-carving probe (OBSERVED 2026-12-07)

Question: does the stock guider or imager survive Freestar holding one of its ports first? Plan:
`docs/superpowers/plans/2026-12-07-port-carving-probe.md`. Freestar `0.3.1-12-g0054d0d`, booted into Freestar,
the stock world stopped, a throwaway holder (`os/dev/port-holder.py`: binds, logs, closes any connection,
answers nothing) started, the world started again. Owners checked with `ss -p` each time (an early
`SO_REUSEADDR` worry for UDP was settled that way: only the holder owned 4720).

| Held first | Stock result | Evidence |
|---|---|---|
| nothing (control) | all ports up within ~10 s | PIDs stable at 60 s; 4400 imager-guider link up |
| UDP 4720 (imager discovery) | **carries on** | imager alive, same PID at 130 s; 4700/4701/4800/4801 up; 4400 link up; nothing touched the holder |
| TCP 4030 + 4040 (guider serial bridge) | **carries on** | guider same PID at 60 s; 4400 and 4500 up; link up; no loop |
| TCP 4801 (imager file methods) | **carries on** | imager same PID at 60 s; other ports up; link up |
| TCP 4700 (imager control; negative control) | **restart loop, degraded** | imager PIDs 2295, 1561, 2038 over 2 min, ~100% CPU; 4701/4800/4801/4720 never up; 4400 link never made |

Reading: the imager and guider tolerate losing UDP 4720, TCP 4801 and TCP 4030/4040, so single-port daemons
for those are possible. They do **not** tolerate losing 4700, and the loop burns a core. "Carries on" means the
process stays up and its other ports and the guider link stay up for 1 to 2 minutes; it does not show that
every feature of that process still works without the port. The guider's mount control without its serial bridge
was not exercised (nothing was sent to any ZWO port). Ports 4400, 4500, 4701 and 4800 were not held.
End state: world restarted normally, every port ZWO's, holders and `/tmp` probe files removed, p3 `9752a118…`,
`enabled` unset (stock default); the unit is still in the Freestar boot it was armed for.

## The discovery daemon on the unit (OBSERVED 2026-12-07, owner present for the app steps)

Plan: `docs/superpowers/plans/2026-12-07-discovery-daemon-on-unit.md`. Freestar `0.3.1-32-g9e40a17`
(a package built from the commit after the code; the root image is the code of `aee575e`), armed with
`enabled` for the install, removed afterwards. Replies stayed in the scratch area and were deleted.

- **Bind-first.** `freestar-discovery` (user `pi`, no capabilities, NoNewPrivs) owned UDP 4720 while the stock
  imager ran with 4700 and 4400 up. The journal had no `omitting` or panic lines, so `pi` could read every source.
- **Parity.** Against the stock reply (taken first, on stock): every field present and equal and the same key
  order, except `password`, which we omit by design (296 bytes against 344). The reply was identical with the
  stock world stopped.
- **`tcp_client_num`.** 0, 1, 1, 0 as connections came and went; two connections from one host count once.
  Two distinct hosts were **not** tried (one client host only).
- **Hostile datagrams.** No terminator, unknown method, different-case method, junk, an 8 KB datagram, an
  empty batch and a 4-byte line got silence. No `id` got code 200, a non-string method got code 100. Fifty scans
  in one datagram got 8 replies. Same PID throughout, no panics, a valid scan still answered.
- **Restarts.** A service restart answered within seconds on a new PID. A second hand-started instance kept
  retrying and never shared the port; the service stayed active.
- **Phone app under Freestar (owner).** The scope was listed and connecting worked. No "not activated" or lock
  prompt appeared. No firmware update was accepted. Not checked: the app's display of the model name.
- **Connection lock on stock (owner).** The app calls it **Device Lock** (Me page, Assistive Features). Off at
  the start: no `connect_lock` element, reply `connect_lock` false. On: `connect_lock` holds `is_enable`
  (`true`) and `password` (stored as plain text, not a hash), and the stock reply carried `connect_lock` true
  and a `password` equal to the MD5 of the stored password, which is what the daemon sends. Off again: both
  elements stay, `is_enable` is `false`, the password stays stored, and the stock reply still carries a
  `password` (our daemon omits it, the recorded deviation).
- **Not observed.** The lock enabled with *no* stored password: the app wrote both elements together, so the
  daemon's "enabled without a password omits both" rule is covered by host tests only. The daemon's reply with
  the lock on was not compared on the unit (the lock was on only during the stock boot).
- **End state.** `enabled` removed, the scope on the stock boot (root on p6, no `freestar-discovery`), p3
  `9752a118…`, scratch `.raw` files deleted. The settings file keeps the lock element with `is_enable` false.

## Image-filer daemon: host build checks (2026-12-07)

Host only; nothing was run on the unit. The on-unit steps are in
`docs/superpowers/plans/2026-12-07-image-filer-daemon-on-unit.md`.

- **Reproducible.** `os/check-reproducible.sh` built the root image twice with the daemon in it: the two SHA-256
  values are equal.
- **In the root image** (`unsquashfs` in `debian:trixie-slim`): `/usr/lib/freestar/freestar-image-filer` is mode
  0755 and a 32-bit ARM ELF; the unit is enabled; `/etc/group` has `systemd-journal`; `dhcpcd.service` and
  `dnsmasq.service` exist under `/usr/lib/systemd/system`. So the unit's `SupplementaryGroups=systemd-journal` can
  resolve and the log bundle's journal sources name real units.
- **Tests.** Crate: 83 library tests, 11 loopback tests and a 1 500-stream fuzz test pass. The repository suite:
  719 passed (`cd tools && uv run pytest -q`).
- **Test-suite note.** An earlier test in the suite (`test_conformance_conf.py`) leaves SIGTERM ignored in the
  pytest process, and a child inherits that; the new black-box tests reset it in the child and fall back to kill.
- **Linux-only test.** The `/proc/self/fd` re-check after open in `Store::open_range` cannot run on a Mac. In a
  `rust:1.94-slim` container the crate's 84 library tests pass, including
  `open_range_refuses_a_path_outside_the_store_even_if_resolve_was_skipped`. Not mutation-checked: removing the
  re-check was not tried against that test.

### Re-check after the stretch, orientation and demosaic changes (2026-12-07)

Host only. After commits `9a6254c` (FITS rows keep file order), `0b91b7c` (stretch fitted to ZWO's JPEGs),
`df34c88` (Bayer demosaic) and `0815daa` (per-plane stretch), at `0c7f3f1`:

- **Reproducible again.** `os/check-reproducible.sh out/p2` built the root image twice: both gave sha256
  `1a89deb3336532cb477b9da1744c915c95f958c7774ae0997361f53099b731ec` (110,534,656 bytes).
- **In the image:** `/usr/lib/freestar/freestar-image-filer` is 0755, 527,456 bytes, a 32-bit ARM ELF; the unit is enabled.
- **Tests.** Crate: 93 library tests, 11 loopback tests and the 1 500-stream fuzz test pass; clippy is clean.
  Repository suite: 719 passed.
- **Mutation check, Linux.** With the `/proc/self/fd` re-check disabled in a copy of the crate,
  `open_range_refuses_a_path_outside_the_store_even_if_resolve_was_skipped` fails in `rust:1.94-slim`.

## The image-filer daemon on the unit (OBSERVED 2026-12-07)

Plan: `docs/superpowers/plans/2026-12-07-image-filer-daemon-on-unit.md`. Owner present. Three releases were
installed with `freestar-upload` under Freestar: `0.3.1-53-g8ccdb80`, `0.3.1-54-gb6b7df7`, `0.3.1-55-g3c63a9d`
(each confirmed 28 to 29 s after the install began; p3 read `9752a118…` before and after). Results below are from
`0.3.1-55`, unless a release is named. Names and booleans only.

- **Task 0 / C, bind-first.** `zwoair_imager` owned 4700 and 4801 on the stock boot. Under Freestar,
  `freestar-image-filer` (user `pi`) owns 4801 and `zwoair_imager` still owns 4700 (same PID throughout). The daemon
  has `CapEff` and `CapPrm` all zero, `NoNewPrivs: 1`, and `systemd-journal` in its supplementary groups. The kernel,
  `dhcpcd` and `dnsmasq` journals were readable by the daemon (non-empty `dmesg.txt`, `dhcpcd.txt`, `dnsmasq.txt` in the
  bundle). The plan's "as `pi`, `journalctl -k` prints a line" does not apply: the `pi` login session is not in
  `systemd-journal` (only the service is) and is refused; the daemon is what matters.
- **Task D, parity.** The stock reference suite (42 requests) gave the recorded stock replies row for row: texts,
  imgType/dataType, lengths, `T` (11 013 bytes, `4caf9192…`) for the four name forms and the folder, offsets
  (10 913 bytes `dc1661c4…`; length 0 past the end), `unknown mothod` for the 4800-only methods. The `.mp4` read whole
  and by offset (0, 1 000, 500 000, last byte, end, past end) was byte-equal to the file; `get_fits_file` raw and ZIP
  (one entry named the base name) inflated equal. A folder name and a name outside the store: `file not exist`.
  The same 42 rows with `freestar-stock-world` stopped: identical.
- **Task E, real FITS.** Owner-supplied: a stacked M 101 frame (12 450 240 bytes, 3 planes) and a raw Bayer Cygnus
  sub (4 152 960 bytes), copied to `MyWorks/Scratch/`. Each converted to a 1080 x 1920 JPEG (valid markers, imgType
  4) in 5.6 s and 6.2 s; peak `VmHWM` 44 700 kB. Each wrote exactly one `_thn.jpg` (144 x 256, owned by `pi`), a second
  request left the mtime unchanged, and no dot files remained. `{"thumbnails":"never"}` wrote none, `"write"` wrote one.
  The ZIP of each FITS inflated to the SHA-256 of the original. The owner's view of the app (below): photos and
  thumbnails look right; the pictures were right way up and neutral in colour.
- **Task F, log bundles.** Entries: `dmesg.txt`, `dhcpcd.txt`, `dnsmasq.txt`, `log_guider.txt`, `log_httpserver.txt`,
  `log_imager.txt`, `log_updater.txt` (no Wi-Fi, hostapd, `dump/`, `svr_log_bk/` or `/home/pi`). **Finding:** on
  `0.3.1-53` the stock `log_imager.txt` held the licence serial, `auth_code`, `digest` and `sign` (13 occurrences in
  three files: the `ParsePlusLicense` line and the check's `openssl` shell lines). The owner chose to redact. `-54`
  redacted only the licence line and missed the shell lines (found by scanning); `-55` redacts by line shape and by
  learned value: none of the values remain in any entry. The SSID is still present in `dmesg.txt`, `dhcpcd.txt` and
  `log_imager.txt` (owner agreed: the kernel and `dhcpcd` logs carry it). `get_user_log`: `open file failed` with no
  `log` folder; with `log/Autorun_Log_test.txt` a ZIP holding exactly that entry (created and removed with permission).
- **Task G.** Junk line, 5-byte line and invalid UTF-8 got `can't parse`; a 1 MB line, 100 000 `[` and a silent
  connection got no reply; a valid request worked after each, the PID was unchanged and the journal had no panic.
  Idle close from the Mac at 16.3 s; a loopback connection was not closed after 22 s. With 17 connections held, the
  daemon admitted 16 (one slot was already held by a LAN device) and closed the rest; releasing one let a new one in.
  `systemctl restart`: answering again in 0.9 s, `READY` after the bind, `NRestarts=0`. A second instance by hand did
  not exit, did not take the port (4801 stayed with the service) and our answers were unaffected.
- **Task H, the phone app (owner).** The album showed the Lunar thumbnail and the Scratch files' thumbnails and
  photos; the Lunar video played black. The video file is itself near-black (mean luma about 23.5 of 255 in every
  sampled frame of 114) and was served byte for byte, so this is the file. **Not exercised:** the log upload (the
  owner could not find the option in the app). No firmware update was offered or accepted.
- **Task I.** `MyWorks/Scratch/`, its thumbnails, `log/` and `image-filer.json` were removed; the store holds only
  the Lunar entry (its `_thn.jpg` still `4caf9192…`) and the macOS metadata files that were already there (2019, 2024).
- **Corrections to the plan.** `systemctl start --no-block freestar-stock-world` needs `sudo`. A first Task E run
  was spoiled by a bug in my client script, and the thumbnails were deleted and the run repeated.
- **Own slips, recorded.**
  1. While locating the leftover licence lines I printed a few log lines unmasked in the session output (the Wi-Fi
     network name and three device MAC addresses). None of that was written to a file.
  2. **The real licence values were committed.** I copied the serial, the `auth_code`, the digest and the first
     characters of the `sign` string from that output into the redaction tests (`daemons/image-filer/src/logs_tests.rs`)
     in commits `b6b7df7` and `3c63a9d`, pushed to `bguthro/freestar` (private). An advisor review caught it. The
     fixtures now use fabricated values of the same shape; the values remain in those two commits until history is
     rewritten, which is the owner's decision.
  The earlier line "nothing was saved or committed" was wrong for the second item.

### Final review of the image-filer daemon, and what it changed (2026-12-07)

An advisor review of the whole run, after the on-unit tasks, found three things; each was checked.

- **Real licence values were in a test file** (see the slips above). Fixed in `665c0d0`; history rewrite is the owner's call.
- **The Task F scan was weaker than it said.** It looked for the station's Wi-Fi password only (none was parsed, so
  it proved nothing). Rescanned against the live configs under `/run/freestar/` (station `psk`, access point
  `wpa_passphrase`): the access point's passphrase was in `log_imager.txt` and a rotated copy (as a `key=` line of a
  config dump), with four JSON `"password"` entries and a `key_envelope` object. Fixed in `bd2862d`, shipped as
  `0.3.1-59-gbd2862d` (confirmed 2026-12-08T02:48Z, p3 `9752a118…`): the live bundle (7 entries) holds no licence
  value and no passphrase value, and 36 redaction markers. Against the live stock logs on the Mac: licence 15 and
  passphrase 2 occurrences before, 0 and 0 after, line count unchanged. The SSID stays (owner's decision).
- **A panic in any thread was invisible to the tests.** Release builds use `panic = "abort"`, so a panic in a
  connection thread would end the daemon. The fuzz test now counts panics in every thread and asserts none
  (`ba65cbf`). Degenerate AVI sizes (the header values are `i64`, so `abs()` cannot overflow) and extreme thumbnail
  aspect ratios (2000 x 1, 1 x 2000, 4000 x 3) were probed: they already behaved, and are pinned.
- **Deferred minors, then fixed (host-checked 2026-12-07; installed as `0.3.1-62-gbdf0cce`, confirmed 2026-12-08T03:11Z, p3 `9752a118…`):**
  - `file_reply` now takes its first byte from the open file's `stream_position`, not `len - remaining`.
  - `get_server_log` and `get_user_log` take the conversion lock (test: both wait while a conversion holds it).
  - Thumbnails are 264 px on the long edge with the short edge cut, not rounded: 148 x 264 for a 1080 x 1920 frame,
    as 191 of 192 of ZWO's own thumbnails on the card are.
  - `notify_ready()` is one copy in `daemons/sdnotify` (crate `freestar-sdnotify`, path dependency, no outside
    code), used by the updater, file server, discovery and image-filer daemons.
  - FITS conversion reads through `fits::read_from`: it reads the header blocks and exactly the data the header
    describes. A file with a bad header, or a header promising more than the file holds, is refused after one block
    (before: after reading up to 128 MiB). A valid file still holds its data and the float image in memory: row-by-row
    conversion is not done, and is the thing to revisit with the 4700 imager daemon.
  - On the unit: all four daemons active after the install (the image-filer is `Type=notify`, so the shared `ready()`
    ran), `test_connection` and `get_server_log` answer. Not exercised on the unit: a FITS conversion and the 264 px
    thumbnail (no FITS files are on it now; the host tests cover them). The package is named 62 because the version
    is read from git when packaging; the rootfs inside is the 61 / `5f9c221` build, with the same code.
  - Not closed: the 60 s write timeout and the loopback idle exemption have not been compared with the stock daemon.
    That needs a stalled reader against stock 4801, which only a stock boot has.
