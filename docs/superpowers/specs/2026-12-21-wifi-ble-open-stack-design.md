---
title: "CLEAN: Open replacement for the S50's stock Wi-Fi and Bluetooth handling (stage 6 design proposal, rev 1)"
date: 2026-12-21
status: DESIGN ONLY. Nothing in this document has been run on the scope.
---

# CLEAN: Open replacement for the S50's stock Wi-Fi and Bluetooth handling (stage 6 design proposal, rev 1)

_Proposed for Freestar stage 6 (radio). Contributed from a second S50 (stock fw 4.27, rooted, not running Freestar); see "How this fits Freestar" below._

> **CLEAN** — clean-room compliant, handoff-ready. Provenance: (1) the Freestar
> project's clean-room note `docs/research/stock-host-contract.md` (commit
> 937d7ca, read 2026-12-21; behaviour and data only, written from the
> start-up scripts on a fw 7.75 unit), plus Freestar's own open Wi-Fi overlay
> files and kernel config; (2) live, read-only observations of a second
> owner's unit (fw 4.27): BLE GATT enumeration from an external central,
> `strings`-level listing of `air_ble` (names only, no disassembly;
> the same facts as `docs/CAMERA_SPEC.md`'s Bluetooth notes), Wi-Fi/AP/USB behaviour seen while operating the unit;
> (3) public documentation for BlueZ, wpa_supplicant, hostapd, dnsmasq and
> the Improv Wi-Fi standard. No disassembly, decompile, APK analysis or ZWO
> binary internals were used, and none are needed for the recommended path.
> Anything that *would* need them is listed in section 6 and is excluded.
> Anonymised: no serials, addresses, network names or site details.

**Design only.** Every on-scope step in section 8 needs the owner's explicit
OK first. No firmware is changed, no ZWO file is edited, no log is cleared,
and nothing is committed to any repository by this document.

---

## How this fits Freestar

- Freestar's host already runs the station from the host alone
  (`freestar-wifi.service`, `wpa-conf.sh` write-back, `hostapd-conf.sh`,
  `asiair_dns.conf`). That is most of the **compat** profile below; under
  Freestar, `ssnetd` and the hotspot watchdog would be added beside it.
- The two Bluetooth rows in `docs/research/deferred.md` (Bluetooth bypasses
  the front; the BLE firmware path) are closed by section 4.2/4.3: with BSA
  and `air_ble` not started, nothing relays BLE to 4700.
- STATUS stage 6 lists "Bluetooth" and "Wi-Fi vendor modules". This proposal
  covers the Bluetooth stack and the Wi-Fi *control* layer; the driver part
  is already Freestar's open `bcmdhd` build (section 4.4).
- The staged tests in section 8 were written for a stock boot; under a
  Freestar boot the same stages apply, with the stock world in place of
  ZWO's start-up.

## 1. Summary

The stock Wi-Fi *daemons* are already open source: `wpa_supplicant`,
`hostapd`, `dnsmasq`, `dhcpcd`, `iw` and `iptables` are Debian packages.
What is closed is the **control layer** around them (ZWO's `asiair.sh`,
`network.sh`, `bridgeAP`, the imager's network methods) and the **whole
Bluetooth stack** (Broadcom BSA `bsa_server` plus ZWO's `air_ble`).

Recommended path, in one paragraph: keep the open daemons, move them under
our own systemd units and one small open controller (`ssnet`), so that the
scope's station, hotspot, fallback and roaming policy are ours and readable;
replace BSA + `air_ble` with **BlueZ** on the same UART, using the
kernel's existing HCI-UART H4 support and the public, byte-identical
`BCM4345C5.hcd` patch; and replace ZWO's BLE provisioning protocol with the
open **Improv Wi-Fi over BLE** standard (or a small documented GATT service
of our own), never with an emulation of ZWO's protocol. Keep the `bcmdhd`
driver (GPL) and the Wi-Fi chip firmware blob (no open alternative exists);
Freestar already builds an open-source `bcmdhd` from public Rockchip
source. Do it in two profiles: **compat** first (the ZWO app's own network
settings still work), then **full-open** (ZWO network control retired).

## 2. What the stock system does today (observation-derived)

### 2.1 Wi-Fi roles

From the Freestar note (fw 7.75), sections 1 and 4, lines 37–60 and 83–98,
cross-checked against what we have seen on our fw 4.27 unit:

| Role | Who does it on stock | Open today? |
|---|---|---|
| Station on `wlan0` | `wpa_supplicant -iwlan0 -B -c/home/pi/wpa_supplicant.conf`, started by `asiair.sh` when `sh_conf.txt` has `wpa_svr=1` (not by the systemd unit, whose ExecStart is D-Bus mode) | daemon yes, policy no |
| Station policy (scan, pick, add/remove network, save) | `network.sh auto`, run as root, via `wpa_cli -i wlan0` (`status`, `scan`, `scan_result`, `scan_interval`, `list_networks`, `select_network`, `remove_network`, `reconfigure`, `save`) | no (ZWO script) |
| Hotspot interface | `iw dev wlan0 interface add uap0 type __ap`, then `ifconfig uap0 10.0.0.1` | tools yes, policy no |
| Hotspot AP | `hostapd.service`, `DAEMON_CONF=/home/pi/wlan0.conf`, log in `/tmp/zwo/log/hostapd.log`; restarted by `asiair.sh` and stopped/started by `network.sh` | daemon yes, config written by ZWO |
| Hotspot DHCP/DNS | `dnsmasq` (`interface=lo,uap0`, `no-dhcp-interface=lo,wlan0`, `server=8.8.8.8`, `dhcp-range=10.0.0.10,10.0.0.100,12h`, `dhcp-authoritative`) | yes |
| Station DHCP | `dhcpcd` on `wlan0`; `uap0` static `10.0.0.1/24`, `noipv6 noarp nodhcp` | yes |
| NAT hotspot → station | `rc.local` MASQUERADE for `10.0.0.0/24` out `wlan0`, `ip_forward=1`; `bridgeAP` adds MASQUERADE `! -d 10.0.0.0/24` and two FORWARD rules `wlan0`↔`uap0` | rules yes, script ZWO |
| Regulatory country | Broadcom `wl country <ccode>` if it differs from `sh_conf.txt` | `wl` is a vendor tool |
| 2.4/5 GHz choice | app methods (`pi_set_5g`, `set_wifi_frequency` seen as names) ending in a rewritten AP config | no |
| Driver / firmware | `bcmdhd.ko` (Rockchip/Broadcom, GPL) with `fw_bcm43456c5_ag.bin`, `nvram.txt`, `clm_bcm43456c5_ag.blob` in `/vendor/etc/firmware` | driver source yes (Freestar builds 101.10.361.28 from public source; stock is .29); chip firmware is a blob |

Who runs what (Freestar note, process table): `hostapd`, `wpa_supplicant`,
`dhcpcd` as root; `dnsmasq` as `dnsmasq`; `network.sh` as root via sudo;
`air_ble` as `pi`. `zwoair_daemon.sh` also *checks* for
`/etc/init.d/dnsmasq`, `/sbin/hostapd` and `/sbin/wpa_supplicant`, so those
paths must keep existing.

Our own unit (fw 4.27) has, on top of stock, changes the owner approved:
power-save off for the chip, a `wifi-fallback` unit that re-enables a second
saved network at lower priority each boot, a `wifi-prefer-field` timer that
moves back to the preferred network when it is strong, `denyinterfaces
usb0` in `dhcpcd.conf`, and the on-demand USB network mode. The open
controller should absorb these rather than stack more scripts beside them.

Known gaps on our unit (to confirm read-only in stage 0): the fw 4.27 file
names may differ from fw 7.75 (the `air_ble` strings mention
`/home/pi/AP_2.4G.conf` as the AP settings file); whether the chip-firmware
`config.txt` is read at all (the Freestar note says the 7.75 driver ignores
it, yet our power-save change was made there); and after a suspend/resume,
Wi-Fi does not come back (seen 2026-12-13).

### 2.2 Bluetooth roles

From live observations of the fw 4.27 unit (strings-level names and an external BLE central; no disassembly):

- **Stack:** Broadcom BSA, not BlueZ. `bsa_server` owns the controller on a
  UART (`/dev/ttyS0`), loading `BCM4345C5.hcd`; `bluetooth.sh` toggles the
  `rfkill` switch named `bt_default` and starts `bsa_server` and `air_ble`.
  Because BSA bypasses kernel HCI, `hciconfig`/`bluetoothctl` see nothing.
- **Service:** `air_ble` is a GATT server with one vendor service and one
  characteristic (write-without-response + notify + indicate). It answers
  JSON in its own envelope (`ble_sn` + `ble_method`), and refuses ordinary
  methods with "illegal access" until a session is set up.
- **What it is for:** first-time Wi-Fi provisioning and radio settings
  (`get_wifi_info`, `get_wifi_ssid_pwd`, `set_wifi_frequency`, scans, RSSI),
  some app status values, sound, log download, and a firmware-delivery path
  (`send_air_verify_*`). It also relays some requests to the local TCP API.
- **Exposure:** it connects with no pairing or passkey; access control is
  only inside `air_ble`. It is a second control channel and a second
  firmware-delivery path, independent of the network and of any router
  block.

## 3. Goals and non-goals

Goals
1. Every Wi-Fi and Bluetooth decision on the scope is made by code we can
   read, test and change.
2. The scope stays reachable whenever any of these hold: a known station
   network is in range, its own hotspot is up, or the USB cable mode is on.
   A broken controller must fall back to a hotspot, never to silence.
3. First-time or field Wi-Fi setup works without the ZWO app, from a phone
   or laptop browser (Web Bluetooth) or the hotspot web page.
4. China-blocking stays intact and gains an on-scope layer (section 7).
5. Fully reversible: one command (or one file removed plus a reboot) returns
   the unit to stock behaviour.

Non-goals
- No change to ZWO firmware, the ESP32, the bootloader or any ZWO file.
- No emulation of ZWO's BLE protocol or its verify handshake.
- No replacement of the Wi-Fi chip firmware blob (no open firmware exists
  for this chip). Replacing the `bcmdhd` *driver* is optional (section 4.4).

## 4. The open replacements

### 4.1 Station, hotspot and policy: `ssnet`

Keep `wpa_supplicant`, `hostapd`, `dnsmasq`, `dhcpcd`, `iw`, `iptables`.
Add our own:

- **`ssnet-station.service`**: runs `wpa_supplicant -iwlan0` on *our* config
  `/home/pi/ssnet/wpa_supplicant.conf` with a control socket in
  `/run/wpa_supplicant` (so `wpa_cli` and, in compat mode, ZWO's callers
  still reach it). In compat mode it instead runs on a copy of ZWO's file,
  with Freestar's write-back pattern (saves go back to ZWO's file in a form
  the stock reader accepts).
- **`ssnet-ap.service`**: creates `uap0` with `iw` and runs `hostapd` on our
  config `/run/ssnet/hostapd.conf`, generated from `/home/pi/ssnet/ap.conf`
  (SSID, passphrase, band, channel, country). Upper-case `country_code`
  (newer hostapd rejects lower case; Freestar observed this). Regulatory
  country set with `iw reg set` and the AP config, not `wl`.
- **`dnsmasq`** with our drop-in, same ranges as stock so the ZWO app's
  hotspot habits keep working (10.0.0.1, 10.0.0.10–100).
- **`ssnet-nat`**: the forward/MASQUERADE rules as one idempotent script
  (legacy `iptables` back end, as Debian 10 uses), plus the egress block
  list of section 7.
- **`ssnetd`** (the controller; Python 3.7 first, it must run on the scope's
  interpreter; Rust later if wanted): a small loop over `wpa_cli`/`iw`
  events that implements the policy we have been building piecemeal:
  - ordered list of known networks with per-network minimum signal;
  - "prefer the strongest allowed network, but only after N good readings"
    (replaces the owner's `wifi-prefer-field` script), and "never switch while a
    long job holds a busy flag" (a lease file in `/run`);
  - **hotspot policy:** `always`, `when-no-station` (default: bring up
    `uap0` within 60 s of losing every station network, drop it again after
    the station is stable), or `off`;
  - post-resume recovery: on resume, re-probe `wlan0`, and if it is dead,
    reload the driver once (fixes the suspend finding; tested in stage 5);
  - power-save setting (`iw dev wlan0 set power_save off`) applied at start,
    instead of the firmware `config.txt` route;
  - a status file `/run/ssnet/status.json` and a local HTTP/CLI front:
    `net status|scan|add|forget|prefer|ap on|off|auto` (a `freestar` subcommand under Freestar), and the same
    on the planned on-scope web page.
- **Watchdog:** if `ssnetd` dies, systemd restarts it; if `wlan0` has had no
  IPv4 address and `uap0` is not up for 3 minutes, a separate tiny unit
  forces the hotspot on with the last known AP config. Reachability must
  never depend on the controller being healthy.

### 4.2 Bluetooth stack: BlueZ on the same UART

- The stock kernel config, as Freestar records it for 4.19.111, has
  `CONFIG_BT=y`, `CONFIG_BT_LE=y`, `CONFIG_BT_HCIUART=y`,
  `CONFIG_BT_HCIUART_H4=y`, but **not** `CONFIG_BT_HCIUART_BCM` and no
  serdev. So the in-kernel Broadcom setup is absent, but the classic
  user-space route works: `hciattach /dev/ttyS0 bcm43xx <baud> flow`
  (BlueZ's `hciattach_bcm43xx` uploads the `.hcd` patch, then attaches the
  H4 line discipline). This is how Raspberry Pi boards ran BCM43xx Bluetooth
  before serdev. No kernel change needed, if our 4.27 kernel matches
  (stage 0 checks `/proc/config.gz` or the module list).
- Firmware: `BCM4345C5.hcd` is already on the unit; a public copy is
  byte-identical (Freestar's manifest cites the LineageOS tree). Older
  BlueZ builds look for it in `/etc/firmware`, Debian's patch moves that to
  `/lib/firmware`; a symlink covers both.
- Power: toggle the `bt_default` rfkill switch ourselves (`rfkill unblock`)
  before attaching. BSA's `-r 12` option looks like a reset/regulator line
  number; if `hciattach` cannot talk to the chip after `rfkill unblock`,
  stage 2 will tell us whether a GPIO also has to be raised (observation
  only: watch the sysfs GPIO state while stock BT starts).
- Daemon: `bluetoothd` (Debian 10 ships BlueZ 5.50, which has the stable
  `GattManager1` and `LEAdvertisingManager1` D-Bus APIs needed for a
  peripheral). Only the LE GATT peripheral is enabled; classic BR/EDR,
  RFCOMM and pairing agents stay off unless needed.
- Package source: install `bluez` from a Debian/Raspbian mirror pinned to a
  non-China host, or copy the `.deb` files from the workstation. Never let
  a mirror redirector choose (section 7).

### 4.3 Provisioning over BLE: Improv Wi-Fi (open standard)

Replace ZWO's protocol with **Improv Wi-Fi via BLE**, an open, documented
provisioning standard (ESPHome / Open Home Foundation) that browsers can
drive through Web Bluetooth with no app to install. It covers exactly the
provisioning job: report state, optionally require "authorization", accept
SSID + passphrase, report success with a URL (we return the scope's web
page). Our GATT service, run by a small Python `ssble` daemon through BlueZ
D-Bus:

- Improv service (scan-free provisioning: send SSID + passphrase, get the
  scope's address back), handed to `ssnetd`, never written by `ssble`
  directly.
- An optional small vendor-neutral "scope status" characteristic of our own
  (read-only: battery, station SSID, IP, hotspot on/off),
  documented in our repo. No camera or mount control over BLE.
- **Authorization:** Improv's "authorization required" state is cleared by
  a local action. The S50 has no spare button, so we use: (a) advertising
  only for 10 minutes after boot or while no station network is joined,
  (b) LE Secure Connections pairing with a 6-digit passkey generated at
  install and kept in `/home/pi/ssnet/ble_passkey` (printed on a label by the
  owner), and (c) a rate limit. This is stronger than stock, which accepts
  any central.
- The ZWO app will **not** see this service. In full-open mode the ZWO app's
  BLE setup screen stops working; the app still finds the scope on the
  hotspot or the LAN, which do not use BLE.

### 4.4 Driver and firmware

- Keep `bcmdhd` (GPL-2.0 with Broadcom's linking exception). Optional:
  Freestar's reproducible build of 101.10.361.28 from Rockchip's public
  tree, loaded only for one boot first. Upstream `brcmfmac` is *not*
  proposed: its support for this chip revision in a 4.19 kernel is
  unconfirmed and would change the whole Wi-Fi path at once.
- Keep the chip firmware, nvram and CLM blobs exactly as on the unit
  (Freestar's manifest records their hashes on a 7.75 unit; stage 0 records
  ours). Nothing is fetched from ZWO.

## 5. Two deployment profiles

| | **compat** (first) | **full-open** (later) |
|---|---|---|
| ZWO app network screens (join Wi-Fi, 2.4/5 GHz, hotspot) | still work: ZWO's callers reach *our* `wpa_supplicant` socket and our `hostapd.service` drop-in | not supported; use web page, the CLI, or Improv |
| ZWO `network.sh` / `bridgeAP` | still run when ZWO calls them; `ssnetd` watches and corrects, does not fight (no policy while a ZWO call is in progress) | prevented from starting without editing them: `wpa_svr=0` in `sh_conf.txt` stops ZWO's station start and `network.sh auto`; our `hostapd.service` drop-in points every restart at our config |
| BSA + `air_ble` | stopped (BLE not used by the owner day to day) | removed from start-up by our unit running first and holding the UART; ZWO binaries left on disk untouched |
| BlueZ + Improv | on | on |
| Risk | low | medium: the app's own Wi-Fi settings change silently do nothing |

How stock start-up is kept from re-taking the radios **without editing ZWO
files**, in both profiles:
- systemd drop-ins for `hostapd.service` and `dnsmasq.service` (ZWO calls
  `systemctl restart` on them; the drop-ins make that restart use our
  config), as Freestar does.
- For Bluetooth: ZWO's `bluetooth.sh` starts `bsa_server` on `/dev/ttyS0`.
  Our `ssble-attach.service` runs before `rc-local.service` and holds the
  UART; a second opener fails and `air_ble` has nothing to talk to. If that
  proves untidy (stage 3), the fallback is a stop-after-start unit, never
  an edit of `bluetooth.sh`.
- `sh_conf.txt` is a ZWO-written settings file in `/home/pi`, not firmware.
  Changing `wpa_svr` is reversible and done only in full-open, after the
  owner's OK. The app may rewrite it; `ssnetd` reports that rather than
  silently re-applying.

## 6. What is observation-derived and what would need a decompile

| Fact or need | Source | Status |
|---|---|---|
| Start-up order, AP address/ranges, which daemons, which user, `wpa_cli` verbs used, `wpa_svr` switch | Freestar clean note (start-up scripts read for behaviour on fw 7.75) | in; confirm on fw 4.27 in stage 0 |
| BSA owns `/dev/ttyS0`, `.hcd` name, `rfkill` name, GATT table, envelope errors | our live checks + strings listing | in |
| Kernel BT options | Freestar's kernel config (matches stock 7.75) | in; confirm on our kernel |
| How the imager's network methods map to `network.sh` calls in detail | would need tracing or reading ZWO binaries | **out**. Compat only needs the socket and service names, which are observed |
| ZWO BLE envelope semantics, the verify handshake, allow-list behaviour | would need decompile and the signing key | **out, permanently**. We do not emulate ZWO BLE |
| Making the ZWO app provision over BLE with our stack | needs the above | **out**. Improv replaces it |
| Meaning of BSA's `-r 12` | observation (GPIO state during stock BT start) | stage 2 |
| Exact UART baud / flow control for `hciattach` | try standard values (115200 then 3000000/1500000 with flow) | stage 2 |

Clean-room working rule for the build: whoever writes `ssnetd`, `ssble`
and the units reads only this document, the Freestar clean note, public
docs, and live observations; never ZWO binaries, decompiles, APKs or our
DECOMPILED-labelled documents.

## 7. China-blocking compatibility

- The router-level block (DNS names and address ranges on the workshop
  router) is untouched by any of this and keeps working.
- The new stack adds an **on-scope** layer that works on any network,
  including a phone hotspot in the field:
  - `dnsmasq` on the scope gets the same name blocks as the router
    (ZWO/vendor names, `.cn`, the listed companies) for the scope's *own*
    lookups (`resolv.conf` points at local dnsmasq, upstream = the DHCP
    server) and for hotspot clients;
  - hotspot clients' DNS goes through scope dnsmasq, not straight to
    `8.8.8.8` as stock does;
  - an `iptables` OUTPUT/FORWARD reject list for the same address ranges.
- Removing `air_ble` closes the BLE firmware-delivery path, which a router
  block could never reach.
- New software must not phone home: BlueZ and the open daemons do not;
  package installs use a pinned non-China mirror or local `.deb` copies.
- Stage 6 re-runs the router's block checks plus the on-scope ones.

## 8. Staged on-scope tests (each needs the owner's OK)

All stages: run from `/tmp` or `/home/pi/ssnet`, log to
`/home/pi/ssnet/test-logs/`, never clear or rotate any log, never touch
firmware. The USB cable mode is the safety line: before any stage that can
drop Wi-Fi, confirm the cable path (scope `169.254.100.100` via the travel router or a
laptop) answers SSH. Rollback for every stage is listed with it.

| Stage | What | Who/where | Pass | Rollback |
|---|---|---|---|---|
| **0. Read-only inventory** | fw 4.27 file names (`wlan0.conf` vs `AP_2.4G.conf`), `sh_conf.txt` keys, running processes/users, `/proc/config.gz` or `/boot/config-*` BT options, `bluez` installed?, hashes of the Wi-Fi/BT firmware files, `iw list` (AP+station concurrency limits), rfkill list, ttyS0 owner, power-save state | remote, read-only | written inventory | none needed |
| **1. Shadow controller** | install `ssnetd` in observe-only mode: reads `wpa_cli` events and `iw` link, writes status.json, changes nothing; run a day beside the existing fallback/prefer units | remote | status matches reality across the owner's normal moves | stop + disable unit |
| **2. BlueZ bring-up (BT only)** | stop `air_ble` and `bsa_server` (stopping processes is pre-approved), `rfkill unblock`, `hciattach` at candidate bauds, `bluetoothctl show`, advertise a test name, connect from the workstation's dongle | remote, BT only (Wi-Fi untouched) | controller up, advertising seen | kill `hciattach`/`bluetoothd`, reboot restores stock BT |
| **3. Improv provisioning** | run `ssble`; from a phone browser, provision a *spare* test network (phone hotspot) into `ssnetd`'s list without switching to it; then a supervised switch | owner near the scope for the switch | scope joins the test network and returns the URL; returns to the home network | `net forget`; cable path |
| **4. Compat takeover of station + AP** | `ssnet-station`, `ssnet-ap`, drop-ins, dnsmasq blocks; retire `wifi-fallback`/`wifi-prefer-field` into `ssnetd` policy; then exercise the ZWO app: join Wi-Fi, hotspot connect, 2.4/5 GHz | owner with phone, cable connected | app screens still work; hotspot comes up within 60 s of station loss; no change to router block results | `ssnet-undo` (disables our units, removes drop-ins, re-enables the previous units); reboot = stock |
| **5. Resume and failure drills** | kill `ssnetd`; kill `wpa_supplicant`; wrong passphrase; out of range (walk away / router off); suspend + RTC wake and driver reload | owner at scope | always reachable via station or hotspot within 3 min | as stage 4 |
| **6. China-block re-check** | name and address tests from the scope and from a hotspot client, on the home network and a phone hotspot | remote + owner phone | all listed names fail, normal internet works | n/a |
| **7. Full-open (optional)** | `wpa_svr=0`, BSA kept from starting, a week of normal use | owner decision | no regressions the owner cares about | restore `sh_conf.txt` from its `.bak`, `ssnet-undo`, reboot |
| **8. Optional driver swap** | Freestar-style one-boot load of the open-source-built `bcmdhd` | owner at scope, cable connected | Wi-Fi up; else next boot loads the stock module | automatic (one-boot flag) |

## 9. Risks and rollback

| Risk | Mitigation |
|---|---|
| Scope lost on Wi-Fi after a change | cable mode first; hotspot watchdog independent of `ssnetd`; every stage reversible by `ssnet-undo` + reboot |
| ZWO scripts and our units fight over `wpa_supplicant`/`hostapd` | compat mode shares one daemon instance and the stock socket/service names; `ssnetd` stands back while a ZWO call is in flight; full-open stops ZWO's start through a settings value, not a file edit |
| Newer `wpa_supplicant` rewrites the config in a way stock rejects (Freestar saw `mesh_fwding=1` break stock) | we keep using the unit's own Debian 10 binaries; in compat, write-back keeps stock's file in stock's form |
| `hciattach` cannot wake the BT chip (missing GPIO/regulator step) | stage 2 is BT-only; if it fails, stock BT is restored by reboot and the design falls back to "BT off" (still meets the goals via hotspot + web page) |
| The ZWO app's BLE setup stops working | accepted in full-open; hotspot and LAN discovery unaffected |
| An app or firmware update re-enables ZWO's handling | the owner does not load stock updates; `ssnetd` reports drift instead of fighting it |
| Package install pulls from a blocked or China-hosted mirror | pinned mirror or local `.deb`s |
| Root filesystem is read-only by design | units and drop-ins go in `/etc` via the existing remount-rw/edit/remount-ro routine with `.bak` copies, or in `/home/pi` with a single symlink, owner's choice |

`ssnet-undo` (to be written with the code) disables and removes our units
and drop-ins, restores every `.bak`, re-enables the owner's previous Wi-Fi
units, and leaves ZWO files as they were (they were never edited).

## 10. Open questions for the owner

1. Is BLE needed at all day to day? If not, stage 2–3 could be "BT off"
   first (smallest attack surface), with Improv added later.
2. Hotspot policy default: `when-no-station` (recommended) or `always`?
3. Should compat mode keep the ZWO app's Wi-Fi screens working long term, or
   is full-open the goal for this unit?
4. Does reading ZWO's *shell* start-up scripts for behaviour (as the
   Freestar note did) count as clean? (Freestar's own rule says it does, for behaviour and data.) This design relies
   only on that note and our own observations, and we did not read the
   scripts ourselves.
5. Under Freestar, should the compat profile simply extend the existing
   `freestar-wifi.service` overlay, with `ssnetd` and BlueZ as new units?

## References

- Freestar (upstream, public): `docs/research/stock-host-contract.md`
  (lines 37–60, 83–98, 155–169, 237–248); `os/overlay/...` Wi-Fi units and
  `wpa-conf.sh`/`hostapd-conf.sh`; `os/overlay/usr/lib/freestar/wifi-firmware.manifest`;
  `tools/kernel/seestar-s50.config`; `tools/kernel/bcmdhd.lock`;
  `docs/research/deferred.md` (Bluetooth bypasses the front).
- Freestar: `docs/CAMERA_SPEC.md` (Bluetooth/BLE names), `docs/research/deferred.md`
  (Bluetooth bypasses the front; BLE firmware path).
- Improv Wi-Fi via BLE: https://esphome.io/components/improv_ble/
- BlueZ `hciattach_bcm43xx`: https://sources.debian.org/src/bluez/5.82-1.1/tools/hciattach_bcm43xx.c
