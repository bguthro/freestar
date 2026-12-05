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
staged for restore: a bundle at `~/freestar-recovery/backup`, extracted from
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

- **Over SSH:** `freestar-restore --bundle ~/freestar-recovery/backup
  --targets boot --via ssh --host seestar.local --user pi`, or
  `os/dev/install-dev.sh seestar.local - --flash-boot out/stock/boot.img`.
- **Over USB** (Maskrom): `freestar-restore --bundle ~/freestar-recovery/backup
  --targets boot --via usb --offline --loader
  ~/seestar-loader/rv1126_loader_v1.16.111.bin`.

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
