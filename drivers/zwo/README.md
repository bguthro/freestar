# Open drivers for the Seestar S50

The Seestar's software includes a handful of Linux kernel drivers. These
are the small pieces of code that let the operating system talk to the
scope's hardware: the camera, the focuser motor, the dew heater, the power
LED, the compass. ZWO ships some of these drivers only as compiled files,
without their source code, even though they run inside the GPL-licensed
Linux kernel.

The drivers in this folder are **open-source replacements** for those
closed versions. Each one does the same job as ZWO's driver and presents the
same interface to the software above it, so ZWO's own programs on the scope
work with ours unchanged. The aim is a Seestar whose kernel can be built
entirely from source anyone can read, fix and improve.

> **Not associated with ZWO.** These drivers are written independently by
> the Freestar project. They are not ZWO's code and are not affiliated with,
> endorsed by, or supported by ZWO. "Seestar" and "ZWO" are trademarks of
> their owners, used only to say which hardware the drivers are for.

## How they were written

We didn't copy ZWO's code. For each closed driver, one person studied how it
behaves (what it does, how programs talk to it, what it does to the hardware)
and wrote that down as a plain-language specification in
[`docs/specs/drivers/`](../../docs/specs/drivers/). The drivers here were then
written from those specifications, public chip datasheets and public GPL
kernel source, never from ZWO's files. This is known as a "clean-room"
approach.

Two of the drivers (`imx462` and `video_rkcif`) are Rockchip's public GPL
drivers with ZWO's changes made again from the specification. The others are
written from scratch.

## What each driver controls

| driver | the hardware it controls | how it was made |
|---|---|---|
| [`imx462`](imx462/) | The **camera sensor**: the Sony IMX462 chip that takes the pictures. It sets the exposure, gain, frame size and frame rate, and turns streaming on and off. | Rockchip's public driver, with ZWO's changes rebuilt from the spec |
| [`video_rkcif`](video_rkcif/) | The **camera capture interface**: the part of the processor that receives image data from the sensor over its MIPI link and hands each frame to software. | Rockchip's public driver, with ZWO's changes rebuilt from the spec |
| [`eaf`](eaf/) | The **focuser motor**: a stepper motor, moved by sending exact numbers of pulses on its control pins. The focusing logic itself (positions, limits, speed) is in ZWO's software; the driver produces the pulses. | written from the spec |
| [`pwm_gpio`](pwm_gpio/) | A set of **general-purpose control lines**, including the **dew heater** (switched on and off rapidly to set its power), the enable line for the **mount controller** (a separate chip that runs the mount), and the **reset button** input. | written from the spec |
| [`pwrled_gpio`](pwrled_gpio/) | The **power-button LED**: red, green, yellow (red and green together) or blue, lit steady, blinking or "breathing". | written from the spec |
| [`zwo-beeper`](zwo-beeper/) | A **buzzer**, played as patterns of beeps. The S50 tested so far doesn't have one (other Seestar models do), so this driver has been built and tested only on a computer. | written from the spec |
| [`ak09915`](ak09915/) | The **compass**: a 3-axis magnetometer on the scope's internal I²C bus, which the scope uses to find north. | written from the spec |

`include/` holds a few headers the drivers share, and `tests/` holds tests
that check each driver's logic on an ordinary computer.

## Status

These drivers are experimental. Each one has been checked on one S50
(details in
[`docs/validation/open-drivers.md`](../../docs/validation/open-drivers.md)):

- **`imx462` and `video_rkcif`:** under Freestar, these load by default in
  place of ZWO's.
- **`eaf`, `pwm_gpio` and `pwrled_gpio`:** each was swapped in for ZWO's
  version on a running scope and worked the same. They are not yet loaded by
  default.
- **`ak09915`:** tested on a computer only. Under Freestar it can be
  tried by hand in place of ZWO's; it has not run on a scope yet.
- **`zwo-beeper`:** tested on a computer only (see the table above).

## Building

The drivers build against the Seestar kernel with
[`tools/kernel/build-zwo-drivers.sh`](../../tools/kernel/build-zwo-drivers.sh);
see [`tools/kernel/README.md`](../../tools/kernel/README.md). The host tests run
with `make -C drivers/zwo/tests`.

## License

GPL-2.0-only, like the Linux kernel they run in. See
[`LICENSES/GPL-2.0-only.txt`](../../LICENSES/GPL-2.0-only.txt).
