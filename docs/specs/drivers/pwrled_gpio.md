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

| group | lines driven | S50 pin |
|---|---|---|
| A | Linux GPIO 85 | GPIO2_C5 |
| B | Linux GPIO 86 | GPIO2_C6 |
| A+B | 85 and 86 together | |
| C | Linux GPIO 87 | GPIO2_C7 (DT active-low) |

The driver uses the **fixed Linux GPIO numbers 85, 86 and 87**, not the order
of the DT list (READ). It writes **raw** levels: "on" is raw high on all three
lines, including 87, even though the DT marks 87 active-low (READ). What each
line lights (colour, which LED) is **unresolved**. Groups A and B together
suggest a two-colour LED, with A+B as the mixed colour (INFERRED).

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

- What groups A, B and C light physically (colours or LEDs), and the active-low
  flag on line 87 versus the driver's raw "on = high".
- The imager's style-number mapping (boot, connected, charging, low battery,
  updating, and so on).
- Whether module removal with a running timer is safe in the stock driver.
