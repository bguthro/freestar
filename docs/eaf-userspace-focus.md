# `eaf`: vendor-free userspace focuser control on the Seestar S50

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](specs/drivers/README.md)).

This spec is a **companion** to [`eaf.md`](specs/drivers/eaf.md). That document is the
binary-grounded authority on the kernel module: the device-tree binding, the
channel model, every ioctl's exact semantics and errors, and the pulse-train
timing and ramp. **This** document is a *recipe*: what a from-scratch **userspace**
program does, in order, to move the S50 focuser and keep track of its position, with
**no ZWO program, library or network API**. It talks only to `/dev/eaf-misc` through
the stock kernel module. The intended implementation language is **Rust**. Where the
two documents overlap, `eaf.md` is cited, and nothing here contradicts it. Where our
unit differed from the observations in `eaf.md`, that is stated.

No ZWO binary was disassembled for this document. The ioctl numbers and structure
layouts come from the module's own DWARF debug information. The behaviour was observed
by tracing `zwoair_imager` (strace) during app-driven focus moves, by polling every
channel, and by driving the ioctls directly. A working client,
`eaf.py` (not in this repository), was built from this and nothing else.

## Sources

| build | file | sha256 | provenance |
|---|---|---|---|
| S50, firmware 4.27 (the unit), kernel 4.19.111 | stock `eaf.ko` (`insmod …/drivers/misc/eaf.ko` from `/etc/rc.local`) | `7039f119c5c3…` (the same module that `eaf.md` specifies) | `.modinfo` author JerryCui, licence GPL; DWARF present (READ, structure layouts only) |
| the unit, strace of `zwoair_imager` during `move_focuser` +30 / −30, plus a 2 ms poll of all 13 channels | — | — | OBSERVED 2026-12-11 |
| the unit, our own +40 / −40 step move through the ioctls with `zwoair_imager` idle | — | — | OBSERVED 2026-12-11 |
| [`eaf.md`](specs/drivers/eaf.md) | — | — | the module spec (READ there; firmware 7.75 observations there) |

## Purpose and hardware

