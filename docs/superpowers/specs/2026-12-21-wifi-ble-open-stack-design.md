---
title: "CLEAN: Open replacement for the S50's stock Wi-Fi and Bluetooth handling (stage 6 design proposal, rev 2)"
date: 2026-12-21
status: DESIGN ONLY. Nothing in this document has been run on a unit.
---

# CLEAN: Open replacement for the S50's stock Wi-Fi and Bluetooth handling (stage 6 design proposal, rev 2)

_Proposed for Freestar stage 6 (radio). Contributed from a second S50 (stock
fw 4.27, rooted, not running Freestar). Rev 2 answers the review on PR 6 and
takes the owner's answers to the rev 1 questions (section 10)._

> **CLEAN** — clean-room compliant, handoff-ready. Provenance: (1) the
> Freestar note `docs/research/stock-host-contract.md` (commit 937d7ca),
> plus Freestar's own Wi-Fi overlay files, `stock-world.sh` and kernel
> config; (2) live, read-only observations of a second owner's unit
> (fw 4.27): BLE GATT enumeration from an external central (section 2.2),
> a `strings`-level name listing of `air_ble` (no disassembly), and Wi-Fi,
> hotspot and USB behaviour seen while operating that unit; (3) public
> documentation for BlueZ, wpa_supplicant, hostapd, dnsmasq, systemd and
> the Improv Wi-Fi standard. No disassembly, decompile, APK analysis or
> ZWO binary internals were used. Anything that would need them is listed
> in section 6 and excluded. On reading ZWO's shell start-up scripts, see
> the note at the top of section 2.

**Design only.** Every on-scope step in section 8 needs the owner's
explicit OK first, including stopping processes. No firmware is changed, no
ZWO file is edited, no log is cleared.

---

## What changed in rev 2

| Review point | Where it is answered |
|---|---|
| USB safety line does not exist under a Freestar boot | 3 (goal 2), 4.6, 8 (stage U, Freestar rule) |
| "Reboot = stock" false; off switch not designed | 4.5 (flag files on the images partition, one-boot try), 8, 9 |
| Compat ignores the app's hotspot/band changes; which unit runs hostapd | 4.1 (`hostapd.service` + drop-in only; config from `wlan0.conf` in compat) |
| Watchdog misses real outages; does `off` override it | 4.1 (watchdog tests) |
| No access control on the network-control front | 4.1 (Unix socket only, root/`netdev`; web page read-only) |
| BSA not kept off the UART; `rc-local` ordering useless under Freestar | 5 (Freestar: withhold `ttyS0`; stock boot: stop-after-start guard + failing check) |
| Full-open leaves `bridgeAP` running; block list depends on rule order | 7 (`raw` table drops, order-independent); full-open now optional |
| How `ssnetd` knows "a ZWO call is in progress" | 4.1 (external-change detection, quiet period) |
| Hotspot DNS wording | 7 (taken as suggested) |
| Stage 2 "pre-approved" | 8 (taken as suggested) |
| Debian 10 vs 13 host | 4.1, 4.2, 9 (both hosts named) |
| BlueZ agents vs passkey; fixed passkey unsafe | 4.3 (no BLE pairing; Improv authorization opened by a local action only) |
| "No pairing" conflicts with `CAMERA_SPEC.md` 5.3 and `deferred.md` | 2.2 (how it was tested); both files corrected in the same change |
| Section 10 answers | 3, 4.3, 5, 10 |

## How this fits Freestar

