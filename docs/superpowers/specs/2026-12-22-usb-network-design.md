---
title: "CLEAN: USB cable networking under Freestar (design proposal, rev 3)"
date: 2026-12-22
status: DESIGN ONLY. Nothing in this document has been run under a Freestar boot.
---

# CLEAN: USB cable networking under Freestar (design proposal, rev 3)

_Proposed for Freestar as a general feature. The Freestar repo owner asked for
this on PR 6 ("yes, USB cable networking is wanted as a general Freestar
feature. It is a parity item with newer stock firmware"). It is also the
"stage U" safety line that the Wi-Fi/BLE design
(`2026-12-21-wifi-ble-open-stack-design.md`, 4.6) needs before any stage
that can drop Wi-Fi under a Freestar boot. Contributed from a second S50
(stock fw 4.27, rooted, not running Freestar), where the cable mode is in
daily use._

> **CLEAN** — clean-room compliant, handoff-ready. Provenance: (1) the
> Freestar note `docs/research/stock-host-contract.md` (the
> `/etc/usb_gadgets.sh` row, the `g_mass_storage file=p8` note and open
> question 11), Freestar's kernel config, overlay and `stock-world.sh`;
> (2) live observations on a second owner's unit (stock fw 4.27, rooted, not
> running Freestar): gadget swaps done by hand and by small scripts of our
> own, to a Windows laptop (RNDIS) and an OpenWrt router (`cdc_ether`),
> 2026-12-13 to 2026-12-21; (3) public Linux USB gadget, dhcpcd and systemd
> documentation. No disassembly, decompile, APK analysis or ZWO binary
> internals. Facts marked *[contract]* come from the Freestar note and are
> re-checked by observation in stage 0, as in the Wi-Fi/BLE design.

## What changed in rev 3 (the USB Ethernet note, PR 19)

`docs/validation/usb-ethernet.md` (two other S50s, 2026-12-28) was written after rev 2. It covers the other use of the port: the
scope as USB **host** for an Ethernet adapter (`deferred.md` D99). This design stays the **device** side: a cable to a computer or a
router.

| What the note found | Where it is answered |
|---|---|
| Stock 10.03 switches the port to host with `typec_mode: net` (the app's "Interface mode"); the kernel built from public source cannot | 1, 3, 5 |
| A host-mode adapter is also `usb0`, so the static stanza would take its DHCP away | 4.5, 7, 8 |
| The stock imager loads and removes `g_ether` on `usb_en_eth`, also on a Freestar unit's stock side | 1, 4.3, 7, 9 |

## What changed in rev 2 (review on PR 8)

| Review point | Where it is answered |
|---|---|
| The world may lose `/boot/Image` when the cable is plugged in (the imager unmounts p8 on plug-in, and with the node withheld it cannot remount) | 4.3: a bind guard restores the world's `/boot/Image` bind while network mode is on; stage 0 and stage 1 check a plug and unplug and album writes afterwards |
| `refresh-dev` cannot remove p8 (it only copies, `cp -an`) | 4.4: live "on" removes the world's p8 node explicitly (`stock-world.sh drop-images-dev`) |
| The "leave the node" fallback breaks goal 3 | 7: dropped; a misbehaving imager sends the design back for review instead |
| The check belongs in `copy_dev`'s p8 branch, not `excluded()` | 4.3, 8 |
| Persistent network mode hides the drive, so a computer cannot set `ssnet-off` | 4.1, 6 |
| Drive mode may leave p8 mounted read-write on the host while a computer has it too (the world's bind is a slave, so the imager's unmount does not reach the host) | 4.1 warning, stage 0 check; affects every flag written from a computer |
| Owner's answers: defaults 1 to 3 accepted | 10 |
| (new fact) the test router has no switchable USB power | 5 |

**Design only.** Every on-unit step in section 9 needs the owner's explicit
OK first.

---

## 1. Summary

The S50's USB-C port is on one controller (`ffd00000.dwc3`), which is a USB 2.0
device port here (stock 10.03 can also make it a host:
`docs/validation/usb-ethernet.md`, D99). As a device, stock uses it for one thing
at a time: the images
partition (p8) as a USB drive (`g_mass_storage file=<p8>`), or, when a flag
file `en_eth` exists, a USB network link (`g_ether`, `usb0` at
169.254.100.100) *[contract]*. Freestar today has only the drive: the
stock world's imager loads the mass-storage gadget on the p8 node the world
is given (`stock-world.sh copy_dev`), and nothing in `os/` brings up `usb0`. The
imager can still do so itself: `set_setting usb_en_eth` goes to it, and on a
Freestar unit's stock side `true` loaded `g_ether` (`usb0` with a link-local
address) and `false` removed it (`docs/validation/usb-ethernet.md`). That setting
is a third switch beside the two flag files; whether it writes `en_eth` is not
known.

