# `pwrled_gpio`: power-button LED patterns

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](README.md)).

## Sources

| build | file | sha256 | `.modinfo` |
|---|---|---|---|
| all models, packages v2.6.1–v3.5.0 (unchanged), and the 7.75 unit | `iscope/others/pwrled_gpio.ko` | `432c7108f678…` | licence GPL, author "wpf", description "GPIO_TEST Driver", vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8` |

Provenance (READ, DWARF): one source file, `pwrled_gpio.c`
(`…/zwo/sdk/pwrled_ko/`). Consumers: `zwoair_imager` v3.5.0 (decompiled) and
the `flash_power_led` helper (strings and disassembly).

## Purpose and hardware

The driver drives three LED lines in one of four **colour groups** and one of
three **patterns** (steady, blink, breathe), chosen by writing a number to a
character device (READ). On the S50 the lines are (pins from
[observations](observations-2026-12.md#pwrkeyled-compatible--zwopwrkeyled-driver-pwrled_gpio)):

| group | lines driven | S50 pin | lights (OBSERVED 2026-12-02) |
|---|---|---|---|
| A | Linux GPIO 85 | GPIO2_C5 | power LED **red** |
| B | Linux GPIO 86 | GPIO2_C6 | power LED **green** |
| A+B | 85 and 86 together | | power LED **yellow/orange** (red + green) |
| C | Linux GPIO 87 | GPIO2_C7 (DT active-low) | power LED **blue** |

The driver uses the **fixed Linux GPIO numbers 85, 86 and 87**, not the order
of the DT list (READ). It writes **raw** levels: "on" is raw high on all three
lines, including 87, even though the DT marks 87 active-low (READ). All three lines drive one RGB power LED, and raw high lights each
colour, including blue on line 87: the DT's active-low flag on 87 does not
describe the LED's polarity (OBSERVED 2026-12-02, below).

## Loading

Module `pwrled_gpio`, no parameters. Loaded by `/etc/rc.local` after `eaf`
(OBSERVED 2026-12-02). Platform driver for `compatible = "zwo,pwrkeyled"`
(the node name is `pwrkeyled`) (OBSERVED; driver name READ).

## Device-tree binding

Evidence for this section: READ, `pwrled_gpio.ko` `432c7108…`, `pwrled_misc_dev_probe`.

| property | meaning |
|---|---|
| `compatible = "zwo,pwrkeyled"` | |
| `gpios` | the LED lines. Each is requested as an output. Probe fails with `-EINVAL` if the property is missing or empty (READ) |

Probe (READ):
- Each listed line is driven to its **asserted** level: raw high if
  active-high, raw low if active-low. Lines that can't be requested are
  skipped.
- The initial mode reported by read is set from the last active-high line among
  85/86/87: 85 gives mode 1, 86 gives mode 2.
- The misc device is registered **before** the DT checks, so `/dev/pwrled-misc`
  exists even when probe fails.

An open driver should take the lines from the DT by position (index 0 = group
A, 1 = group B, 2 = group C) rather than hard-coding numbers, and register the
device only on success.

## Userspace interface

### Device node

`/dev/pwrled-misc`, misc, dynamic minor (54 observed), mode `0666`; not held
open at idle (OBSERVED). open and release do nothing (READ). No ioctl and no
sysfs.

### write

Evidence for this section: READ, `basic_write`.

The payload is a decimal command, compared as an **exact string**. A trailing
newline makes it invalid, so `echo -n` is required (READ). A payload longer
than 20 bytes is rejected with `-EFAULT`.

| command | group | pattern |
|---|---|---|
| `0` | — | all three lines low (off) |
| `1` / `2` / `3` | A / B / A+B | steady on |
| `4` / `5` / `6` | A / B / A+B | blink |
| `7` / `8` / `9` | A / B / A+B | breathe |
| `10` / `11` / `12` | C | steady / blink / breathe |

On every write, any running blink or breathe timer is stopped first. For a
valid command the previous group's lines are switched off, then the new
pattern starts, and the write returns its length. Any other string returns
**`-EFAULT`** (not `-EINVAL`). In that case the timer is stopped but the lines
are left as they were, and read reports 0 (READ).

### read

Evidence for this section: READ, `basic_read`.

The driver fills the caller's buffer with the current command number as
decimal text (up to 20 bytes) but **returns 0** (READ). Tools that honour the
return value, such as `cat`, therefore see nothing. ZWO's helper reads the
buffer anyway. An open driver should return the text length, since a correct
reader doesn't depend on a zero return.

## Behaviour

Evidence for this section: READ, `basic_write`, `my_hrtimer_callback` (initial values from `.data`/`.bss`), `pwrled_misc_dev_remove`.

- **Steady:** the group's lines are driven high.
- **Blink:** 1 s on, 1 s off, starting 1 ms after the write (READ, timer
  constants).
- **Breathe:** a 1 kHz software PWM on the group's lines, using a relative
  monotonic hrtimer (READ):
  - the on-time starts at 0 and moves in **10 µs** steps every **25** periods,
    up to the full 1 ms and back down;
  - so one breath is about 2.5 s brighter, then 2.5 s dimmer (INFERRED
    arithmetic);
  - at the ends of the ramp, one phase of the period is zero length.
- All patterns are mutually exclusive; only one group is lit at a time.
- Module removal deregisters the device (READ). It doesn't explicitly stop a
  running timer (**unresolved** whether that is safe; an open driver must
  cancel it).

### Observed on the unit (2026-12-02)

Firmware 7.75. Each command 1–12 was written to `/dev/pwrled-misc` (no
newline) for 10–12 s while the line levels were sampled every 50 ms from
`/sys/kernel/debug/gpio`, and a person watched the LED. Then `0`, and finally
the imager's style was restored. (OBSERVED)

- **Before the test** the buffer filled by `read` held `2` (steady green),
  written by `zwoair_imager` at idle, and the `read` call returned 0, as
  described above.
- **Steady (1, 2, 3, 10):** the group's lines high for the whole window, the
  other lines low.
- **Blink (4, 5, 6, 11):** the group's lines high for about half the samples
  and low for the other half (≈ 1 s on, 1 s off by eye).
- **Breathe (7, 8, 9, 12):** about half high and half low at 50 ms sampling
  (expected for a 1 kHz PWM sampled slowly); by eye a slow fade up and down.
- Colours as in the [table](#purpose-and-hardware): A red, B green, A+B
  yellow/orange, C blue. Only one group lit at a time.
- The stock conformance run the same day (`pwrled_conf.py`, see
  [open-drivers](../../validation/open-drivers.md)) confirmed the following.
  A write of `7` returns 1. `1\n`, `13` and a 21-byte payload each give
  `EFAULT`. After `5`, the read buffer holds `5` and `read()` returns 0. An
  invalid write after `2` leaves line 86 high. For `0`, `1`, `2`, `3` and
  `10`, lines 85/86/87 equal the group mask (raw high = on).

## Errors and log messages

| condition | result |
|---|---|
| write of more than 20 bytes, a faulting buffer, or an unknown command | `-EFAULT` |
| read into a faulting buffer | `-EFAULT` |
| probe without `gpios` | `-EINVAL` (but the device stays registered) |

The driver logs nothing on these paths except the kernel's own
copy-overflow warning (READ).

## Consumers

- **`zwoair_imager`** (`WritePowerLed`, v3.5.0 READ):
  - opens, writes the decimal style without a newline, and closes;
  - `SetPowerLed` arbitrates between callers by **priority**, keeping a cached
    style per priority;
  - writes `0` when the user disables the power LED (dark mode);
  - writes nothing while the device is in "ViewStar sleep".

  Which style numbers it uses for which states is **unresolved** (the
  decompiled callers pass computed values).
- **`flash_power_led`** (`/home/pi/ASIAIR/bin`, READ from strings and
  disassembly): `flash_power_led MODE [SLEEP]`.
  - It writes MODE once.
  - With SLEEP, it then alternates writing MODE and a one-byte command, with
    sleeps between. The one-byte command is probably `0` (INFERRED).
  - Finally it reads the device and prints "recv data = %s".
  - `run_update_pack.sh` runs `flash_power_led 3 333` in the background during
    an update (flashing the A+B group) and kills it when done (READ).
- The 64-bit Pro models drive their power LED through `pwm_gpio`'s global PWM
  and `ASI_POWERLED_*` instead (see [pwm_gpio](pwm_gpio.md#consumers)).

## Model variants

One build for all 32-bit models (READ, sha256 index).

## Version history

Unchanged from v2.6.1 to v3.5.0. The unit's copy is the same binary (READ).

## Open questions

- Why the DT marks line 87 active-low although raw high lights the blue LED.
  The stock driver ignores the flag; an open driver that honours DT flags
  would invert blue unless the DT is corrected.
- The imager's style-number mapping (boot, connected, charging, low battery,
  updating, and so on).
- Whether module removal with a running timer is safe in the stock driver.
