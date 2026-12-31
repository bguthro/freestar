# `pwm_gpio`: general-purpose GPIO and software-PWM channels

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](README.md)).

## Sources

| build | file | sha256 | notes |
|---|---|---|---|
| **factory** (unit rootfs, firmware 7.75) | `/lib/modules/4.19.111/kernel/drivers/misc/pwm_gpio.ko` | `88ff9a7788fc…` | "PWM-GPIO Driver", author JerryCui; about 460 source lines (READ, DWARF) |
| **package** S50, v3.3.1–v3.5.0 | `iscope/others/S50/pwm_gpio.ko` | `76db4e23eee2…` | the same description; about 1,440 lines; adds a global PWM and lifetime guards (READ) |
| S30, v3.3.1–v3.5.0 (`7fa1c0da6e6b…`); v2.6.1–v3.3.0 (`d0560fbd…`) | `iscope/others/S30/pwm_gpio.ko` | | see [Model variants](#model-variants) |
| 64-bit `S50 Pro` = `S30 Pro`, v3.4.0–v3.5.0 | `iscope_64/others/<model>/pwm_gpio.ko` | `fb308a686153…` | built for Linux **6.1.141 aarch64** |

The 7.75 unit loads the factory build from its rootfs (OBSERVED 2026-12-02;
`rc.local` loads `/lib/modules/…/pwm_gpio.ko`). From v3.3.1, the package's
`update_package.sh` replaces that file on S50 units with the package build
(together with `zwo-beeper.ko`) and runs `depmod` (READ in v3.5.0; v3.3.1 by
text search). So updated S50 units run the package build.

## Purpose and hardware

Like [`eaf`](eaf.md), the driver exposes the DT `gpios` list as numbered
**channels**. Each one is an input, a static output, or a continuous
software PWM output. There is no pulse counting. The package build adds one
**global PWM** that can gate channels 1–4 together. (READ)

S50 channel roles (pins from [observations](observations-2026-12.md#seestar-gpios-compatible--pwm-gpio-driver-pwm_gpio)):

| ch | pin | role | basis |
|---|---|---|---|
| 1–4 | GPIO3_B6, B7, C4, C5 | user "ports" (`setting2/imager/gpio/port%d`, with `is_pwm` and `value`) | READ (consumer settings) and INFERRED (the only channels the global PWM gates) |
| 5 | GPIO2_C2 (DT active-low) | **dew heater** | READ: `Heater_Init` sets channel 5 to mode 2, then STOP |
| 7 | GPIO2_C4 (Linux GPIO 84) | named `esp` by the imager; **ESP32-S3 mount controller enable**: released, the controller stops answering (see [Open questions](#open-questions)); `out hi` at boot, not re-driven after a module reload | READ (name table), OBSERVED 2026-12-02 and 2026-12-03 |
| 10 | GPIO3_A0 | named `reset` by the imager; an input, high at idle | READ (name), OBSERVED; probably the reset button (INFERRED) |
| 8, 9, 12 | see observations | **filter wheel** (below): 9 and 8 drive the motor, 12 selects the second stage of a move | READ (the imager's move function), 2026-12-29; not yet driven by open code |
| 0, 6, 11, 13 | see observations | **unresolved** | |

## Filter wheel (S50)

READ 2026-12-29 from `zwoair_imager` v3.5.0 (sha256 `00134ab9…`), its one-step wheel function and its callers. The user-space
library sets a channel to mode 1 and then its level. Positions: 0 dark, 1 IR-cut, 2 light-pollution. There is no position sensor:
the position is remembered in memory only, and every move starts by driving to a known end.

**One pulse** (`select`, `direction`):

1. channel 12 = `select`; wait 200 ms;
2. channel 9 = `direction`; channel 8 = not `direction`; wait 440 ms;
3. channel 9 = 0; channel 8 = 0.

**A move:**

| target | pulses (`select`, `direction`) |
|---|---|
| 0 | (0, 0) |
| 1 | (0, 1), then (1, 1) |
| 2 | (0, 1), then (1, 0) |

**The motor turns only while the image sensor is powered** (OBSERVED 2026-12-30: with the sensor runtime-suspended the lines toggle
and the wheel stays put; with it streaming, or only runtime-resumed, the same pulses move it). The imager keeps the camera open, so
it never meets this. Stock's own timing, read back from the lines during its moves, is 100 ms after `select` and 300 ms of drive.

Opening the wheel moves it to position 1. A move is refused while one runs or for a position over 2. What channel 12 switches
mechanically is **unresolved**. The imager moves the wheel itself in its view, stack, calibration, autofocus and goto functions
and on a setting change (READ, callers by name).

## Loading

Module `pwm_gpio`, no parameters. Loaded first of the ZWO modules by
`/etc/rc.local` (OBSERVED). OF match `pwm-gpio` (the package build also has a
`MODULE_DEVICE_TABLE` alias) (READ).

## Device-tree binding

Evidence for this section: READ, `pwm_gpio_dev_probe` in both builds.

The same as [`eaf`](eaf.md#device-tree-binding), with `compatible = "pwm-gpio"`:
`gpios` gives the channel list (specifier flags are ignored; I/O is raw), and
the `default` pinctrl state is selected at probe. Every channel starts as an
input (READ).

## Userspace interface

### Device node

Evidence for this section: READ, factory `88ff9a77…` and package `76db4e23…` `pwm_gpio_misc_open` / `pwm_gpio_misc_release`; OBSERVED as stated.

`/dev/pwm-gpio-misc`, misc, dynamic minor (56 observed), mode `0666`
(OBSERVED). It's held open by `zwoair_imager` (three descriptors) and
`air_ble` (OBSERVED 2026-12-02).

- **Factory build:** open attaches the file to the single device state and
  release does nothing that affects channels. Opens are not exclusive; any
  number of descriptors share the channels (READ, `pwm_gpio_misc_open`,
  `pwm_gpio_misc_release`).
- **Package build:** keeps an open count. Once removal has started, open and
  every ioctl fail with `-ENODEV`, and removal waits for the last close
  before freeing (READ).

### ioctls

Evidence for this section: READ, `pwm_gpio_misc_ioctl` in both builds (package: also `pwm_gpio_global_timer_pwm_disable`, `pwm_gpio_start_legacy_pwm_timer`); structure layouts from DWARF.

Magic `'C'` (0x43). As with `eaf`, every per-channel command reads a `u32
index` first; an out-of-range index gives `-EINVAL`. Argument structures,
little-endian `u32` (READ, DWARF, identical in every build):

- `work_mode` (8 bytes): `index`, `mode`
- `gpio_level` (8 bytes): `index`, `level`
- `pwm_param` (12 bytes): `index`, `period_ns`, `duty_ns`
- `global_pwm` (8 bytes, package only): `period_ns`, `duty_ns`

| # | number | arg | factory | package |
|---|---|---|---|---|
| 1 | `0x80084301` `_IOR('C',1,8)` | `work_mode` out | **GET_MODE** (0/1/2) | the same |
| 2 | `0x40084302` `_IOW('C',2,8)` | `work_mode` in | **SET_MODE**: 0 = input; 1 = output, driven low; leaving mode 2 stops the PWM. **Mode 2 (or ≥ 3) from another mode is accepted, returns 0 and has no effect**: the line stays as it was and no PWM starts; the PWM is entered only by START. The stock heater init sends SET_MODE 2. SET_MODE to the **current** mode: treated as a no-op by the open driver, INFERRED from `eaf`'s READ rule ("if the requested mode equals the current one, nothing happens"); not verified for `pwm_gpio` | the same for 0, 1 and 2 (mode 2: accepted, returns 0, no effect). Mode ≥ 3 gives `-EINVAL` ("invalid mode") |
| 3 | `0x800C4303` `_IOR('C',3,12)` | `pwm_param` out | **GET_PWM**. Before any SET_PWM it returns `period_ns` 1,000,000,000 and `duty_ns` 0 (OBSERVED 2026-12-02, factory build, channel 5 only, on a unit where the heater had not been switched on since boot) | the same (default not checked) |
| 4 | `0x400C4304` `_IOW('C',4,12)` | `pwm_param` in | **SET_PWM**: stops the channel's PWM, if running, and returns the line to **input**. Then requires `period_ns` ≠ 0 and `duty_ns` ≤ `period_ns`, otherwise `-EINVAL`; stores both | the same, and re-times the global PWM if it is on |
| 5 | `0x40044305` `_IOW('C',5,4)` | `u32 index` | **START**: `-EINVAL` if already in mode 2, or if the period/duty check fails. Otherwise the line becomes an output and the PWM starts | the same; if the global PWM is on and this is channel 1–4, the global timer drives it instead of a per-channel timer |
| 6 | `0x40044306` `_IOW('C',6,4)` | `u32 index` | **STOP**: cancels the PWM, sets the line to input and the mode to 0; returns 0 | the same |
| 7 | `0x40084307` `_IOW('C',7,8)` (also writes back) | `gpio_level` in/out | **GET_LEVEL**: mode 0 reads the raw line; mode 1 returns the last level written; mode 2 gives `-EINVAL` | the same, except that mode 1 returns the **effective** output (after global gating), and the level is normalized to 0/1 |
| 8 | `0x40084308` `_IOW('C',8,8)` | `gpio_level` in | **SET_LEVEL**: mode 1 only, otherwise `-EINVAL`; drives the raw line to 0 or 1 | mode 1 only; stores the logical level and drives the effective level (channels 1–4 are gated by the global PWM) |
| 9 | `0x40084309` `_IOW('C',9,8)` | `global_pwm` in | — (`-EINVAL`) | **GLOBAL_SET**: `period_ns` = 0 or `duty_ns` > `period_ns` gives `-EINVAL`. `duty_ns` = `period_ns` means always on: the global PWM is **disabled** and channels 1–4 behave ungated. Otherwise the global PWM is enabled and channels 1–4 in mode 2 move from their own timers onto the global timer |
| 10 | `0x8008430A` `_IOR('C',10,8)` | `global_pwm` out | — | **GLOBAL_GET** |
| 11 | `0x0000430B` `_IO('C',11)` | none | — | **GLOBAL_DISABLE**: turns the global PWM off. Channels 1–4 in mode 2 go back to their own timers; those in mode 1 are driven to their logical level |

Command numbers outside the build's range give `-EINVAL` ("number failed"):
1–8 for the factory build, 1–11 for the package build. A wrong magic also
gives `-EINVAL`. User-copy failures give `-EFAULT`. Unlike `eaf`, STOP returns
0. (READ)

**Compatibility:** commands 1–8 have the same numbers, sizes and meanings in
both builds. A daemon that uses only 1–8 works with either.

## Behavior

### Per-channel PWM (both builds)

Evidence for this section: READ, `pwm_gpio_timer_func` (both), package `pwm_gpio_calc_logic_on`.

Continuous, with no count. Each period the line is high for `duty_ns`, then
low for `period_ns − duty_ns` (READ):

- `duty_ns` = 0: the line stays low.
- `duty_ns` ≥ `period_ns`: the line stays high.
- **Package build:** the next timer interval is never shorter than **1,000 ns**,
  so phases shorter than 1 µs are stretched (READ). The line level is computed
  from elapsed time since START, modulo the period, so every channel in mode 2
  keeps its phase.
- The timer is a relative monotonic hrtimer. If it fires outside mode 2 it
  stops and logs ("NOT in PWM mode, stop timer now." in the factory build,
  "GPIO %u is not in PWM mode, stop timer" in the package build). A zero
  period at expiry stops it, logging "PWM period is 0" (package build).

### Global PWM gating (package build)

Evidence for this section: READ, package `pwm_gpio_calc_effective_out`, `pwm_gpio_global_timer_apply`, `pwm_gpio_global_timer_func`, `pwm_gpio_global_timer_update_timer`.

While the global PWM is enabled (`0 < duty < period`), the output of
channels **1–4** is:

```
effective = channel_logic AND global_on(t)

channel_logic = the stored level   (mode 1)
              = per-channel PWM phase (mode 2)
              = 0                  (mode 0: the line is an input)

global_on(t)  = (t mod global_period) < global_duty     (t = monotonic ns)
```

One timer re-evaluates all four channels at the next edge of the global or
any channel waveform, at least 1 µs apart. Other channels are never gated.
(READ)

### Locking (package build)

All channel state is guarded by a spinlock, so the timer and ioctls are
consistent. A module-lifetime mutex orders open, ioctl and removal (READ).
A replacement driver needs the same guarantees.

### Limits enforced

- Period and duty sanity checks only, plus the 1 µs minimum interval
  (package build). There is no frequency cap, duty cap or maximum on-time
  (READ).
- The heater is controlled in software only (READ, `zwoair_imager`
  `Heater_Turn_On`, `_turn_on`, `_turn_off`):
  - **on:** SET_PWM on channel 5 with period **100,000 ns** (10 kHz) and
    `duty_ns` = duty% × 1,000, then START;
  - **off:** STOP, which returns the line to input;
  - a duty other than 90 % only **warns** ("You'd better use %90 duty to turn
    on the heater!"); nothing clamps it;
  - before switching, it checks a heater status over I²C (`/dev/i2c-0`) and
    refuses on error, except while charging, when it skips the check.

  An open stack must keep those checks in userspace; the driver doesn't
  provide them.
- **Polarity:** the DT marks channel 5 active-low, but the driver drives raw
  levels, so the PWM's high phase (`duty_ns`) is raw high (READ). The heater is
  most likely **powered by raw high**, so "90 %" heats 90 % of the time
  (INFERRED from the observation below: the off and idle level is raw low, and
  an active-low heater would then be on whenever the heater is "off").
- **Observation (OBSERVED 2026-12-02,** app heater command `pi_output_set2`
  `{"heater":{"state","value"}}` sent through seestar_alp; GPIO 82 = GPIO2_C2
  level sampled 400 times from `/sys/kernel/debug/gpio`**):**

  | state | line |
  |---|---|
  | after boot, never switched on | `in lo` (400/400) |
  | heater 20 % | `out hi` (400/400) |
  | heater 80 % | `out hi` 318, `out lo` 82 (79.5 % high) |
  | heater 0 (off) | `out lo` (600/600) |

  - 80 % matches duty = raw-high fraction.
  - **Off leaves the line driven low as an output**, not returned to input as
    the decompiled `_turn_off` path suggests. Which call does that is
    **unresolved**.
  - Low settings, re-run the same day (each from off, 8 batches of 100 samples
    about 11 s apart, so about 90 s per setting):

    | setting | raw high | per batch |
    |---|---|---|
    | 10 % | 80/800 (10.0 %) | 8–11 |
    | 20 % | 169/800 (21.1 %) | 19–23 |
    | 30 % | 248/800 (31.0 %) | 26–33 |

    Duty tracks the setting linearly, with no start-up phase. The first
    run's steady high at 20 % **did not reproduce**. That run was the first
    switch-on since boot, with the line still an input; why it read steady
    high is **unresolved**.

## Errors and log messages

| message (factory build) | condition | errno |
|---|---|---|
| `Error, magic failed.` / `Error, number failed.` | bad magic or number | `-EINVAL` |
| `Error, index out of range, %d.` | bad index | `-EINVAL` |
| `Error, period_ns = %d, duty_ns = %d` | SET_PWM or START check | `-EINVAL` |
| `Error, GPIO %d already in PWM mode.` | START in mode 2 | `-EINVAL` |
| `Error, GPIO %d NOT in GPIO mode.` | GET_LEVEL in mode 2 | `-EINVAL` |
| `Error, NOT in GPIO OUTPUT mode.` | SET_LEVEL outside mode 1 | `-EINVAL` |
| `Error, copy from user failed.` / `copy to user failed.` | fault | `-EFAULT` |

The package build rewords these ("period_ns=%u, duty_ns=%u", "GPIO %u is not
in GPIO_OUTPUT mode", "invalid mode=%u", "copy … from/to user failed") and
adds "global timer period_ns is 0" and "global period_ns=%u, duty_ns=%u"
(READ). Nothing parses these messages (no consumer found).

## Consumers

- **`zwoair_imager`**, both v3.2.0 (firmware 7.75) and v3.5.0, uses commands
  **1–8 only**: READ in v3.5.0's decompiled code; byte search of v3.2.0. So
  the stock S50 daemons work with either build. It handles:
  - the heater (`Heater_Init`: channel 5 SET_MODE 2, then STOP; on/off through
    SET_PWM and START);
  - the user ports (`GPIOController`, `setting2/imager/gpio/port%d`);
  - the reset input and the `esp` line.
- **`air_ble`** holds the device open (OBSERVED). Its ioctl use is
  **unresolved**: the binary isn't decompiled, and a byte match for command
  11 may be coincidental.
- **The 64-bit `zwoair_imager`** (`S50 Pro`, `S30 Pro`) uses the global PWM
  commands for **power-LED brightness** (`SetLedBrightness`: 0, 50 or 100 %)
  (READ). So commands 9–11 exist for the Pro hardware; the 32-bit S50 code
  path doesn't use them.

## Model variants

Naming: the shipping **S30 Pro and S50 Pro are 64-bit** (`iscope_64`, Linux 6.1 aarch64; owner's statement, consistent with the packages). The 32-bit packages v2.6.1–v3.3.1 also carry **`S30P` / `S50P`** folders (imx585/imx586 sensors, `dw9800` focus motor), and the 32-bit update script handles a unit reporting itself as `S30P` (READ, `update_package.sh`). These folders disappear in v3.4.0, when the 64-bit Pro packages appear, so they most likely served pre-release 32-bit Pro hardware (INFERRED); no shipping 32-bit Pro model is known. The `S30P` folder has no `pwm_gpio.ko` of its own.

- **S30:** the v3.3.1+ build has the same function set and structs as the S50
  package build (READ, DWARF). The pre-v3.3.1 build is not yet compared
  (**unresolved**).
- **64-bit `S50 Pro` / `S30 Pro`** (`fb308a686153…`, one binary for both): a Linux 6.1
  aarch64 build with the same ioctl structs and global-timer functions (READ,
  DWARF). Interface summary: the same `'C'` commands 1–11 (INFERRED from the
  identical structs; the numbers aren't checked in its code).

## Version history

- **S50:** the factory build is on the 7.75 unit. The package build first
  ships, and is installed by the update, in v3.3.1, and is unchanged through
  v3.5.0 (READ, sha256 index and update script).
- **S30:** changed once, at v3.3.1.

## Open questions

- The roles of channels 0, 6, 8, 9, 11, 12 and 13, and confirmation that 1–4
  are the external power ports. Port 1 (GPIO 110) ran as PWM at idle on this
  unit: high in 201 of 400 debugfs samples (OBSERVED 2026-12-03), consistent
  with the `is_pwm` port setting.
- **Who sets channel 7 (`esp`, GPIO 84) at boot.** It is `out hi` after
  boot. After any reload of the module, stock or open, the probe leaves it
  an input (`in lo`). Neither `zwoair_imager` nor `air_ble` re-drives it when
  restarted, and it was still an input 60 s later (OBSERVED 2026-12-02).
  `rc.local` only inserts the modules. Its boot-time setter is
  **unresolved**; it may be a first-boot or one-time path. The validation
  harness restores it automatically after a reload
  (`tools/validation/drivers/device/pwm_restore.py`).
  - **Role, first inferred from strings of the binaries on the unit
    (2026-12-03).** The imager flashes an ESP32-S3 (`esptool.py -p /dev/ttyS5 -c
    esp32s3 write_flash …`, firmware under `/etc/zwo/esptool/espfirmware/`),
    with "MountBootMode … retrying" and "open mount" / `:GV#` messages around
    that step. The guider (`zwoair_guider`, started at boot, holding
    `/dev/ttyS3`) queries the mount with `:GV#`. So the ESP32-S3 is the mount
    controller, and `esp` is most likely its enable or boot-mode line.
  - **Ruled out as the boot-time setter** (OBSERVED 2026-12-03): the udev rule
    (`asi.rules` only sets mode 0666); `zwoasi_factory` (not started at boot);
    restarts of `zwoair_imager` and `air_ble`. The guider does not reference
    the node.
  - **Boot timeline** (OBSERVED 2026-12-03, a temporary early-boot sampler
    polling debugfs every 0.1 s; seconds of uptime):

    | uptime | GPIO 84 | started by then |
    |---|---|---|
    | 4.46 | `in lo` (module probed) | `rc.local` |
    | 12.33 | `in lo` | `zwoair_guider` |
    | 12.57 | `in lo` | `zwoair_imager` |
    | 15.82 | `in lo` | `air_ble` |
    | 18.58 | `out lo` | |
    | 18.75 | `out hi` | `zwoair_file_server` follows at 22.2 |

    The `out lo` → `out hi` pair is SET_MODE 1 followed by SET_LEVEL 1. So
    one of the two node holders running by then sets channel 7 about 6 s after
    the imager starts, once per boot: a later restart of either does not
    repeat it. The imager is the likely one (INFERRED): it names the channel
    `esp` and contains the mount-controller flash and connect code, while
    `air_ble` has no `esp` string. The once-per-boot condition is
    **unresolved**.
  - **Function test (OBSERVED 2026-12-03, arm closed, stock `pwm_gpio`).**
    The guider was traced on `/dev/ttyS3` while the mount was queried
    (`scope_get_horiz_coord`):
    - channel 7 `out hi`: `:GU#` answered `nNHG010404000#`, `:GDd#` answered
      `-90.0000#` (replies within about 60 ms);
    - channel 7 released (SET_MODE 0, `in lo`): the guider's `:GR#` / `:GA#`
      got no reply, and after the timeouts it sent `:TO0#`; the query
      returned nothing;
    - channel 7 driven `out hi` again: still no answer, even after an imager
      restart. The imager reported the mount as `{'equ_mode': False}` only;
    - restarting `zwoair_guider` (the daemon relaunches it, without `-H` after
      the first start, so no homing move): the mount answered again, with the
      same status word.

    So the line enables the ESP32-S3 mount controller: released, the
    controller is off or in reset. Once the guider has timed out against it,
    restoring the line is not enough; the guider must be restarted. After the
    guider restart the imager reported `equ_mode: True` where it had reported
    `False` before the test (unexplained).
  - **Consequence:** every `pwm_gpio` reload, stock or open, power-cycles the
    mount controller. The swap tooling restores channel 7; if anything queried
    the mount while it was released, restart the guider too. An open driver
    that becomes the default must never release this line.
- Whether GET_PWM's default (1,000,000,000, 0) holds for channels other
  than 5, and in the package build.
- SET_MODE to the current mode (see the ioctl table): confirm that it does
  nothing, as in `eaf`.
- `air_ble`'s use of the device.
- Confirm the heater is powered by raw high (current draw or a thermal
  check). A first try on 2026-12-02 was inconclusive: on USB power with a full
  battery, `battery/current_now` stayed at 0 to -1 mA through 30 s at 90 %,
  because the charger feeds the system directly. Repeat on battery only (USB
  unplugged), or with a thermal check. Also explain the one-off steady-high reading at 20 % on the first switch-on after boot, and find why off leaves the
  line as a low output (see [Limits enforced](#limits-enforced)).