Proposal: a host unit, **`freestar-usbnet.service`**, owns the choice. In
**network mode** it withholds p8 from the stock world (as `ttyS3` is
withheld), removes the mass-storage gadget, loads `g_ether` (RNDIS + CDC
ECM, both built as modules in Freestar's kernel) with fixed MAC addresses,
and gives `usb0` the stock address through a static `dhcpcd` stanza with no
gateway, so the default route stays on Wi-Fi. In **drive mode** (the
default) nothing changes from today. Wi-Fi runs in parallel in both modes.

## 2. What was observed (fw 4.27 unit, not under Freestar)

| Fact | How seen |
|---|---|
| A runtime swap works with no reboot: remove `g_mass_storage` and `usb_f_mass_storage`, load `g_ether`; Windows picks RNDIS by itself, Linux and OpenWrt use `cdc_ether` | live, 2026-12-13 and 2026-12-15 |
| Order matters: if mass storage is loaded again while `g_ether` holds the UDC, it stays loaded and unbound, waiting; remove mass storage **before** freeing the UDC, or it binds the moment `g_ether` goes | live, read-only inspection, 2026-12-21 |
| Every service that binds `0.0.0.0` answers over `usb0`; ping 1 to 3 ms; scp about 12 MB/s (Wi-Fi about 1.8 MB/s on that unit) | live |
| Unplugging the cable drops only `usb0`; Wi-Fi and running jobs carry on | live |
| A DHCP client running on all interfaces adds a second link-local address to `usb0`, and if the far side offers DHCP with a gateway, the default route can move to `usb0` | live; fixed there with `denyinterfaces usb0` |
| On cable plug-in in drive mode, the stock imager unmounts p8 and reloads the mass-storage gadget so the computer gets the drive | live, 2026-12-13/15 |
| A computer port is seen by the charger as SDP: input limited to 500 mA in either mode; a wall charger is not affected | charger registers, live |
| Gadget function modules present: ECM, ECM subset, RNDIS, mass storage, FunctionFS; no NCM, ACM or serial | live module list; Freestar's config matches (`USB_ETH=m`, `USB_ETH_RNDIS=y`, `USB_CONFIGFS_NCM` not set) |

## 3. Goals and non-goals

Goals
1. One command or one flag file puts the unit in network mode; removing it
   returns drive mode. Same behaviour after every boot.
2. Parity with stock: the same address (169.254.100.100/16) and the same
   meaning of the stock flag file, so guides and tools work on both boots.
3. **p8 is never exported over USB while the host writes it through
   another path in network mode,** and the gadget order of section 2 is
   always kept.
4. The cable never takes the default route or DNS: internet stays on Wi-Fi.
5. Safe failure: if `g_ether` cannot load, the unit is in drive mode, as
   today.

Non-goals
- No composite gadget (network plus drive together): exporting p8 to a
  computer while the host has it mounted is the corruption case.
- No NCM, serial console or new kernel options.
- No internet sharing or routing over the cable.
- No USB host mode: an Ethernet adapter on the scope is D99.
- Charging over a computer port is out of scope (section 2: 500 mA cap).

## 4. Design

### 4.1 Mode flag

| Flag | Meaning |
|---|---|
| `/home/pi/en_eth` or `/boot/Image/en_eth` | network mode at boot, **the same files stock honours** *[contract]*, so the unit behaves the same on a stock and a Freestar boot (owner question 1) |
| `usbnet` in `/home/pi/freestar/try-open` | network mode for one boot only (Freestar's existing one-boot pattern, consumed by `early-modules.sh`) |
| `/run/freestar/usbnet` | written by the unit when network mode is actually up; everything else (the world's `/dev`, status) follows this file, not the flags |

`/boot/Image/en_eth` can be created from any computer while in drive mode.
It cannot be removed that way once in network mode, because the drive is
then not exported: removal is over SSH (cable or Wi-Fi). Hence the one-boot
`try-open` route for the first use.

**Warning, older than this design: flags written from a computer.** In
drive mode the imager exports p8 while the host may still have it mounted
read-write (the world's `/boot/Image` bind is a slave, so the imager's
unmount on plug-in reaches only the world, not the host). If so, a file
the computer writes (`en_eth`, or the Wi-Fi/BLE design's `ssnet-off`) may
not be seen by the host, and the host's next write may damage it. Stage 0
checks whether the host keeps p8 mounted while it is exported. Until that
is settled, set these flags over SSH, and treat a flag written from a
computer as unreliable under Freestar. A fix (the host unmounting p8 while
it is exported) is a separate change.

### 4.2 `freestar-usbnet.service`

Oneshot, `RemainAfterExit=yes`. `After=freestar-early-modules.service
home-pi.mount boot-Image.mount`, `Before=freestar-stock-world.service`, so
the world is always built after the decision.

Start, only if a flag of 4.1 is present:
1. remove `g_mass_storage` and `usb_f_mass_storage` if loaded (at this
   point in boot they should not be; checked anyway);
2. load `g_ether` with `dev_addr` and `host_addr` derived from the unit's
   serial number (locally administered, stable, so a computer keeps one
   adapter and its settings across plugs);
3. wait up to 5 s for `usb0`;
4. on success write `/run/freestar/usbnet`; on any failure remove
   `g_ether` again and exit 0 with a journal line: drive mode, as today.

Stop: the reverse (4.4).

### 4.3 Keeping the drive off while in network mode

While `/run/freestar/usbnet` exists, `stock-world.sh copy_dev` skips the
p8 node in its p8 branch (the place that adds it today; `excluded()`
already rejects `mmcblk*` and is bypassed there). The imager then cannot
load the mass-storage gadget on p8, so it can neither take the UDC back nor
wait on it. It can still remove `g_ether` when `usb_en_eth` is set false, which
would drop the cable link; stage 0 records what it does, and until then the
setting is left alone in network mode. A missing node was already seen under Freestar: before p8 was
given to the world, the imager's `insmod g_mass_storage` failed with `-2`
and nothing else broke (`docs/validation/userspace.md`, boot #3).

**The world's `/boot/Image` across a plug-in.** On stock the imager unmounts
p8 when a cable is plugged in, and on the fw 4.27 unit it does so even with
the network gadget loaded. Under Freestar that unmount removes only the
world's bind, and with the node withheld the imager cannot mount p8 again,
so its writes would land in the world's RAM overlay and be lost at stop.
So, while `/run/freestar/usbnet` exists, `freestar-usbnet` runs a **bind
guard**: once a second it checks that the world's `/boot/Image` is a mount
point, and if not, binds the host's `/boot/Image` there again (the same
`bind` + `--make-slave` as `stock-world.sh`) and logs it. Writes the imager
makes inside that second can be lost; under the camera hand-over, frames
are written by Freestar's daemons through the host's own mount and are not
affected. Stage 0 records what the imager does on a plug and unplug; stage
1 checks album writes after both.

`tools/tests` gains wiring tests for `copy_dev` (flag present: no p8 node;
absent: p8 node present, today's behaviour) and for the guard (a missing
bind is restored, a present one is left alone).

### 4.4 Live switching

`freestar usbnet on|off|status` for use without a reboot:
- **on:** the computer must eject the drive first (the command says so and
  waits for confirmation in interactive use); write the flag for this boot
  (`/run/freestar/usbnet.want`), remove the world's p8 node explicitly
  (a new `stock-world.sh drop-images-dev`; `refresh-dev` only copies, with
  `cp -an`, and never deletes), then run the unit's start steps and the
  bind guard.
- **off:** remove `g_ether`, `usb_f_rndis`, `usb_f_ecm`, `usb_f_ecm_subset`,
  `u_ether`; stop the bind guard; remove `/run/freestar/usbnet`; give the
  p8 node back to the world (`refresh-dev`). Whether the imager then reloads the drive by itself, or needs a
  cable re-plug, is checked in stage 2; a reboot always gives drive mode
  when no flag remains.

Owner question 3 asks whether live switching is wanted at all, or boot-only
is enough; by default it is built after boot-time mode has passed stage 2.

### 4.5 Address and routes

In network mode `dhcpcd` gets a stanza like `uap0`'s:

```
interface usb0
	static ip_address=169.254.100.100/16
	nogateway
	noipv4ll
	noipv6
	nodhcp
```

**This stanza must apply only while `g_ether` provides `usb0`.** A host-mode
Ethernet adapter is also `usb0` (`docs/validation/usb-ethernet.md`) and needs
DHCP and a gateway, which the stanza turns off. So it does not go in the fixed
`/etc/dhcpcd.conf`: proposed, the unit gives `dhcpcd` a configuration under
`/run` that has the stanza only in network mode, and runs `dhcpcd -n` after a
live switch.

The port is one or the other, so network mode and `typec_mode: net` (D99)
exclude each other. Proposed default when both are set: network mode wins,
because it is the recovery route (stage U).

No gateway and no DNS from the cable, so the default route and resolver stay
on Wi-Fi. The computer uses link-local autoconfiguration or a static
address in 169.254.0.0/16 (owner question 2: offer DHCP on `usb0` instead).

### 4.6 What is unchanged

Drive mode is today's behaviour in every detail. `sshd`, the front, Samba
and the file server already listen on all interfaces, so they answer on
`usb0` with no change; nothing new listens.

## 5. What it covers, and what it does not

- **Cable to a router's USB port: covered.** A router that has the RNDIS or
  CDC ECM host driver (OpenWrt: `kmod-usb-net-rndis`,
  `kmod-usb-net-cdc-ether`) sees the scope as a network adapter; give that
  interface a static address in 169.254.0.0/16 on the router. Seen on the
  fw 4.27 unit with an OpenWrt travel router: 1 to 3 ms, and the router's
  own wired or wireless network then reaches the scope through it (routing
  or NAT on the router is the router's business, not this design's). Power
  through such a port is a computer-style port: 500 mA (section 2).
- **A USB Ethernet adapter plugged into the scope: not covered** (D99). The
  scope has to be the USB host. Stock 10.03 does this with an adapter that has
  its own power, and the unit keeps charging. The kernel built from public
  source has the adapter drivers and `USB_DWC3_DUAL_ROLE=y`, but no way was
  found to force the port to host: writing `host` to debugfs changes nothing
  (`docs/validation/usb-ethernet.md`).
- **Remote power on/off: not covered.** On the fw 4.27 unit a cable plug-in
  or unplug can wake the scope from suspend, but Wi-Fi does not come back
  after resume today, whether a router can switch its USB port's power is
  device-specific, and whether the cable link survives a wake is untested.
  The OpenWrt travel router used in the cable tests has no switchable USB
  power (no USB regulator or GPIO in its public device tree, nothing in
  `/sys/class/gpio`, `/sys/class/leds` or `board.json`; its one unlabelled
  output pin is an SPI chip select). A switched mains plug on the charger
  is the route that works there. Deferred (D102).

## 6. Relation to the Wi-Fi/BLE design

This is stage U there: no stage that can drop Wi-Fi runs under a Freestar
boot until stage 2 below has passed. It does not depend on that design.

While network mode is persistent the drive is hidden, so that design's
`ssnet-off` cannot be created from a computer; recovery is SSH over the
cable (`freestar net unconfirm`, or writing `ssnet-off` on p8 from the
scope itself). The warning in 4.1 also applies to `ssnet-off` in drive
mode.

## 7. Risks

| Risk | Mitigation |
|---|---|
| Unit stuck in network mode with Wi-Fi also broken | first use is a one-boot `try-open`; the persistent flag is a deliberate owner choice; Wi-Fi runs in parallel; Freestar's release rollback and USB recovery are unchanged |
| Drive exported while the host writes p8 | no composite gadget; p8 withheld from the world in network mode; mass storage removed before the UDC is freed |
| Default route or DNS moves to the cable | static stanza, `nogateway`, `nodhcp` |
| Computer sees a new adapter each plug | fixed MAC addresses from the serial number |
| The imager misbehaves without the p8 node | stage 0 observes it; a missing node is already known to fail only the gadget load (4.3). If worse is seen, network mode stays off and the design comes back for review; leaving the node is not a fallback, because mass storage would then wait unbound and bind the moment `g_ether` goes |
| The cable stanza takes DHCP from a host-mode adapter (also `usb0`) | the stanza is given to `dhcpcd` only in network mode (4.5); a wiring test for both cases |
| `usb_en_eth: false` removes `g_ether` under the cable link | stage 0 observes it (4.3) |
| The world loses `/boot/Image` on a plug-in | bind guard (4.3); checked in stages 0 and 1 |
| A flag written from a computer is missed or damaged | 4.1 warning; flags over SSH until stage 0 settles it |

## 8. Tests

- Host (`tools/tests`, written first): the unit file's ordering and
  conditions; the `dhcpcd` stanza, present in network mode and absent otherwise; `copy_dev` with and without
  `/run/freestar/usbnet`; the bind guard; the start script with a fake `modprobe` (failure
  leaves drive mode, order of removals).
- Unit: section 9.

## 9. Staged on-unit tests (each needs the owner's OK)

| Stage | What | Pass | Rollback |
|---|---|---|---|
| **0. Read-only, Freestar boot** | who loads mass storage and when; module list; UDC state; what the imager does on a cable plug and unplug (unmounts, gadget reloads, its log); **whether the host keeps p8 mounted while it is exported** (4.1 warning); what `usb_en_eth` true and false do to the gadget | written notes | none |
| **1. One boot, network mode** | `usbnet` in `try-open`, reboot; SSH over `usb0` from a Linux and a Windows computer; Wi-Fi and default route unchanged; imager running; unplug and re-plug the cable, then check the bind guard restored the world's `/boot/Image` and album writes land on p8 | all of these | next boot is drive mode by itself |
| **2. Back to drive, and live switch** | reboot with no flag: drive appears, exFAT clean; then `freestar usbnet on` / `off` live (if wanted) | drive back; no unbound gadget left | reboot |
| **3. Stock flag** | `/boot/Image/en_eth` from a computer (only after stage 0 shows that is safe, 4.1; else over SSH); boot Freestar, then stock: both in network mode | same address on both | remove the flag over SSH |

Record results in `docs/validation/usb-network-on-unit.md`, and update
`docs/STATUS.md`, `os/README.md` and `docs/unit-status.md` as the
conventions require.

## 10. Questions for the owner

The owner accepted the defaults for questions 1 to 3 on PR 8; question 4
is open.

1. Honour stock's `en_eth` flag files (parity, same behaviour on both
   boots), or use a Freestar-only name such as `/home/pi/freestar/usbnet`?
   Default: honour `en_eth`.
2. DHCP for the computer on `usb0` (one lease, no gateway, no DNS), or
   link-local and static only, as stock? Default: as stock.
3. Live switching (`freestar usbnet on|off`), or boot-time only? Default:
   boot-time first (4.2), live switching (4.4) built only if wanted.
4. **Open:** which newer stock firmware behaviour is "parity" meant to
   match (a setting in the app, a different address, NCM)? This design
   matches fw 4.27's flag-file behaviour. The app's "Interface mode: Ethernet"
   on 10.03 is a different feature, the adapter of D99.
