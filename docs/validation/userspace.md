# Freestar userspace on the S50

Validation record for the Freestar root (design:
`docs/superpowers/specs/2026-12-04-userspace-os-design.md`; plan:
`docs/superpowers/plans/2026-12-04-freestar-p2-first-boot.md`). Labels follow
[the driver-spec convention](../specs/drivers/README.md).

## 2026-12-04: first boots (P2, Task 5)

**Unit:** the owner's S50, stock firmware 7.75 (app 3.2.0), with the owner
present for every step. **Development layout:** stock p6 untouched, apart
from a new folder, `p6:/freestar/` (`os/README.md`).

### What was flashed and installed

| item | sha256 | notes |
|---|---|---|
| `boot.img` → p3 | `bed45c848092b4d5bb010033bdf46ce02b93b71b7030d223276ca2a8af5f3c50` | Stock `boot.img` with only the kernel replaced: our zImage (built `#13`, with the initramfs embedded). `fdt` and `resource` are byte-identical to stock. Read back on the scope: OK. |
| `p6:/freestar/roots/p2-20261204-5050821.sqfs` | `939c6358cb0ea5f4131cf5adceac60110a99fb648fd852e75e0edd7e012e71bf` | Debian 13 armhf, 101,638,144 bytes, built from commit `5050821`. Two builds from one commit give the same bytes. Checked on the scope before use. |

Before the flash, p3 read back as stock (`b61262ba…`). The stock `boot` is
staged for restore: a bundle (`<bundle>` below), extracted from
the NAS copy, with a `freestar-restore --dry-run` OK.

### Unarmed boot: stock with our kernel (OBSERVED)

With no flag, the initramfs mounts p6 read-only and hands over to stock's
`/sbin/init`, as the kernel itself would.

- **The kernel is ours:** `Linux version 4.19.111 (freestar@build) … #13 SMP
  PREEMPT Fri Dec 4 23:38:24 UTC 2026`. Uptime was 0 minutes when checked.
- **Root:** Debian 10.7, mounted read-only (`ro,relatime`), as on stock.
- **Modules:** 25 loaded, the **same set by name** as stock at rest
  (`docs/research/stock-host-contract.md` §3), with no `Unknown symbol`,
  `Invalid module format` or `disagrees` messages.
- **Daemons:** `zwoair_imager`, `zwoair_guider`, `zwoair_updater`,
  `zwoair_file_server` and `air_ble` are running.
- **Devices and network:** Wi-Fi is up. `/dev/eaf-misc`, `/dev/pwm-gpio-misc`,
  `/dev/pwrled-misc` and `/dev/galcore` are present.
- **p5:** mounted read-write by stock, with its contents intact. The
  initramfs only reads p5 on an unarmed boot, so it writes no log.

### Armed boot: Freestar (OBSERVED)

Armed with `touch ~/freestar/boot-freestar`, then rebooted. **Pass.**

