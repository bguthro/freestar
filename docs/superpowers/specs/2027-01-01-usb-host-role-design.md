# A USB-C Ethernet adapter under Freestar (D99)

## Why

Stock's "Interface mode: Ethernet" puts the unit on a wired network through a USB-C Ethernet adapter that has its own power. Under
Freestar the port never becomes a USB host. Cause and evidence: `../../validation/usb-ethernet.md`.

## Goal

With a powered adapter on the port, Freestar can make the port a host on request and return it to a device, with no reboot. The app's
switch does it, and the choice is kept across reboots.

Not goals: guessing from the cable that the port should be a host; routing rules for the wired link
(`dhcpcd` takes the interface, as on stock).

## Approaches

1. **A kernel patch: a role written to the controller's debugfs `mode` is obeyed** (chosen by the owner). Nothing changes until something
   writes it.
2. The device-tree property `firefly,force_set_dr_mode`: no code, but it turns the controller's runtime power management off for good,
   and the device tree in `boot` is ZWO's, which we do not edit.

## Part 1: the kernel (patch 0006)

The controller is `rockchip,rk3399-dwc3`, so roles change in `__dwc3_set_mode`'s runtime path, which acts only on the PHY's cable
detection. The patch, in `drivers/usb/dwc3`:

- a write of `host` to `mode` is remembered, and holds against cable events until `device` or `otg` is written;
- a role written while the other one is connected tears the controller down as an unplug does, then brings it up in the role asked for;
- a controller already torn down is not torn down again;
- with nothing ever written, every path behaves as before.

Failure: a kernel that does not boot or confirm is rolled back by the updater. A role switch that hangs the unit needs a power cycle, which
also forgets the role, because the kernel keeps nothing.

## Part 2: the setting (built after the adapter was made to work by hand, `../../validation/usb-ethernet.md`)

Changed from the first draft: the owner's plain adapter works with the unit powering it, so that is a goal now, and `freestar-system` (user
`pi`) cannot do the root work.

`freestar-usbnet` (`os/overlay/usr/lib/freestar/usbnet.py`, root, enabled at boot) owns `typec_mode` (`"file"` or `"net"`), keeps it in
`/home/pi/freestar/typec_mode` and applies it at boot. `"file"` at boot touches nothing. In `"net"` it turns the PHY's ID pull-up off, writes
`host`, and powers the port from the charger chip's boost: only while a device is there (an empty port gets 5 s every 30 s) and never while
outside power is on the port. The front sends the app's `set_setting {"typec_mode"}` there and puts the value into `get_setting` and
`get_device_state`, as for the Alpaca switch.

Also: kernel patch 0007 (USB2 link power management off under a written host role) and `arp_ignore=1`, `arp_announce=2` for all interfaces
(Wi-Fi otherwise drops its address with both links on one network). The ID pull-up is written from the service, not by a kernel patch: the
PHY driver also takes the host path on cable detection, where a pull-up left off would hide the unplug.

Known limits: while the port is powered the unit does not charge; no low-battery cut-off; the file-transfer gadget is left loaded.

## Checks

- Host: the patch applies and builds; tests read the patch for the behaviors above.
- On the unit, with a powered hub that has Ethernet: write `host`; the adapter enumerates and gets an address; Wi-Fi stays up; the unit
  keeps charging; write `device`; the port returns to device. Reboot: the port is a device again.
- Not checkable here: USB file transfer to a computer after a round trip (needs the port on a computer).