The focuser motor is a stepper behind an external step/dir driver chip. The kernel
module `eaf` exposes 13 GPIOs as numbered **channels**. Each channel can be an input,
a static output, or a counted **hrtimer pulse train** ("PWM" mode). Everything that
makes it a focuser is decided in userspace: direction, enable, step count, speed,
position and travel limits (READ, [`eaf.md`](specs/drivers/eaf.md#purpose-and-hardware)).

Channel map. The channel index is the position in the DT `gpios` list; global GPIO
numbers are on bank gpio3 (base 96).

| ch | GPIO | pin | rest state, our unit (OBSERVED 2026-12-11) | role |
|---:|---:|---|---|---|
| 0 | 100 | GPIO3_A4 | input, low | unused on the S50 (READ, eaf.md) |
| 1 | 101 | GPIO3_A5 | input, low | unused on the S50 (READ, eaf.md) |
| 2 | 102 | GPIO3_A6 | output, low | static, set at open; purpose **unresolved** |
| **3** | **103** | GPIO3_A7 | pulse mode, line low | **STEP**: pulse train (OBSERVED; READ) |
| 4 | 104 | GPIO3_B0 | output, low | static; **unresolved** |
| 5 | 105 | GPIO3_B1 | output, low | static; **unresolved** |
| **6** | **106** | GPIO3_B2 | output | **DIR**: **0 = position increasing**, 1 = decreasing (OBSERVED; READ) |
| 7 | 107 | GPIO3_B3 | output, low | static; **unresolved** |
| 8 | 108 | GPIO3_B4 | input, **high** | input, never read on the S50 path; perhaps a home sensor (INFERRED). `eaf.md` saw it low on 7.75; it read high on our unit |
| 9 | 112 | GPIO3_C0 | output, high | static high; **unresolved** |
| **10** | **113** | GPIO3_C1 | output, high | **ENABLE, active low**: 0 while moving, 1 when idle (OBSERVED; READ) |
| 11 | 114 | GPIO3_C2 | output, low | static; **unresolved** |
| 12 | 115 | GPIO3_C3 | output, high | static high; **unresolved** |

The static outputs are probably the driver chip's mode, microstep or sleep pins (INFERRED;
see [`eaf.md`](specs/drivers/eaf.md) open questions). A replacement program **does not change them**.
The stock consumer sets them once at open, and they stay set while the module is loaded.

## Loading

There's nothing to load. Use the stock `eaf.ko`, which `rc.local` loads at boot
(OBSERVED). If a replacement kernel module is wanted too, write it from
[`eaf.md`](specs/drivers/eaf.md).

## Userspace interface

### Device node

| node | type | major:minor | mode | notes |
|---|---|---|---|---|
| `/dev/eaf-misc` | misc | 10:55 (OBSERVED) | 0666 (OBSERVED) | **any number of opens**; all openers share one channel table. `zwoair_imager` keeps it open at idle (fd 20 on our unit) (OBSERVED) |

Because opens are shared, a vendor-free program can run **beside** the imager. That
also means the two can conflict; see [Coexistence](#coexistence-with-zwoair_imager).

### ioctls

Magic `'E'` (0x45). All fields are little-endian `u32`. Structure layouts are READ from
DWARF. Full semantics, edge cases and errors are in
[`eaf.md` § ioctls](specs/drivers/eaf.md#ioctls); the summary below is what the recipe relies on.

Structures:
- `work_mode` (12 bytes): `index`, `mode`, `cntr`
- `pwm_param` (20 bytes): `index`, `period_ns`, `duty`, `cntr`, `backlash`
- `gpio_level` (8 bytes): `index`, `level`

| # | name | number | dir | arg | used for |
|---|---|---|---|---|---|
| 1 | GET_MODE | `0x800C4501` | read | `work_mode` | mode (0 input, 1 output, 2 pulse) and **pulses still to go** in `cntr`. The "moving?" poll |
| 2 | SET_MODE | `0x400C4502` | write | `work_mode` | make a channel input (0) or output driven low (1) |
| 3 | GET_PWM | `0x80144503` | read | `pwm_param` | last stored period, duty, **configured** count, backlash |
| 4 | SET_PWM | `0x40144504` | write | `pwm_param` | load period, duty (≤ 100), count, backlash. **Stops any train first and returns the line to input** |
| 5 | START | `0x40044505` | write | `u32 index` | begin the pulse train; it stops by itself after count + backlash pulses. **Fails if the channel is still in mode 2**, so always send SET_PWM first |
| 6 | STOP | `0x40044506` | write | `u32 index` | stop now. The return value is the number of counted pulses done |
| 7 | GET_LEVEL | `0x40084507` | write (value copied back) | `gpio_level` | read a channel's level. `-EINVAL` on a channel in pulse mode |
| 8 | SET_LEVEL | `0x40084508` | write | `gpio_level` | drive an output channel (mode 1 only) |

## Behaviour

### A relative move

The vendor sequence, OBSERVED 2026-12-11 (strace + 2 ms poll during `move_focuser`
+30 and −30), and reproduced by our client:

| step | ioctl | arguments | why |
|---|---|---|---|
| 1 | GET_MODE | ch 3 | refuse if moving: mode 2 **and** `cntr` ≠ 0 |
| 2 | SET_LEVEL | ch 6, level = 0 for +steps, 1 for −steps | direction |
| 3 | SET_LEVEL | ch 10, level 0 | enable the driver |
| 4 | SET_PWM | ch 3, `period_ns` = 1 500 000, `duty` = 50, `cntr` = \|steps\|, `backlash` = 0 or B | load the train |
| 5 | START | ch 3 | go |
| 6 | GET_MODE (poll) | ch 3 | `cntr` counts down to 0 |
| 7 | SET_LEVEL | ch 10, level 1 | disable once not moving. The vendor does it about 0.85–1 s after the train ends |

Rules:

- **`cntr` = 0 in SET_PWM means "unlimited"** ([`eaf.md`](specs/drivers/eaf.md#ioctls)). Never send a
  zero-step move; skip it instead.
- Moving = GET_MODE says mode 2 **and** `cntr` ≠ 0. After a train ends by itself, the
  channel stays in mode 2 with `cntr` 0.
- ENABLE must be low for steps to have an effect: with it high, pulses produce no motion
  (OBSERVED 2026-12-03, `eaf.md`).
- Duration ≈ steps × period. At 1.5 ms there is no ramp: 40 steps took 63 ms on our unit
  (OBSERVED), and 100 steps about 0.15 s in `eaf.md`.

### Speed

Speed is set by `period_ns`, at 50 % duty. The stock consumer uses three speeds
(READ, `eaf.md` Consumers): **1.5 ms** (≈ 667 steps/s; the only one seen in app moves,
OBSERVED), **1.0 ms**, and **0.5 ms**. Periods below 1 ms start at 1 ms and are
**ramped down by the driver** (about 1 µs every second pulse; see
[`eaf.md` § Pulse train](specs/drivers/eaf.md#pulse-train)). A replacement should stay within these
three. Faster periods are untested on the motor and may stall it.

### Backlash

The driver can prepend B backlash pulses, which it does not count in `cntr`. The
vendor sends the stored backlash only when the direction differs from the last move,
and 0 otherwise (READ, `eaf.md`). On our unit the stored backlash was **0**
(OBSERVED: `backlash` = 0 on every captured move).

### Position model

- **There is no encoder and no hardware home.** Position is a **software count**, kept
  by whichever program moves the focuser (OBSERVED; READ).
- The stock consumer stores `position`, `backlash` and `direction` in `eaf.xml`. It
  loads them at open and saves them at close. It sets its counter to the target at the
  **start** of a move, and on close it corrects it by any remaining `cntr` (READ, `eaf.md`).
- Range: **0 to 2600 steps** (`max_step_range` = 2600 from `get_focuser_state`;
  clamp 0–0xA28 READ in `eaf.md`). Current position on our unit: **1540** (OBSERVED
  2026-12-11). The name reported is "ZWO GPIO EAF" (OBSERVED).
- A replacement program should:
  - keep its own count;
  - clamp every target to 0–2600;
  - after a STOP, correct its count from STOP's return value or GET_MODE's remaining `cntr`;
  - persist the count across runs.
  To seed the count, either import the vendor's saved position or find an end stop by a
  slow approach (**unresolved**: no sensor confirmed, and running into a mechanical stop
  is untested).

### Coexistence with `zwoair_imager`

Choose one of these (OBSERVED 2026-12-11):

1. **Net-zero moves** while the imager runs (for example +40 then −40). The imager's
   count stays right. That's how we tested.
2. **Stop the imager first**: SIGSTOP its watchdog script `zwoair_daemon.sh` (process name `zwoair_daemon.s`) by PID, SIGINT the
   imager so it saves `eaf.xml`, move, update the saved position if you want the app to
   agree, then SIGCONT the watchdog. This is the same takeover as the capture recipe in
   [`imx462-userspace-capture.md`](imx462-userspace-capture.md).
3. Leave the imager running and accept that its count goes stale. Don't do this if the
   app will be used later.

Never issue SET_PWM or STOP on channel 3 while the imager is mid-move. SET_PWM aborts a
running train, and the imager's count would then be wrong.

### Limits a replacement must keep

The driver enforces none of these ([`eaf.md`](specs/drivers/eaf.md#limits-the-driver-enforces)):

- travel clamped to **0–2600** steps;
- step period one of **1.5 / 1.0 / 0.5 ms**, duty 50 %;
- ENABLE **high** whenever the train ends or is stopped. It must not be left low, which
  would keep current in the motor;
- leave the static channels (2, 4, 5, 7, 9, 11, 12) as the stock consumer set them.

## Errors and log messages

All errors are `-EINVAL` or `-EFAULT`, with `printk` text. See
[`eaf.md` § Errors](specs/drivers/eaf.md#errors-and-log-messages). The ones a userspace program will
meet:

| condition | result |
|---|---|
| START with the channel still in mode 2 | `-EINVAL` ("already in PWM mode"): send SET_PWM first |
| GET_LEVEL on channel 3 while it's in pulse mode | `-EINVAL` (our poller shows it as "P") |
| SET_LEVEL on a channel that isn't an output | `-EINVAL` |
| SET_PWM with duty > 100 | `-EINVAL` |

## Consumers

- `zwoair_imager` (stock): the only consumer on the S50 (`air_ble` does not open the
  node). Open, move, poll, stop and close sequences are in [`eaf.md` § Consumers](specs/drivers/eaf.md#consumers);
  the move sequence above matches it (OBSERVED).
- Reference (ours; kept with the project's analysis files, not in this repository):
  - `eaf.py`: ioctl client with `move(fd, steps)` (ENABLE, DIR, SET_PWM, START,
    wait for `cntr` = 0, then ENABLE high);
  - `eaf_poll.py`: 2 ms poll of all 13 channels' modes and levels plus
    channel 3's pulse parameters. That's how the channel roles above were found;
  - `api_focuser_move.py`: the vendor-API move used to trigger the capture.

### Rust implementation notes

This is guidance only. The ioctl contract above and in `eaf.md` is the authority.

| need | crate | note |
|---|---|---|
| the eight ioctls | `nix` (`ioctl_read!`, `ioctl_write_ptr!`, `ioctl_readwrite!`) | GET_LEVEL is *encoded* as write but copies the result back. Use a read-write call on a `#[repr(C)] struct { index: u32, level: u32 }` |
| structures | `#[repr(C)]` with `u32` fields | 12, 20 and 8 bytes; little-endian on ARMv7 |
| the move wait | poll GET_MODE every ~5 ms, timeout ≈ steps × period + 1 s | no event interface; the node has no read or poll handler |
| position persistence | a small file (e.g. `serde` + TOML/JSON) | store the count, the last direction and the backlash |

Suggested shape: a `Focuser` type owning the fd and the count, with
`move_to(target)` (clamp, then relative move), `move_by(steps)`, `stop()`
(STOP + ENABLE high + count correction), and `is_moving()`. Put ENABLE handling in a
drop guard so that it goes high on every exit path.

## Model variants

The S30's `eaf.ko` is "V2" with a 24-byte `pwm_param` (an extra reference-GPIO field;
different SET_PWM/GET_PWM numbers) and stops in the driver at a reference input. The 64-bit
Pro models don't use `eaf` (READ, [`eaf.md` § Model variants](specs/drivers/eaf.md#model-variants)).
This recipe is S50-only.

## Version history

The module (`7039f119…`) is byte-identical from package v2.6.1 to v3.5.0 (READ, `eaf.md`).
Our observations are from firmware 4.27; `eaf.md`'s are from 7.75. The only difference
seen is channel 8's idle level (high on ours, low there).

## Open questions

- The driver chip, and the roles of static channels 2, 4, 5, 7, 9, 11 and 12.
- Channel 8: a home or end-stop sensor? Why it reads high on one unit and low on another.
- Steps per focuser revolution and per mm, and where 0 and 2600 are mechanically.
- A safe way to find an absolute zero (slow end-stop approach) without the vendor's saved count.
- Optical confirmation that the direct move shifted focus. We confirmed it by the
  pulse count, not with the camera.