- Freestar's host already runs the station from the host alone
  (`freestar-wifi.service`, `wpa-conf.sh` write-back, `hostapd-conf.sh`,
  `asiair_dns.conf`). That is the **compat** profile. Under Freestar the
  design extends it: `ssnetd`, the reachability watchdog and BlueZ come as
  new units beside it (owner's answer to question 5).
- The two Bluetooth rows in `docs/research/deferred.md` close only when BSA
  and `air_ble` are actually kept off the radio (section 5), and that is
  checked, not assumed.
- STATUS stage 6 lists "Bluetooth" and "Wi-Fi vendor modules". This proposal
  covers the Bluetooth stack and the Wi-Fi *control* layer; the driver part
  is Freestar's open `bcmdhd` build (section 4.4).
- The staged tests in section 8 were written for a stock boot. Do not run a
  stage that can drop Wi-Fi under a Freestar boot until a USB network path
  exists and is proven there (today nothing in `os/` brings up `usb0`;
  stage U in section 8).

## 1. Summary

The stock Wi-Fi *daemons* are already open source: `wpa_supplicant`,
`hostapd`, `dnsmasq`, `dhcpcd`, `iw` and `iptables`. What is closed is the
**control layer** around them (`asiair.sh`, `network.sh`, `bridgeAP`, the
imager's network methods) and the **whole Bluetooth stack** (Broadcom BSA
`bsa_server` plus ZWO's `air_ble`).

Recommended path: keep the open daemons and the ZWO app's own Wi-Fi screens
working (compat, the long-term target), add one small open controller
(`ssnetd`) and a reachability watchdog that never depends on it; keep
Bluetooth **off** day to day; when Wi-Fi has to be set up without a
network, open a short provisioning window, by a local action only, in which
BlueZ serves the open **Improv Wi-Fi over BLE** service. Never emulate ZWO's
BLE protocol. Keep the `bcmdhd` driver (GPL) and the Wi-Fi chip firmware
blob. Every unit we add is switched off by a flag file the owner can create
from any computer over the USB drive, and the first boots are one-boot
tries, so a power cycle always gets back to stock behaviour.

## 2. What the stock system does today (observation-derived)

**On provenance.** Rows below marked *[contract]* come from the Freestar
note, which was written from ZWO's start-up scripts for behaviour and data.
The owner of this repo answered (rev 1, question 4) that reading those
scripts "probably" does not count as clean, without feeling strongly. So
this design takes no new facts from the scripts, and stage 0 re-confirms
every *[contract]* fact it depends on by observation alone (process list
with users and arguments, listening sockets, files present, `systemctl`
state, `iptables -S`), without opening a ZWO script.

### 2.1 Wi-Fi roles

| Role | Who does it on stock | Open today? |
|---|---|---|
| Station on `wlan0` | `wpa_supplicant -iwlan0 -B -c/home/pi/wpa_supplicant.conf`, started at boot when `sh_conf.txt` has `wpa_svr=1` *[contract]* | daemon yes, policy no |
| Station policy | `network.sh auto` as root, via `wpa_cli -i wlan0` verbs *[contract]* | no |
| Hotspot interface | `uap0` added on `wlan0`, `10.0.0.1/24` *[contract]*; hotspot seen at 10.0.0.1 on fw 4.27 | tools yes, policy no |
| Hotspot AP | `hostapd.service`, config `/home/pi/wlan0.conf`, restarted by ZWO when settings change *[contract]* | daemon yes, config written by ZWO |
| Hotspot DHCP/DNS | `dnsmasq` serving `lo,uap0`, upstream `8.8.8.8`, range 10.0.0.10–100 *[contract]* | yes |
| Station DHCP | `dhcpcd` on `wlan0`; `uap0` static *[contract]*; `dhcpcd` seen on fw 4.27 | yes |
| NAT hotspot → station | MASQUERADE and two FORWARD accepts `wlan0`↔`uap0`, from `rc.local` and `bridgeAP` *[contract]* | rules yes, scripts ZWO |
| Regulatory country | Broadcom `wl country` *[contract]* | vendor tool |
| 2.4/5 GHz choice | app methods (`pi_set_5g`, `set_wifi_frequency`, seen as names) ending in a rewritten AP config | no |
| Driver / firmware | `bcmdhd.ko` (GPL) with chip firmware, nvram and CLM blobs | driver source yes (Freestar builds 101.10.361.28); firmware is a blob |

`zwoair_daemon.sh` checks for `/etc/init.d/dnsmasq`, `/sbin/hostapd` and
`/sbin/wpa_supplicant` *[contract]*, so those paths keep existing.

The fw 4.27 unit also carries owner-approved local changes: chip
power-save off, a unit that re-enables a second saved network each boot, a
timer that moves back to the preferred network when it is strong,
`denyinterfaces usb0` in `dhcpcd.conf`, and an on-demand USB network mode.
`ssnetd` absorbs the first three.

Gaps to confirm in stage 0: fw 4.27 file names (the `air_ble` strings
mention `/home/pi/AP_2.4G.conf`); whether the chip-firmware `config.txt` is
read at all; and Wi-Fi not returning after suspend/resume (seen 2026-12-13).

### 2.2 Bluetooth roles

- **Stack:** Broadcom BSA, not BlueZ. `bsa_server` owns the controller on
  `/dev/ttyS0` with `BCM4345C5.hcd`; `bluetooth.sh` toggles the `bt_default`
  rfkill switch and starts `bsa_server` and `air_ble`. `hciconfig` and
  `bluetoothctl` see no controller.
- **Service:** `air_ble` is a GATT server with one vendor service and one
  characteristic (write-without-response + notify + indicate), its own JSON
  envelope (`ble_sn` + `ble_method`), and an app-level gate: ordinary
  methods are refused with "illegal access" (code 1003).
- **Purpose:** Wi-Fi provisioning and radio settings, some app values,
  sound, log download, and a firmware-delivery path (`send_air_verify_*`).
- **Pairing, and how it was tested.** `air_ble`'s strings include passkey
  and authorization handling (`ble_passkey`, `auth_req`), which is where
  `CAMERA_SPEC.md` 5.3's "paired access with a passkey" came from. It was
  **not** a live pairing test. The live test (2026-12-11, fw 4.27): central
  = BlueZ on a Linux workstation with a CSR USB Bluetooth 5.1 dongle; no
  bond with the scope is recorded before that session, and the device was
  removed from the dongle's cache afterwards. It connected, enumerated the
  GATT table, enabled notifications and wrote requests with **no pairing
  or passkey prompt**; the replies were `air_ble`'s own errors (1004 "no ble
  sn", 1005 "no ble method", 1003 "illegal access"). So on fw 4.27 BLE link
  access is open and the only gate is `air_ble`'s application check. Not
  tested on fw 7.x, where it may differ. `CAMERA_SPEC.md` 5.3 and the
  `deferred.md` row are corrected to say exactly this.

## 3. Goals and non-goals

Goals
1. Every Wi-Fi and Bluetooth decision is made by code we can read, test and
   change.
2. The scope stays reachable whenever a known station network is in range
   or its own hotspot is up. A broken controller falls back to the hotspot,
   never to silence. The USB cable path is a test-time safety line, and on
   a Freestar boot it must be built and proven (4.6) before any stage that
   can drop Wi-Fi.
3. **The ZWO app keeps working**, including its Wi-Fi and hotspot screens
   (owner's answer 3). Compat is the long-term profile.
4. First-time or field Wi-Fi setup works without the ZWO app, through a
   short Improv window (4.3) or the hotspot.
5. China-blocking stays intact and gains an on-scope layer (section 7).
6. Recoverable by a power cycle: creating `ssnet-off` on the USB drive (or
   the first boots being one-boot tries) returns stock behaviour after a
   reboot (4.5). `ssnet-undo` removes everything for good.

Non-goals
- No change to ZWO firmware, the ESP32, the bootloader or any ZWO file.
- No emulation of ZWO's BLE protocol or its verify handshake.
- No BLE pairing, bonding or passkey.
- No replacement of the Wi-Fi chip firmware blob.

## 4. The open replacements

### 4.1 Station, hotspot and policy

Keep `wpa_supplicant`, `hostapd`, `dnsmasq`, `dhcpcd`, `iw`, `iptables`.

- **Station.** Compat: `wpa_supplicant` on a `/run` copy of ZWO's
  `/home/pi/wpa_supplicant.conf` with write-back, exactly Freestar's
  `freestar-wifi.service` + `wpa-conf.sh` pattern; control socket in
  `/run/wpa_supplicant`, so ZWO's `wpa_cli` callers reach it. On a stock
  boot the same pattern runs as `ssnet-station.service`, conditional on the
  flags of 4.5.
- **Hotspot: one unit runs hostapd, stock's own `hostapd.service`.** A
  drop-in adds `ExecStartPre=/usr/lib/ssnet/hostapd-conf.sh` and a second
  `EnvironmentFile=-/run/ssnet/hostapd.env` that points `DAEMON_CONF` at
  `/run/ssnet/hostapd.conf`. The script regenerates that file **before every
  start from ZWO's `/home/pi/wlan0.conf`** (upper-casing `country_code`, as
  Freestar's `hostapd-conf.sh` does), so the app's hotspot and 2.4/5 GHz
  changes take effect when ZWO restarts `hostapd.service`. If the off flag
  is set, the script writes no env file and hostapd runs on ZWO's file as
  stock. (Only in the optional full-open profile does it build from our own
  `/home/pi/ssnet/ap.conf` instead.) `ssnet-uap0.service` is a oneshot that
  only creates `uap0` if missing, before `hostapd.service`; it never runs
  hostapd. Regulatory country is set with `iw reg set`, not `wl`.
- **`dnsmasq`**: a drop-in adding the name blocks of section 7; ranges as
  stock.
- **`ssnetd`** (the controller): standard-library Python, version 3.7 or
  newer, so the same code runs on a stock boot (Debian 10, Python 3.7) and a
  Freestar host (Debian 13). It listens to `wpa_supplicant` events and `iw`
  link state and implements:
  - ordered known networks with per-network minimum signal; move to a
    preferred network only after N good readings; never switch while a
    busy flag is held (a lease file in `/run`, written by long jobs);
  - **hotspot policy `when-no-station`** (default, owner's answer 2): bring
    `uap0`'s AP up within 60 s of losing every station network, drop it
    once the station has been healthy for 5 minutes; `always` and `off` are
    the other values;
  - **standing back from ZWO.** ZWO's changes are seen, not guessed: an
    "external change" is any `wpa_supplicant` network event (`add`,
    `remove`, `select`, `reconfigure`, `save`) on a control session that is
    not `ssnetd`'s own, or an inotify write to `wpa_supplicant.conf` or
    `wlan0.conf` that `ssnetd` did not make. After an external change
    `ssnetd` makes no policy move for 120 s after the last one. Stage 4
    tests this with the app;
  - post-resume recovery (re-probe `wlan0`; reload the driver once);
  - power-save off with `iw` at start.
- **Access control.** `ssnetd`'s control interface is a **Unix socket only**,
  `/run/ssnet/control.sock`, owner `root`, group `netdev`, mode 0660. No TCP
  listener. State changes (`add`, `forget`, `prefer`, `ap on|off|auto`,
  `provision-window`) come only from the CLI over SSH (a `freestar net`
  subcommand under Freestar, `ssnet` on a stock boot), from the ZWO app
  through its own stock path in compat, or from Improv inside an open window
  (4.3). Any web page gets a read-only `status` only.
- **Reachability watchdog** (`ssnet-watchdog.service`, separate from
  `ssnetd`, also on a stock boot). Every 15 s it tests what matters:
  - station healthy = `wlan0` associated (`iw dev wlan0 link`) **and** a
    non-link-local IPv4 address **and** the default gateway answers one ARP
    or ping within 2 s;
  - hotspot healthy = a `hostapd` process is running **and** `uap0` is in AP
    mode (`iw dev uap0 info` type AP).
  When neither holds for 3 minutes it restarts `hostapd.service` (creating
  `uap0` first) with the current config, and if that fails twice, with the
  last config that worked. The `off` hotspot policy does **not** override
  the watchdog: `off` only means no hotspot while the station is healthy.

### 4.2 Bluetooth stack: BlueZ on the same UART

- Kernel: `CONFIG_BT`, `BT_LE`, `BT_HCIUART`, `BT_HCIUART_H4` are built in
  (Freestar's config for 4.19.111); `BT_HCIUART_BCM` and serdev are not. So
  BlueZ's user-space route: `hciattach /dev/ttyS0 bcm43xx <baud> flow`
  uploads the `.hcd` patch and attaches H4. Stage 0 confirms the fw 4.27
  kernel matches.
- Firmware: `BCM4345C5.hcd` (on the unit; public byte-identical copy in
  Freestar's manifest). A symlink covers `/etc/firmware` and `/lib/firmware`.
- Power: `rfkill unblock` on `bt_default` before attaching; `rfkill block`
  when the window closes. Whether a GPIO also has to be raised is found in
  stage 2 by observation.
- Daemon: `bluetoothd`, started only for a provisioning window. BlueZ 5.50
  (stock boot, Debian 10) and Debian 13's BlueZ both have the stable
  `GattManager1` and `LEAdvertisingManager1` D-Bus APIs. Only the LE GATT
  peripheral; BR/EDR, RFCOMM and **every pairing agent stay off**, which is
  consistent with 4.3 (no pairing).
- Packages: on a stock boot, `bluez` from a pinned non-China mirror or local
  `.deb` files; on a Freestar host, from the Debian 13 image.

### 4.3 Provisioning over BLE: Improv, in a window, no pairing

Owner's answer 1: BLE is not needed day to day once Wi-Fi is set up. So:

- **Bluetooth is off by default** (controller rfkill-blocked, no
  `bluetoothd`, BSA kept off per section 5).
- **The provisioning window** opens only by a local action, never by an
  outage or a radio event:
  1. a power cycle with the flag file `ssnet-provision` on the images
     partition (created from any computer through the USB drive; consumed
     at boot), or
  2. `ssnet provision-window 10m` over SSH (station or hotspot).
- While open (10 minutes, or until one successful provisioning), `ssble`
  serves the **Improv Wi-Fi via BLE** service through BlueZ D-Bus, with
  Improv's state set to *authorized* (the local action is the
  authorization). Credentials go to `ssnetd` as an `add` + `prefer`, never
  written by `ssble` directly. A rate limit (3 failed attempts) closes the
  window early. Then BlueZ stops and the controller is blocked again.
- No BLE pairing or passkey at all. Rev 1's fixed passkey is dropped: as
  the review notes, BlueZ's agent API does not set a static displayed
  passkey, a reused passkey is recoverable under Secure Connections, and
  Web Bluetooth's passkey handling varies by platform.
- Exposure while the window is open: anyone in radio range for those
  minutes could provision first. That is the same class of exposure as
  stock's open BLE link on fw 4.27 (2.2), but limited to 10 minutes after a
  deliberate local action instead of always on.
- The ZWO app's own BLE setup screen does not work while BSA is off; its
  hotspot and LAN paths, which do not use BLE, keep working.

### 4.4 Driver and firmware

Keep `bcmdhd`; optionally Freestar's open-source 101.10.361.28 build,
loaded for one boot first. Keep the chip firmware, nvram and CLM blobs as on
the unit. Upstream `brcmfmac` is not proposed.

### 4.5 Off switch and one-boot tries (power-cycle recovery)

The flags live on the **images partition** (p8, `/boot/Image`), which the
owner can reach from any computer on a stock boot, where it is exported as
the USB drive; no network is needed to set them. Under Freestar, whether p8
is still exported over USB is Freestar's own open question
(`stock-host-contract.md`, item 11), so there the flags are set over SSH or
the cable path, and power-cycle recovery relies on the one-boot try.

| Flag file on p8 | Effect at the next boot |
|---|---|
| `ssnet-off` | every ssnet unit is skipped (`ConditionPathExists=!/boot/Image/ssnet-off`), the hostapd and dnsmasq drop-ins fall back to stock behaviour (their pre-start scripts check the flag and write no override), BSA is left alone: **stock Wi-Fi and Bluetooth handling** |
| `ssnet-try` | ssnet runs **for this boot only**: the boot unit deletes the flag first, so the next boot is stock unless the owner runs `ssnet confirm` |
| `ssnet-provision` | open one Improv window (4.3); consumed at boot |

Install leaves ssnet in try mode: the units are installed but run only on a
boot that finds `ssnet-try` (put there by `ssnet try`) or the persistent
marker `/home/pi/ssnet/confirmed` (written by `ssnet confirm` after a good
try boot). So until the owner confirms, **a power cycle alone returns stock
behaviour**; after confirming, a power cycle with `ssnet-off` on the drive
does. `ssnet-undo` disables and removes every unit and drop-in and restores
every `.bak`.

Units start only after `/boot/Image` is mounted, so the flags are read
reliably; if p8 cannot be mounted, the units do not start (stock behaviour).

### 4.6 The USB safety line under Freestar

On a stock boot, cable mode comes from ZWO's gadget script (flag file) or the
owner's on-demand `usbnet-on`. Freestar never runs ZWO's `rc.local`, and
nothing in `os/` brings up `usb0`. Before any Wi-Fi-dropping stage under a
Freestar boot, a host unit `freestar-usbnet.service` must exist and be proven
(stage U): load `g_ether` (RNDIS + ECM) on the UDC instead of mass storage
when its flag file is present, `usb0` static at 169.254.100.100/16, `sshd`
reachable over it, gadget mass storage removed **before** the UDC is freed.

## 5. Profiles, and keeping ZWO off the radios

| | **compat** (default, long term) | **full-open** (optional, not planned) |
|---|---|---|
| ZWO app Wi-Fi/hotspot/band screens | work: our `wpa_supplicant` socket; `hostapd.service` config rebuilt from ZWO's `wlan0.conf` before each start | not supported |
| ZWO `network.sh`, `bridgeAP` | run as stock; `ssnetd` stands back after external changes (4.1); block list order-independent (7) | `wpa_svr=0` stops the station start and `network.sh auto`; `bridgeAP` still runs, so the `raw`-table blocks of 7 are what keep the block list effective |
| Bluetooth | off; Improv window only | same |

Full-open is kept only as a documented option, because the owner wants the
app's screens to keep working (answer 3).

**Keeping BSA and `air_ble` off the UART.** Holding `/dev/ttyS0` does not do
it (a second `open()` succeeds), and under Freestar `rc-local.service` never
runs. So:

- **Freestar boot:** withhold `ttyS0` from the stock world in
  `stock-world.sh` `excluded()`, as for `ttyS3`, and update
  `tools/tests/test_guider_unit_wiring.py::test_the_worlds_dev_has_no_ttyS3`
  (it asserts `ttyS0` is visible today). With no `ttyS0`, `bsa_server` cannot
  reach the controller and `air_ble` has nothing to relay. Add a check
  (a `freestar` subcommand, with a host test) that fails if `bsa_server` or `air_ble` is
  running with an open handle on the controller.
- **Stock boot:** `ssble-guard.service` (conditional on the flags) watches
  for `bsa_server` and `air_ble` (a 2 s `pidof` poll from boot until 10
  minutes after `rc-local.service` finishes, then every 60 s) and stops each
  by exact pid when found, then `rfkill block`s the controller unless a
  window is open. `ssnet check` exits non-zero if either is running, and
  stages 2 and 4 must see it exit zero after a reboot and after the app
  has been used.
- The two `deferred.md` Bluetooth rows are closed only when that check has
  been seen passing on the unit.

## 6. What is observation-derived and what would need a decompile

| Fact or need | Source | Status |
|---|---|---|
| Start-up behaviour, AP address/ranges, daemons, users, `wpa_svr` | Freestar note *[contract]* | used only where stage 0 re-confirms it by observation |
| BSA on `/dev/ttyS0`, `.hcd` name, rfkill name, GATT table, envelope errors, no pairing on fw 4.27 | live checks + strings listing | in |
| Kernel BT options | Freestar's kernel config | in; confirm on the fw 4.27 kernel |
| How the imager's network methods map to script calls | would need tracing or reading ZWO binaries | out; compat needs only socket, service and file names, which are observable |
| ZWO BLE envelope semantics, verify handshake | decompile + signing key | out, permanently |
| The ZWO app provisioning over our BLE | needs the above | out; Improv replaces it |
| BSA's `-r 12`, `hciattach` baud/flow | observation in stage 2 | to do |

Clean-room rule for the build: whoever writes `ssnetd`, `ssble` and the
units reads only this document, the Freestar note, public docs and live
observations; never ZWO binaries, scripts, decompiles or APKs.

## 7. China-blocking compatibility

- A router-level block, where the owner has one, is untouched.
- The on-scope layer works on any network, including a phone hotspot:
  - `dnsmasq` name blocks for vendor names, `.cn` and the listed
    companies, for the scope's own lookups (`resolv.conf` points at local
    dnsmasq, upstream = the DHCP server) and for hotspot clients;
  - hotspot clients already resolve through scope dnsmasq; what changes is
    that the name blocks apply to them and the upstream is no longer
    `8.8.8.8`;
  - **address blocks in the `raw` table**: `iptables -t raw -A PREROUTING
    -d <range> -j DROP` (forwarded hotspot traffic) and `-t raw -A OUTPUT -d
    <range> -j DROP` (the scope itself). `raw` is evaluated before the
    `filter` table, so `bridgeAP`'s FORWARD accepts, whatever their order,
    cannot bypass it. Back end: `iptables-legacy` on a stock boot; on a
    Freestar host whichever back end Freestar's own rules use (the front's
    redirect uses `iptables-legacy`), so both stay in one table set.
- Removing `air_ble` from the radio closes the BLE firmware-delivery path.
- New software must not phone home; package installs use a pinned non-China
  mirror or local `.deb` files.

## 8. Staged on-scope tests (each needs the owner's OK)

All stages: log to `/home/pi/ssnet/test-logs/`, never clear or rotate any
log, never touch firmware. **Freestar rule:** under a Freestar boot no stage
that can drop Wi-Fi runs before stage U has passed. **Stock-boot rule:** the
cable path (`usb0` at 169.254.100.100) must answer SSH before any stage that
can drop Wi-Fi.

| Stage | What | Who/where | Pass | Rollback |
|---|---|---|---|---|
| **0. Read-only inventory** | re-confirm every *[contract]* fact used, by observation only (processes with users/args, sockets, files, `systemctl`, `iptables -S`); fw 4.27 file names; `sh_conf.txt` keys; kernel BT options; `bluez` present?; firmware hashes; `iw list` (AP+station limits); rfkill; `ttyS0` owner; power-save | remote, read-only | written inventory | none needed |
| **U. Freestar USB path** (Freestar only) | build and prove `freestar-usbnet.service` (4.6) | owner at scope, Wi-Fi left as is | SSH over `usb0` after a reboot with the flag; drive mode back without it | remove flag, reboot |
| **1. Shadow controller** | `ssnetd` observe-only + watchdog in report-only mode for a day | remote | status and watchdog verdicts match reality | stop + disable |
| **2. BlueZ bring-up (BT only)** | stop `air_ble` and `bsa_server` (with the owner's OK, like every on-scope step), `rfkill unblock`, `hciattach` at candidate bauds, `bluetoothctl show`, advertise a test name, connect from the workstation's dongle; then `ssble-guard` + `ssnet check` across a reboot | remote, BT only | controller up; check passes after reboot | kill `hciattach`/`bluetoothd`; `ssnet-off` on the drive + reboot |
| **3. Improv window** | open a window by each local action; from a phone browser provision a spare test network (phone hotspot) without switching; then a supervised switch; confirm the window closes and BT is blocked after | owner near scope | joins test network and returns; window closed after 10 min | `ssnet net forget`; cable path |
| **4. Compat takeover (try boot)** | `ssnet try`, reboot; exercise the ZWO app: join Wi-Fi, hotspot connect, 2.4/5 GHz change, hotspot settings change; check `ssnetd` stood back after each external change | owner with phone, cable connected | app screens work; hotspot config follows the app; `ssnet check` passes | power cycle (try boot is one-boot); later `ssnet-off` on the drive + reboot; `ssnet-undo` |
| **5. Failure drills** | kill `ssnetd`; kill `hostapd` (watchdog must restart it); wrong passphrase; DHCP failure (link-local only); router off; suspend + RTC wake | owner at scope | reachable via station or hotspot within 3 min every time | as stage 4 |
| **6. Confirm** | `ssnet confirm`; a week of normal use | owner | no regressions | `ssnet-off` + reboot, or `ssnet-undo` |
| **7. China-block re-check** | name and address tests from the scope and a hotspot client, on the home network and a phone hotspot | remote + owner phone | listed names and ranges fail, normal internet works | n/a |
| **8. Optional driver swap** | one-boot load of the open-source-built `bcmdhd` | owner at scope, cable connected | Wi-Fi up; else next boot is stock | automatic |

## 9. Risks and rollback

| Risk | Mitigation |
|---|---|
| Scope lost on Wi-Fi after a change | try boots until confirmed; `ssnet-off` on the USB drive + power cycle; watchdog independent of `ssnetd`; cable path required before Wi-Fi-dropping stages (stage U under Freestar) |
| ZWO and our units fight over `wpa_supplicant`/`hostapd` | one instance each, stock socket and service names; hostapd config rebuilt from ZWO's file before every start; `ssnetd` holds still 120 s after any external change |
| Newer `wpa_supplicant` rewrites the config in a way stock rejects (Freestar saw `mesh_fwding=1` break stock) | on a stock boot we keep using the unit's own Debian 10 binaries; on a Freestar host (Debian 13) saves go through the existing `wpa-conf.sh` write-back, so stock's file stays in stock's form |
| `ssnetd` or `ssble` on two Python and BlueZ versions | standard library only, Python 3.7 floor; BlueZ D-Bus APIs common to 5.50 and Debian 13's; both hosts in the stage tests |
| BSA comes back after an app action or reboot | guard + `ssnet check` that fails; Freestar withholds `ttyS0` |
| `hciattach` cannot wake the chip | falls back to "BT off", which already meets the goals (BLE is not needed day to day) |
| Improv window abused by someone in range | opened only by a local action, 10 minutes, rate-limited, closes after one success |
| App or firmware update re-enables ZWO's handling | owner does not load stock updates; `ssnet check` reports drift |
| Root filesystem read-only by design (stock boot) | units and drop-ins installed through the remount-rw/edit/remount-ro routine with `.bak` copies; `ssnet-undo` restores them |

## 10. Owner's answers to the rev 1 questions (recorded 2026-12-21)

1. BLE day to day: not needed once Wi-Fi is set up → BT off by default,
   Improv window only (4.3).
2. Hotspot default: `when-no-station` (4.1).
3. App Wi-Fi screens long term: yes, keep the app working → compat is the
   long-term profile; full-open is optional (5).
4. Reading ZWO's shell start-up scripts for behaviour: probably not clean,
   no strong view → no new facts from the scripts; stage 0 re-confirms the
   contract facts by observation (section 2 note).
5. Under Freestar: extend `freestar-wifi.service` for compat, with `ssnetd`
   and BlueZ as new units: yes (How this fits Freestar).

Open for the next revision: the exact `freestar-usbnet` flag name and
whether Freestar wants it as a general feature beyond this work.

## References

- Freestar: `docs/research/stock-host-contract.md`; `os/overlay/...`
  `freestar-wifi.service`, `wpa-conf.sh`, `hostapd-conf.sh`,
  `asiair_dns.conf`; `os/overlay/usr/lib/freestar/stock-world.sh`;
  `os/overlay/usr/lib/freestar/wifi-firmware.manifest`;
  `tools/kernel/seestar-s50.config`; `tools/kernel/bcmdhd.lock`;
  `docs/CAMERA_SPEC.md` 5.3; `docs/research/deferred.md` (Bluetooth rows).
- Improv Wi-Fi via BLE: https://esphome.io/components/improv_ble/
- BlueZ `hciattach_bcm43xx`: https://sources.debian.org/src/bluez/5.82-1.1/tools/hciattach_bcm43xx.c
- systemd `EnvironmentFile=` and `ConditionPathExists=`: systemd.exec(5), systemd.unit(5)