| check | result |
|---|---|
| SSH | back within 25 s of the reboot command, with stock's host key (no client warning) |
| `/etc/debian_version` | `13.8` |
| `/etc/freestar-version` | `p2-20261204-5050821` |
| `uname -r` | `4.19.111` |
| `systemctl is-system-running` | `running`, with **no failed units**; userspace was up in 7.8 s (`systemd-analyze`: 1.3 s kernel + 7.8 s userspace) |
| clock | NTP-synchronized (`systemd-timesyncd`); `date -d @2000000000` and `date -d @4102444800` (2100) work |
| `/` | overlay: the squashfs below, `p6:/freestar/overlay/upper` above |
| `/run/freestar/stock-p6` | ext4, **`ro`** |
| `/run/freestar/system` | ext4, `rw` (`p6:/freestar`) |
| `/home/pi` (p5) | `rw,noatime`, as stock |
| `/boot/Image` (p8) | exFAT, `uid=1000,gid=1000,fmask=0022,dmask=0022,iocharset=utf8`, as stock |
| hostname | `SeeStar` (taken from stock) |
| network | `wlan0` on the same address as stock (DHCP); `uap0` at `10.0.0.1/24`; the host's `wpa_supplicant` runs with stock's command line |
| services | `ssh`, `avahi-daemon`, `dhcpcd`, `dnsmasq`, `smbd`, `nmbd` and `systemd-timesyncd` are active. `hostapd` is inactive, waiting for ZWO's `asiair.sh` as on stock. |
| modules | `bcmdhd` (the unit's own, from stock p6), `exfat`, `eaf`, `pwm_gpio`, `pwrled_gpio`. `imx462`, `video_rkcif` and `ak09915` stay unloaded, as intended (blacklisted from autoload until the late camera unit) |
| `boot.log` | `FREESTAR p2-20261204-5050821`, and the flag is gone (one-shot) |

**Correction (2026-12-05):** the module set on this boot wasn't the result
of the blacklist. The build had installed the kernel's module tree at
`/usr/lib/modules/kernel/` instead of `/usr/lib/modules/4.19.111/kernel/`,
so `depmod` indexed only `updates/` (our open drivers). No in-tree module
could load. This was fixed in `dc1589b`, and the build now fails if `depmod`
misses the kernel tree. The `Failed to find module` warnings below have the
same cause.

**Warnings in the journal, none blocking:**
- systemd says the kernel is older than its 5.4 baseline (expected);
- `autofs4` is missing;
- no BPF/cgroup firewall;
- no UTS namespaces;
- device ACLs are unsupported (`TMPFS_POSIX_ACL` is off);
- `i2c-dev` isn't a module. It's built in: `/dev/i2c-*` exist.

**Limit: dates after 2038 in the kernel.** `touch -d 2040-01-01` fails with
`Value too large for defined data type`. 32-bit ARM gained 64-bit time
syscalls in Linux 5.1, so a 4.19 kernel can't store times after 2038. Only
userspace is 2038-safe (DOC: kernel history; OBSERVED here).

### Back to stock (OBSERVED)

An unarmed reboot gave Debian 10.7 with the root read-only and the daemons
running. The kernel logged `EXT4-fs (mmcblk0p6): recovery required on
readonly filesystem … recovery complete`.

**Why:** Freestar's read-write mount of p6 sits in the initramfs's mount
tree, which systemd can't see, so p6 is never unmounted cleanly at shutdown.
The data is synced, and the journal replays on the next mount.

**Fix:** a shutdown step (systemd's `/run/initramfs` shutdown pivot, or a
unit that remounts p6 read-only once the overlay is gone). That belongs to
P3's boot work.

### Recovery, staged and not needed

- **Over SSH:** `freestar-restore --bundle <bundle>
  --targets boot --via ssh --host seestar.local --user pi`, or
  `os/dev/install-dev.sh seestar.local - --flash-boot out/stock/boot.img`.
- **Over USB** (Maskrom): `freestar-restore --bundle <bundle>
  --targets boot --via usb --offline --loader
  <loader>/rv1126_loader_v1.16.111.bin`.

**State left on the unit:** p3 holds our `boot.img`, which boots stock
unless armed. `p6:/freestar/` holds the root image.

## 2026-12-05: incident, stock's Wi-Fi settings rewritten by a Freestar boot

**What happened (OBSERVED).** Armed boot #3 (Task 7, root `f423996`) ran
ZWO's daemons inside Freestar. ZWO's `network.sh` ran `wpa_cli save`, and
the save went to the **host's** `wpa_supplicant` (Debian 13). That process
was running on stock's own file, `/home/pi/wpa_supplicant.conf` (p5). It
rewrote the file with one new line in the network block, `mesh_fwding=1`.
Stock's older `wpa_supplicant` rejects that line. After the reboot, stock
couldn't join the home network: `wlan0` had only a `169.254.x` address, and
the app's station switch kept turning itself off. The AP still worked.

**Recovery.** No app setup, no firmware change:
1. A computer joined the scope's AP and used SSH at `10.0.0.1`.
2. The file was restored from the p5 backup, and its sha256 checked on the
   scope.
3. The scope was rebooted.
4. Stock rejoined the network at its usual address. The damaged copy is
   kept on p5 as `/home/pi/freestar/wpa_supplicant.conf.freestar-broken`.

**Fix.** The host's `wpa_supplicant` now runs from
`/run/freestar/wpa_supplicant.conf`, a copy made once per boot
(`wpa-conf.sh`). Saves made under Freestar last until the next reboot and
never reach p5. A test holds the general rule: no host daemon runs on a p5
file, only on copies. Host daemons are newer than stock's, so anything they
write might not be readable by stock. Writing saves back to p5 in a form
stock can read is P3 work.

## 2026-12-05: ZWO's daemons on the Freestar root (P2, Task 7)

**Unit and conditions:** the owner's S50, firmware 7.75, with the owner
present. There were four armed boots (#2–#5; the cap was five), each
followed by an unarmed reboot to stock. There was no slew and no exposure.
The phone app was not used in this run (at the time Freestar did not yet block ZWO upgrades).

### Boots

| boot | root | result | found → fixed in |
|---|---|---|---|
| #2 | `1344447` | Stable: SSH, Wi-Fi, camera modules up. The camera unit and the stock world **failed**. | The kernel's module tree was installed at `/usr/lib/modules/kernel` (cp into a missing directory), so `depmod` saw only `updates/` → `install_modules` and a `depmod` check, `dc1589b`. The world's `/run` bind joined the host's shared peer group, and its tmpfs at `$W/run/freestar` hid the host's `/run/freestar` → binds made slaves and the world's root private, with a Docker propagation test, `dc1589b`. |
| #3 | `f423996` | ZWO's daemons all up; `galcore` loaded; the imager listening on 4700/4800. **No AP.** | Stock's `systemctl` (241) ignores requests in a chroot → `SYSTEMD_IGNORE_CHROOT=1`, kept across `sudo`, `1a69c82`. Debian 13's `hostapd` unit requires `/etc/hostapd/hostapd.conf`, and rejects stock's lowercase `country_code` → a drop-in plus a normalized copy, `1a69c82`. **Incident:** see the section above (`60cc769`). |
| #4 | `60cc769` | AP up on its own; the p5 Wi-Fi file untouched; stock rejoined the network afterwards. `get_device_state`'s `station` block was **empty**. | The host's `netdev` was gid 102 and stock's 109, so `pi` was refused `wpa_supplicant`'s socket. `input`, `gpio`, `i2c` and `spi` differed too → stock's gids reserved before systemd installs, and checked after, `d3c7869`. |
| #5 | `d3c7869` | **Pass.** | none |

### Boot #5 (OBSERVED), the end state of P2

- **systemd:** `running`, with no failed units.
- **ZWO's daemons**, running unchanged in the stock world:
  - `zwoair_updater`, `zwoair_daemon.sh`, `zwoair_guider`, `zwoair_imager`, `zwoair_file_server`;
  - `bsa_server` and `air_ble`;
  - `galcore`, loaded by `S60NPU_init`.
- **Network:**
  - `hostapd` brings up the AP (`S50_…`, 5 GHz) without help.
  - `wlan0` is on the home network.
  - From inside the world, `wpa_cli` run as `pi` reaches the host's `wpa_supplicant`.
- **The world's boundary:**
  - The OTP file inside the world reads 0 bytes (`/dev/null`).
  - The world's `/dev` has no `mmcblk*` or `loop*` nodes.
  - The host's `/run/freestar` stays visible.
  - `/home/pi/wpa_supplicant.conf` is unchanged (same sha256 before and after).
- **Camera:** stock's MIPI PHY, ISP, IMU and compass, plus our open `imx462` and `video_rkcif`, all loaded after the network. `media-ctl -p` shows `imx462` on the CIF and the full `rkisp` chain (`/dev/media0`–`2`).
- **`get_device_state` (`seestar_alp`), compared with stock on the same day:** every field matches except live readings (tilt, compass, temperature, signal level). That includes `device`, `setting`, `camera`, `focuser`, `ap`, `station`, `storage` and `mount`. Stock itself reports `charger_status` empty and `battery_temp` as `-2147483648`.

### Not working, or not done (P2)

- **USB export of p8** (USB-C mass storage). On boot #3 the imager's
  `insmod g_mass_storage file=/dev/mmcblk0p8` failed with `-2`, because the
  world's `/dev` had no `mmcblk0p8`. The owner decided it should work as on
  stock (2026-12-05). Since `36a2de4`, the world's `/dev` gets
  exactly one block node: the partition named `seestar` (p8, found by
  `PARTNAME`).

## 2026-12-05: image access, the USB-C export and the NPU device (boot #6)

**Freestar** (root `36a2de4`, boot image `71c1b22c…`, owner present, OBSERVED):
- **The world's `/dev`:** it gets `mmcblk0p8` and no other eMMC or loop
  node. `galcore` is present too (review fix I3).
- **The export:** the imager's `insmod g_mass_storage` succeeds
  (`g_mass_storage ready`).
- **The SMB share `EMMC Images`:** a Mac lists it as guest, mounts it, and
  downloads `MyWorks/…/…_thn.jpg` byte-identical to the scope's copy.
  This is the route `seestar_alp` uses to fetch images.
- **systemd:** `running`, with no failed units.

**USB-C to a Mac works, on Freestar as on stock.**
- **The first attempts failed, and not because of Freestar.** The cable
  was the owner's usual one. The controller saw the Mac as a plain port
  (`USB_SDP_CHARGER`), logged 36 `device reset`s and stayed in `default` at
  full speed. That was identical in three configurations: Freestar, stock's
  software on our kernel, and stock's own kernel.
- **After a replug, stock worked:** the controller saw `USB_CDP_CHARGER`,
  reached `configured` at high speed (`Linux File-Backed Storage`), and the
  Mac mounted the drive `Seestar` (exFAT, 54.4 GB).
- **Freestar, armed with the cable left untouched:** `configured` at high
  speed, and the Mac mounted `Seestar` with `MyWorks` visible. The drive was
  ejected from the Mac before every reboot.
- **Conclusion:** the export depends on the connection (port or seating),
  not on Freestar.

**End state:** stock p3 restored (`b61262ba…`, read back), the stock kernel
running, the home network joined, and `/home/pi/wpa_supplicant.conf`
unchanged (`f93efad1…`).
- **Wi-Fi changes made under Freestar** last until reboot (`wpa-conf.sh`).
  Writing them back in a form stock can read is P3 work.
- **p6 isn't unmounted cleanly** at Freestar shutdown, so stock replays p6's
  ext4 journal at its next boot (Task 5). This is P3 work.
- **No update guard.** A firmware update accepted while Freestar runs would
  persist only partly: p5 would be updated, p6 and p3 would not. See the
  warning in `os/README.md`. Refusing updates under Freestar is P3 work.
- **App parity wasn't tested.** Opening the app starts a firmware upgrade.
  `get_device_state` was the check instead.
- **Our `ak09915`** has never run on the unit. It isn't used in P2.

### End state

- **p3:** stock's `boot.img` restored, read back by sha256 (`b61262ba…`).
  The unit booted stock's kernel (`jerry@ubuntu`), joined the home network,
  and ran the imager.
- **`p6:/freestar/`:** still holds the roots, which are unused under stock.
