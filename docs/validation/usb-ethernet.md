# A USB-C Ethernet adapter: what stock does, and what Freestar lacks (2026-12-28)

OBSERVED on two S50s of a contributor (not the maintainer's unit), read over SSH: one on Freestar under the hand-over (the project's
kernel, stock side 6.70), one on stock firmware 10.03. Only kernel log lines, sysfs and debugfs values, setting names and codes were
read. One setting was written on each unit, as noted. Nothing here is built yet (`../research/deferred.md`, D99).

## What the app does

The app has a switch "Interface mode": Transfer (the default: the port is a USB device, for copying files to a computer) or Ethernet
(a USB-C to Ethernet adapter on the port). The app's text says the Seestar cannot power the adapter: it needs a power source of its own.

- The switch sends `set_setting {"typec_mode": "net"}` (read with the session recorder, names only). `get_setting` on 10.03 has
  `typec_mode`, `"file"` or `"net"`.
- `usb_en_eth` is a different, older setting: set true on the 6.70 stock side it loads the Ethernet **gadget** (`g_ether`, an interface
  `usb0` with a link-local address): the unit as a network device for a computer on a USB cable. It does not make the port a host. Set
  back to false, the interface goes; the file-transfer gadget was not seen to come back before a reboot.

## The working case: stock 10.03

Adapter: a Realtek 2.5G one (USB ID `0bda:8156`), on a powered connection, with the unit charging through the same port.

| | Before the switch | After `typec_mode: net` |
|---|---|---|
| Kernel log | | `dwc3 ffd00000.dwc3: Force mode: HOST`, `Starting force role switch from 2 to 1`, `Force: tearing down device`, `Force: initializing host`, an xHCI host on two new buses, `Force: Host mode ready` |
| `/sys/kernel/debug/ffd00000.dwc3/mode` | `device` | `host` |
| `/sys/class/extcon/extcon0/state` | `USB=1 USB-HOST=0 USB_VBUS_EN=0` | `USB=1 USB-HOST=0 USB_VBUS_EN=1` |
| The adapter | not seen | a high-speed (480 Mb/s) device, bound by `cdc_ncm`, interface `usb0`, link up at once |
| Gadget | `g_mass_storage` loaded | unloaded |
| Address | Wi-Fi only | `usb0` got an IPv4 address from the running `dhcpcd -q -b` within about a minute, with a default route of a lower metric than Wi-Fi's (206 against 304); Wi-Fi stayed up |

The setting is kept: after a reboot the same `Force mode: HOST` lines came 12.7 s into the boot, with no adapter plugged in, and the
gadget was left pending (`couldn't find an available UDC`). No stock script names `typec_mode`; stock's `dhcpcd.conf` has its `eth0`
lines commented out and needs none for `usb0`.

Without its own power the adapter is not seen at all (tried on the Freestar unit only: `USB_VBUS_EN=0`, nothing in the kernel log).

## Under Freestar (release of main at `d1c673b`, hand-over on, stock side 6.70)

- The app's switch is answered `109 unexpected param`: `set_setting` with `typec_mode` goes to the stock imager, and stock 6.70 does
  not know the member (the same answer to a direct call on loopback; its `get_setting` has `usb_en_eth` only). What a stock side of
  10.03 would do under the hand-over was not seen.
- With the powered adapter plugged in, the port stays a device: `USB=1 USB-HOST=0 USB_VBUS_EN=0`, the unit charges, nothing is
  enumerated.
- `echo host > /sys/kernel/debug/ffd00000.dwc3/mode` changes nothing: the file still reads `device`, no line in the kernel log, no
  host controller.

## Why: the two kernels

Both are 4.19.111 with the same built-in USB network drivers (`cdc_ncm`, `cdc_ether`, `r8152`, `asix`, `ax88179_178a`, `lan78xx`
among them), so the adapter itself needs nothing new.

| | The project's kernel | Stock 10.03's |
|---|---|---|
| `/proc/version` | built by the project from the public tree (`kernel-source.md`) | ZWO's build, `#3`, 2026-07-30 |
| Role code in `kallsyms` | the cable-detection path (`dwc3_drd_notifier`, `rockchip_usb2phy_otg_sm_work`), `dwc3_mode_write` | the same, and a separate `dwc3_set_mode` |
| `Force mode` lines | never | on the switch and at boot |

No `dr_mode` property was found in either unit's device tree. The reading: the forced switch to host is ZWO's change to the dwc3
driver in a kernel newer than the one the project's build was matched against, and it is not in the public source. Not proven: that
the stock imager writes the debugfs `mode` file (the log lines and the file's value fit it; the write itself was not watched).

## What Freestar would need

1. A way to force the port's controller to host in the kernel build: a change of the project's own in the dwc3 role code, or a
   device-tree choice if one does it.
2. `typec_mode` owned by `freestar-system` (get, set, applied at boot), and the gadget taken away while the port is a host.
3. Nothing for the address, if `dhcpcd` is left to take every interface as it does now.

Not looked at: the S30; an adapter of another chipset; how the charger behaves in host mode beyond "it kept charging"; whether
anything on the unit should be bound to the wired interface only.

## Why the port stays a device under Freestar (2027-01-01, maintainer's unit)

A powered USB-C hub with an Ethernet port was attached: the port stayed a device and the unit charged through it. Writing `host` to the
controller's debugfs `mode` again changed nothing and logged nothing. The cause, read in the public source (`drivers/usb/dwc3/core.c`):
the device tree names the controller `rockchip,rk3399-dwc3` as well, which selects the runtime-PM role path (`en_runtime`). With a cable
present and the controller connected as a device, that path returns unless the PHY's cable detection says host (`USB-HOST`), which it
does not with this hub. So the kernel is already dual-role with xHCI, and the request is dropped, not unsupported. Either of these should
let it through (neither tried): a change of the project's own in that path, or the device-tree property `firefly,force_set_dr_mode`, which
turns the runtime path off.

## With patch 0006 (2027-01-01, release 0.5.0-68)

Seen, with the powered hub attached and Wi-Fi as the link:

- `host` written to `mode`: the controller becomes a host (xHCI, two buses), the role holds through an unplug and replug, and `device`
  returns it. The unit kept charging and Wi-Fi stayed up.
- No device appeared on the port, also after a replug: the root port reads powered, not connected, and the kernel logs nothing.
- The PHY driver (`phy-rockchip-naneng-usb2.c`) turns the OTG ID pull-up off only when it starts in host mode, not on a runtime switch.
  Turned off by hand (GRF `0x10230` bit 11) the PHY reads itself as host (`utmi_iddig` 0) with `bvalid` 1. Still no device, after a
  restart of the host controller and another replug.
- The scope drives no VBUS: the OTG port has no `vbus` supply in the device tree. A plain USB-C Ethernet adapter, with the port a host,
  stayed dark and the PHY read no `bvalid`.

Not known: whether the hub waits for a USB Power Delivery data-role swap, which the unit has no controller to make; whether any device
enumerates on this port as a host. Stock 10.03 was not run on this unit.

## A plain adapter enumerates and gets an address (2027-01-01, release 0.5.0-68)

A plain USB-C Ethernet adapter (Realtek `0bda:8153`), no outside power, set up by hand:

1. The charger chip (bq25890) in boost mode (register `0x03` bit 5): 5.0 V on the port, no boost fault. **The unit can power an adapter**;
   the kernel just never asks it to.
2. The PHY ID pull-up off, and `host` written to `mode`.
3. With Linux's defaults the adapter enumerated and dropped about twice a second (`disabled by hub (EMI?)`). With USB2 link power
   management off (`usbcore.quirks=0bda:8153:k`), and in a second run with `usbcore.autosuspend=-1`, it stayed: `r8152` bound, carrier
   on, and `dhcpcd` got a lease. A higher boost current limit and the PHY's calibration made no difference.
4. **Wi-Fi then lost its address.** Both links were on the same network, the kernel answered ARP for the Wi-Fi address on the wired
   interface, and `dhcpcd` dropped it as a conflict. The unit kept running; it needed a power cycle to be reached, and came back on a new
   Wi-Fi address. Likely cure, not tried: `arp_ignore=1` and `arp_announce=2`.

The powered hub showed no device even with steps 2 and 3's host setup; not explained (a USB Power Delivery data-role swap is a guess).

Run again with all of it together (boost, ID pull-up off, `host`, `usbcore.quirks=0bda:8153:k`, `arp_ignore=1`, `arp_announce=2`), 3
minutes: a gigabit link, no port errors, Wi-Fi and the wired address both answered pings with no loss, and SSH worked over the cable.
With `autosuspend=-1` alone instead of the quirk the adapter dropped again (73 port errors in a minute), so **link power management is the
cause** and the quirk the cure; the second run above probably still had the quirk from the first. A general setting is still needed (the
quirk names one adapter).

## The hub, powered by the unit (2027-01-01)

The USB hub with its charger unplugged, on the port, with the same steps as the plain adapter: no device appeared. The charger chip reported a
boost fault at its default limit (0.75 A), and again at 1.4 A. Higher limits were not tried. With its own charger the hub shows nothing either
(above), so **this hub does not work with the unit**.

The boost limit stays at the chip's 0.75 A in `freestar-usbnet`: a plain adapter fits within it.

## The app's switch (2027-01-01, release 0.5.0-74)

The plain adapter on the port, then "Interface mode: Ethernet" set in the app: `freestar-usbnet` logged `mode net`, the adapter enumerated,
the link came up at 1000 Mb/s with no port errors, and it got an address. Both addresses answered pings with no loss and SSH worked over the
cable. Wi-Fi stayed up.

Then switched to Transfer and back to Ethernet in the app (both logged), and restarted the unit: the stored `net` was applied at boot, the
adapter came up at 1000 Mb/s with no port errors, beside Wi-Fi.

Then the adapter was swapped for a charger, the setting still `net`: the port stayed a host, the boost off, and the battery charged
(about 1.35 A into the cell at 88 %).

## After switching back to file transfer (2027-01-02)

The owner switched the app back from Ethernet to file transfer mode and saw the unit's files on a computer over USB-C.

Not done, closed with D99: a low-battery cut-off while the port is a host, and the powered hub, on which no device enumerated.
