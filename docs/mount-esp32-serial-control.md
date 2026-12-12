# `mount`: vendor-free alt-az mount control over the ESP32-S3 serial link (Seestar S50)

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](specs/drivers/README.md)).

This is a **recipe**, like [`imx462-userspace-capture.md`](imx462-userspace-capture.md).
It describes the serial protocol, the commands, the units and the behaviour that a
from-scratch **userspace** program needs to move the S50's two axes, read their
positions, track and park. It needs **no ZWO program, library or network API**. The
intended implementation language is **Rust**. The program talks only to a Linux tty.
The motor electronics are not touched: ZWO's motion co-processor stays in place and
does the real-time work.

Unlike the kernel-module specs in this folder, the motion firmware is not a kernel
module. It is an **ESP32-S3 application image** that ships on the Linux root file
system and runs on a separate microcontroller. Its behaviour was established in three
ways:

- by driving the live unit over the serial port (OBSERVED, 2026-12-11);
- by reading a decompilation of the shipped image, cited by function address (READ);
- by running selected functions of that image in Ghidra's P-code emulator (READ, emulated).

Decompiler output stays outside this document. Function names in READ citations are
our analysis labels, given with the original address. No firmware code is quoted or
paraphrased line by line here.

## Sources

| build | file | sha256 | provenance |
|---|---|---|---|
| ESP32-S3 app **v1.4.8** (on the rootfs; ESP-IDF, `xtensa-esp32s3-elf`) | `/etc/zwo/esptool/espfirmware/main.bin` (363 KB) + `bootloader.bin`, `partition-table.bin`, `ota_data_initial.bin` | `13bef898a345…` | decompiled and partly emulated (READ) |
| ESP32-S3 app **v2.0.3** (what the chip actually runs; `:GV#` = `2.0.3`, build time `19:49:17`, built 2024-10-14) | flash of the motion MCU (not read) | — | driven over serial (OBSERVED 2026-12-11) |
| ESP32-S3 app v1.9.1 | `Seestar_1.9.1.bin` (a separate download) | — | not analysed (**unresolved**) |
| `zwoair_guider` (stock consumer), S50 firmware 4.27 | `zwoair_guider` | — | strings and its own serial log (OBSERVED) |
| Trinamic TMC2130 datasheet | — | — | DOC (register names and field meanings) |

> **Version caveat.** The decompiled image (1.4.8) is **not** the one running (2.0.3).
> Everything in "Userspace interface" was **OBSERVED on 2.0.3**. READ claims come from
> 1.4.8. Wherever both were checked, the behaviour matched, except where this
> document says otherwise (the `:MT` argument and the `:GU` letters). An implementation
> must code to the OBSERVED behaviour.

## Purpose and hardware

The S50 is an alt-az mount with two stepper axes. The Linux SoC never drives the motors.
It sends ASCII commands to a dedicated motion co-processor, which generates the step
pulses and runs the limit logic.

```
RV1126 (Linux)  --/dev/ttyS3 115200 8N1-->  ESP32-S3 (FreeRTOS)  --SPI2-->  2x TMC2130-class driver  -->  harmonic-geared steppers
  userspace driver                             step-generation ISR      config only        STEP/DIR from ESP32 GPIO
                                               home sensors GPIO 38 / GPIO 4
```

| item | value |
|---|---|
| host UART | RV1126 `serial@ff580000` (uart3) → `/dev/ttyS3`, a DW-APB UART. The device tree models no child device on it (READ, DT) |
| motion MCU | ESP32-S3 (image header chip id 0x0009), FreeRTOS + ESP-IDF, entry 0x403753e0 (READ) |
| motor drivers | Trinamic, **TMC2130-class**, in **STEP/DIR mode**. The firmware writes only configuration registers over SPI (GCONF 0x00, IHOLD_IRUN 0x10, TPOWERDOWN 0x11, TPWMTHRS 0x13, TCOOLTHRS 0x14, THIGH 0x15, CHOPCONF 0x6C, COOLCONF 0x6D, PWMCONF 0x70) and reads DRV_STATUS 0x6F. It never touches the ramp-generator registers 0x20–0x2D (READ, `tmc_spi_write_reg` @4200a6dc, `tmc_configure_profile` @4200a8e0). The exact part is **unresolved** (no board photo) |
| motors | 1.8°/full step = 200 full steps per revolution (READ, constant in `compute_axis_scale` @420112e4) |
| gearing | harmonic (strain-wave) with a stored per-unit calibration (`harmonic_code` NVS key) (READ) |
| encoders | **none**: no encoder registers, no ESP32 pulse counter, no encoder strings. Position is an open-loop step count (READ) |
| home sensors | **r axis: ESP32 GPIO 38**; **d axis: ESP32 GPIO 4**. Both read as plain GPIO inputs (READ, `gpio_get_level` @42015074, `read_home_sensors_gated` @4200c314). Physical sensor type is **unresolved** |

### Axis names

The firmware names the axes **`r`** and **`d`**, after the RA/Dec naming of a German
mount. On the S50 they are alt-az axes (OBSERVED):

| firmware axis | physical axis on the S50 | jog directions | rate command | raw counter | angle |
|---|---|---|---|---|---|
| `r` | **base rotation (azimuth)** | `e` (+), `w` (−) | `:Rvr` | `:GFR2#` | `:GDr#` |
| `d` | **arm (altitude)** | `n` (+, up), `s` (−, down) | `:Rvd` | `:GFD2#` | `:GDd#` |

### Why the motion stays on the ESP32

Step timing is generated by a hardware-timer ISR on the ESP32, in software (READ; see
[Step generation](#step-generation)). The RV1126 runs every vendor process under
`SCHED_OTHER` with no CPU pinning or isolation (OBSERVED). A host-side replacement that
keeps the ESP32 therefore needs **no real-time scheduling**: its job is to send a few
commands a second. Replacing the ESP32 itself, or driving the TMCs from the RV1126, is
out of scope here. It would require new MCU firmware and hard-real-time step generation.

## Loading (taking over the serial port)

There is no kernel module to load. The port is owned by the stock consumer
`zwoair_guider`, which is restarted by a watchdog script. To take the port over
reversibly (OBSERVED 2026-12-11):

1. Send **SIGSTOP** to the watchdog shell script `zwoair_daemon.sh`, so it cannot
   respawn the guider.
2. Send **SIGKILL** to `zwoair_guider`. It ignores SIGINT and SIGTERM. It then stays a
   zombie until its parent runs again.
3. Open `/dev/ttyS3` and drive the mount. The account needs the `dialout` group.
4. To give the port back: send **SIGCONT** to the watchdog. It reaps the guider and
   restarts it without the `-H` flag, so there is no automatic homing.

> **Find these processes by exact name or PID** (`/proc/<pid>/comm`; the kernel truncates names to
> 15 characters, so the watchdog shows as `zwoair_daemon.s`). Do not match on
> the whole command line: a pattern match can hit your own shell (for example over ssh)
> and stop or kill it. This happened twice during the investigation.

Nothing persistent changes. None of these steps writes to flash, NVS or a file.

## Serial link

| parameter | value |
|---|---|
| device | `/dev/ttyS3` |
| line | **115 200 baud, 8 data bits, no parity, 1 stop bit**, raw mode, no flow control, `CLOCAL` (OBSERVED) |
| framing | a command is ASCII `:` + verb + optional argument + `#`. No line ending (OBSERVED) |
| replies | getters reply with a value ending in **`#`**. Some setters reply with a single **`1`** (accepted) or **`0`** (refused), with no `#`. **Motion commands send no reply** (OBSERVED) |
| round trip | about **55 ms** for a getter (OBSERVED) |
| concurrency | one command in flight at a time. Serialise all writers through one lock, and read until `#`, or until a lone `0`/`1`, or until a timeout (≈ 0.5 s) (OBSERVED; that's how our reference driver works) |

The guider's baud rate comes from a `/serial_baud_rate` setting (READ, guider strings).
115 200 is the observed value.

## Userspace interface

### Units

| quantity | value | evidence |
|---|---|---|
| counts per degree (both axes) | **20 480** | OBSERVED (counter vs `:GD` angle); READ + emulated: (reduction 144 × 256 counts per full step × 200 full steps) ÷ 360° |
| counts per axis revolution | 7 372 800 | derived |
| sidereal rate | **15.041 08″/s** | READ (constant in `compute_axis_scale`) |
| 1× sidereal on an axis | **85.567 counts/s** (85.6 measured) | READ + emulated; OBSERVED |
| rate unit for all rate commands | **multiples of sidereal (×)** | OBSERVED |
| accepted rate range | **0.25× to 1440×** | READ (`rate_in_range_0p25_1440` @42011fc0); the ceiling equals NVS `maxrate_limit` (default 1440) |
| 1440× | **≈ 6.0 °/s** (6.07 °/s measured) | OBSERVED |

The counter is in units of 1/256 full step whatever microstep mode the driver is in
(INFERRED from the scale: 256 × 200 × 144 / 360 = 20 480).

### Commands (verified on fw 2.0.3, OBSERVED 2026-12-11)

**Queries** (safe at any time):

| command | reply example | meaning |
|---|---|---|
| `:GV#` | `2.0.3#` | MCU firmware version |
| `:GVT#` | `19:49:17#` | build time |
| `:GU#` | `nNhHG010404990#` | status; see [`:GU` status](#gu-status) |
| `:GDr#` / `:GDd#` | `0.0000#`, `-90.0000#` | **axis angle in degrees** (the firmware's frame) |
| `:GFR2#` / `:GFD2#` | `0#`, `-3686400#` | **raw position counter** (signed integer, counts) |
| `:GR#` `:GD#` | `HH:MM:SS#`, `sDD*MM:SS#` | RA/Dec (needs site, time and alignment) |
| `:GA#` `:GZ#` | `sDD*MM:SS#`, `DDD*MM:SS#` | altitude/azimuth |
| `:Gg#` `:Gt#` | `+072*40:03#`, `+43*57:01#` | site longitude and latitude |
| `:GL#` `:GC#` `:GG#` `:GT#` | | local time, date, UTC offset, tracking rate |
| `:GLH#` / `:GLL#` | `85#`, `0#` | goto altitude limits, upper and lower (see [Limits](#limits)) |
| `:GAT#` | `e7#` | **unresolved** |

**Motion:**

| command | effect |
|---|---|
| `:Rvr<x>#` / `:Rvd<x>#` | Set the axis's **pending** rate to `<x>` × sidereal, a decimal (for example `:Rvr100.00#`). **On its own it does not change a moving axis** (OBSERVED; READ + emulated: it stores a pending value only, `rv_set_pending_rate_r` @42011ffc / `_d` @420121fc) |
| `:MT<dir><NN>#` | **Timed move**: move the axis that `<dir>` names (`e`/`w` → r, `n`/`s` → d) at its pending rate for **NN seconds, two digits, 01–10**. If the axis is already moving, this **retargets it live: new rate and/or new direction, with no stop** (OBSERVED; READ + emulated, `cmd_MT_timed_move` @4200a514 → `move_retarget_r` @4201258c). NN outside 01–10 is **ignored**: nothing moves (OBSERVED with `15`; READ, `mt_duration_valid_1_10` @42036a18) |
| `:R0#`…`:R9#` | Select table rate *n* for **both** axes, used by `:Mn/s/e/w` (READ, `select_table_rate` @42012420; table below) |
| `:RG#` `:RC#` `:RM#` `:RS#` | Named table rates: index 1, 2, 8, 9 (READ) |
| `:Mn#` `:Ms#` `:Me#` `:Mw#` | **Continuous** move at the selected table rate, **until `:Q`**. **No deadman** (OBSERVED) |
| `:Q#` | stop both axes, ramped (OBSERVED) |
| `:Qe#` / `:Qn#` | stop the r axis / the d axis only, ramped (OBSERVED) |
| `:TQ#` then `:Te#` | sidereal tracking on. The firmware is in EQ mode here, so **only the r axis tracks**, at 85.6 counts/s (OBSERVED) |
| `:Td#` | tracking off (OBSERVED) |
| `:hC#` | **home/park**: both axes run to their home positions. The r axis does a search pause and an approach. About 25 s. Done when `:GU` shows `H` (OBSERVED) |

**Goto and setup** (listed for completeness; **not** exercised by the reference driver):

| command | effect |
|---|---|
| `:Sr…#` `:Sd…#` `:St…#` `:Sg…#` `:SH0#` `:SC…#` `:SL…#` `:SG…#` | set target RA/Dec, site, time (as the guider sends them) (OBSERVED in the guider's log) |
| `:CE#` | a sync step the guider sends before a goto (OBSERVED in the log) |
| `:MS#` | goto the target. Untested: the vendor's own goto returned error 207 on this unit (OBSERVED) |
| `:SLH<n>#` / `:SLL<n>#` | **set** the goto limits; persisted to NVS (READ). **Changes stored settings: don't send without the owner's approval** |

#### Rate table (`:R0`–`:R9`)

READ from the image (10 IEEE-754 doubles at DRAM 0x3fc955c8). R9 = 6.0 °/s was confirmed live.

| index | command | × sidereal |
|---:|---|---:|
| 0 | `:R0` | 0.25 |
| 1 | `:R1` / `:RG` (guide) | 0.5 |
| 2 | `:R2` / `:RC` (centre) | 1 |
| 3 | `:R3` | 2 |
| 4 | `:R4` | 4 |
| 5 | `:R5` | 8 |
| 6 | `:R6` | 20 |
| 7 | `:R7` | 60 |
| 8 | `:R8` / `:RM` (find) | 720 |
| 9 | `:R9` / `:RS` (slew) | 1440 |

#### `:GU` status

Layout (OBSERVED, partly decoded; digit meanings READ from `cmd_GU_status` @42012bfc):

| position | example | meaning |
|---|---|---|
| 1 | `n` | `n` = not tracking |
| 2 | `N` | `N` = no goto in progress |
| 3 | `h` | new in 2.0.3, **unresolved**; changes when the top-sensor recalibration runs |
| 4 | `H` | `H` = both axes at home (parked) |
| 5 | `G` | new in 2.0.3, **unresolved**; changes with position 3 |
| next 2 digits | `01` | **unresolved** |
| next 2 | `04` | r-axis flag byte: bit0 = moving, bit2 = at home (OBSERVED) |
| next 2 | `04` | d-axis flag byte, same bits (OBSERVED) |
| next 2 digits | `99` | per-axis **rate band** (index 1–9 of the axis's current rate in the rate table) (READ, `rate_band_r/d` @4200bbb0 / @4200bc0c) |
| last digit | `0` | **motion mode**: 0 idle, 1 tracking, 2 goto, 3 moving (`:MT` / `:M`), **5 = d-axis top-sensor recalibration** (OBSERVED for 0, 1, 3, 5; READ for the set) |

### Device nodes

| node | role |
|---|---|
| `/dev/ttyS3` | the only interface. Group `dialout`; our account opened it as a member of that group (OBSERVED) |

There are no ioctls beyond the standard termios calls.

## Behaviour

### Velocity control without stopping

The firmware keeps two rates per axis:

- a **pending** rate, set by `:Rv`;
- an **applied target** rate, which the step generator ramps towards.

`:MT` copies pending into applied target, sets the direction and restarts the
duration timer. It **never calls a stop routine**, including on a direction reversal
(READ + emulated: 3 504 emulated ticks with four retargets, no stop function called).
A reversal is flagged and executed as a ramped turnaround by the step generator.

What we measured live (OBSERVED 2026-12-11):

| test | result |
|---|---|
| `:Rvr<x>` + `:MTe10` re-sent while moving, 50 → 200 → 400 → 25× | the rate follows at once (4.3k → 17.2k → 34.2k → 2.1k counts/s) and **never touches zero** |
| `:Rv` alone while moving | no change |
| r at 100× and d at 100×, then d → 300×, then r → 20× | each change affects **only its own axis** |
| r at −200×, then `:MTe10` | ramped turnaround in about 0.3 s, no extra command needed |
| `:MTw03` re-sent every 1 s, polled at 20 Hz | **no dip**; it stops 3 s after the last re-send |

**Required host behaviour for continuous velocity control:**

- For each axis at each change, send `:Rv<axis><|rate|>#` then `:MT<dir><NN>#`.
- **Re-send both at least once per second** while motion should continue. With NN = 03,
  the axis stops by itself within 3 s if the host stops sending. That is the
  **deadman**, and it is the main safety property of this interface.
- Treat rate 0 as `:Qe#` or `:Qn#`, not as `:Rv0`, because rates below 0.25× are refused.
- Use signed rates on the host side: r positive = `e`, d positive = `n`.
- Never use `:Mn/s/e/w` for unattended motion: they have no deadman.
- The vendor adds +1 to every rate it sends (its "anti-resonance" setting, e.g. `:Rvd1001.00#`
  for a 1000× jog) (OBSERVED in the guider log). Whether to copy that is up to the
  implementer.

### Step generation

READ, `mode3_move_tick` @420135dc, `axis_r/d_start_move` @4200b8e4 / @4200bb04, ESP-IDF
timer and GPIO calls.

- An ESP32 hardware timer-group ISR (in IRAM) toggles each axis's STEP GPIO. The step
  rate is the timer's alarm period. The timer runs all the time, and a per-axis
  "moving" flag decides whether the ISR emits steps.
- Speed is an integer, in × sidereal, that ramps towards the applied target. Within
  the motion task the firmware changes speed by **±1 per tick** when accelerating and
  **−2 per tick** when braking (READ + emulated, recalibration path; the tick period
  is INFERRED at about 2 ms). The ramp inside the ISR was **not emulated**
  (**unresolved** in detail).
- Step frequency = rate × 15.041″/s × (200 × microsteps × reduction) ÷ 360° ÷ 3600″/°.
  It is recomputed when the reduction setting changes (READ).
- Position is the ISR's **open-loop software step counter**, read with `:GFR2#` /
  `:GFD2#`. There is no closed loop.
- `:Q` brakes on a ramp: about 0.1 s from 100× (OBSERVED). From 1440×, the arm
  overshot about 2° after `:Q` (OBSERVED).

### Driver configuration (TMC, over SPI)

The host never sends these; they are listed so an implementer understands the motor
behaviour and the "profile" letters in the firmware. Values are READ from 1.4.8
(`tmc_configure_profile` @4200a8e0, `tmc_set_defaults` @4200a7e4) and are
`{register, value}` data.

| profile | when | CHOPCONF MRES | microsteps | GCONF | chopper |
|---|---|---|---|---|---|
| track (1) | slow motion and tracking | 1 | **128**, interpolated to 256 (`intpol`, CHOPCONF bit 28) | 0x85 | stealthChop |
| slew (2) | fast motion, including the recalibration move | 4 | **16** | 0x81 | spreadCycle |

| register / field | default |
|---|---|
| CHOPCONF TOFF / TBL | 4 / 1 |
| PWMCONF PWM_AMPL / PWM_GRAD / pwm_freq / pwm_autoscale | 0x80 / 4 / 1 / 1 |
| TPWMTHRS | 0x7F |
| IHOLD_IRUN IHOLDDELAY | 4 |

Run/hold current (IHOLD_IRUN, 5-bit, 0–31) comes from NVS, with these built-in
defaults (READ):

| NVS group | slew IRUN / IHOLD | track IRUN / IHOLD |
|---|---|---|
| axis 1 | 5 / 2 | 2 / 2 |
| axis 2 (`azm_*` keys) | 10 / 2 | 5 / 2 |

Which of NVS axis 1 / axis 2 is `r` and which is `d` is INFERRED (the `azm_*` key
names suggest axis 2 is the base). The profile switch is per axis and depends on speed
(READ, `axis_r/d_tmc_profile` @4200aaac / @4200ab90).

### Mechanics constants

| constant | value | evidence |
|---|---|---|
| full steps per motor revolution | 200 | READ |
| total reduction used for the scale | **144** (matches 20 480 counts/deg at 256 counts per full step) | READ + emulated; OBSERVED scale |
| harmonic-stage setter | accepts only 100 or 120, NVS key `redu_ratio` | READ (`set_harmonic_reduction` @42011434). How 144 splits into stages is **unresolved** |
| harmonic calibration | `harmonic_code` NVS key; periodic-error compensation | READ (strings); algorithm **unresolved** |

### Limits

#### Arm (d axis) range

| end | firmware angle (`:GDd`) | counter | what sets it |
|---|---|---|---|
| bottom | **−90.0°** (arm closed) | −3 686 400 | the park target (OBSERVED). No low-side sensor was found (READ) |
| firmware 0° | 0.0° | −1 842 720 | eyeballed as about level (OBSERVED 2026-12-11, provisional; to be remeasured) |
| top | **≈ 88.5–88.7°** | — | the d-axis **top sensor on GPIO 4**; see below (OBSERVED; READ + emulated) |

Counter and angle in the normal frame: angle = 90° + counter ÷ 20 480 (OBSERVED at park
and at 0°).

#### The top sensor and the automatic "bounce"

When the arm rises into the d-axis sensor, the firmware takes over, even during a
direct `:MT` jog (OBSERVED 2026-12-11). This behaviour is READ and emulated end to end
in 1.4.8: `d_top_sensor_watch` @4200f61c, `mode5_d_top_sensor_recalibrate` @4200f2b8,
`axis_d_event` @4200b280, `read_home_sensors_gated` @4200c314.

1. **Trigger:** a **rising edge** of the GPIO 4 sensor while the d axis is moving enters
   motion mode **5**. (The trigger is suppressed when moving `n` below −85°.)
2. The axis **brakes**, then **reverses to `s`** in the slew profile and accelerates
   towards 1440×.
3. On the way down the sensor **falls**. The counter at that edge is latched.
4. When the arm is **≥ 5.0° past the edge** (or after **9 999 ms**), it brakes and stops.
5. The counter is then **rewritten** so that the sensor edge is **+90°**. The new value
   is 90° minus the distance travelled past the edge. (−90° is used instead if the
   recalibration started while moving `s`.) Mode returns to 0.

Consequences an implementer must handle:

- **The ceiling is the sensor's physical position**, about 88.6° on this unit. No angle
  in the firmware says "stop here". After a calibration, the firmware *ignores* the
  sensor while the arm is between **88.9° and 90.9°** (READ, a mask window, not an
  activation window).
- **The final angle depends on approach speed.** Emulated: a 240× approach ends at
  **79.85°**, a 1440× approach at **76.3°**. The unit stopped at **79.84°** (OBSERVED).
- **The counter jumps** (observed −31 504 → +1 651 728). After a bounce, the
  counter-to-`:GDd` relation is shifted by a constant until the next park
  (OBSERVED; the 2.0.3 frame arithmetic is **unresolved**). Prefer `:GDd#` for angles,
  and park to restore the normal frame.
- **Detect it and stop commanding upward motion.** Treat any of these as "top limit
  hit": `:GU` mode digit = 5; `:GDd` decreasing while you command `n`; or a counter
  step much larger than the commanded rate allows. Then stop re-sending `n` moves.
  A host loop that keeps creeping up re-enters the bounce again and again (OBSERVED:
  about 10 times before we stopped it).
- These constants (mask window, 5° overrun, ±90° re-reference, 9 999 ms timeout) are
  **compiled into the firmware**. They are not NVS settings (READ).

#### Other firmware limits (READ, not exercised)

- Once the d axis is sensor-calibrated, a move `s` **below −85°** is refused
  (`d_soft_limit_minus85_when_calibrated` @42012ab8).
- After homing, the d counter is set to **−89.9°** (1.4.8 frame) (`home_complete_set_reference` @4200c3ec).
- The r axis's GPIO 38 sensor is used during `:hC#` homing. The r axis has no
  bounce behaviour like the d axis (READ). Its travel limits are **unresolved**.

#### Goto altitude limits (NVS; do not apply to `:MT` / `:M`)

| setting | range accepted | unit value | read / set | evidence |
|---|---|---|---|---|
| `limit_h` | 60–85° | 85 | `:GLH#` / `:SLH<n>#` | READ (`set_limit_h_60_85` @42012e78); OBSERVED read |
| `limit_l` | 0–30° | 0 | `:GLL#` / `:SLL<n>#` | READ (`set_limit_l_0_30` @42012e9c); OBSERVED read |

They are checked only by the goto planners, which refuse an out-of-range target with
error code 0x0D (READ, `goto_check_alt_limits` @4200e104 and two other planners).
**Jogs never check them**, so they do not protect a host that uses `:MT`.

### Feedback: stallGuard2

The firmware reads TMC **DRV_STATUS** (stallGuard2 load value) and has per-axis
stallGuard settings (`Axis1_stallGuard2`, `Axis2_stallGuard2`, and COOLCONF/TCOOLTHRS
writes) (READ, strings and register writes). **None of it is exposed over the serial
protocol** that we mapped. **Homing and the top limit use the GPIO sensors, not
stallGuard** (READ + emulated). What, if anything, the firmware does with stallGuard
(stall detection, current control) is **unresolved**. A host-side driver gets no
load or stall feedback. It must rely on the deadman, the sensor behaviour above, and
its own soft limits.

### Hardware safety limits an implementation must keep

- Rate ≤ **1440×** (≈ 6 °/s). The firmware clamps to this ceiling (READ).
- Always use the timed `:MT` move with **NN ≤ 3** for host-driven motion, re-sent every
  ≤ 1 s, so that a host crash stops the mount within 3 s.
- Arm: stay above −90° (park) and below about **88°**. Back off on any top-limit sign
  (above). Remember that a 1440× approach overshoots the sensor by several degrees
  before the firmware recovers.
- Stop (`:Q#`) before closing the port. Hand the port back to the vendor stack as in
  [Loading](#loading-taking-over-the-serial-port).
- Do **not** send `:SLH`/`:SLL` or other `:S…` setters that persist to NVS without the
  owner's approval. Do not flash the MCU: the vendor's update path re-flashes it from
  `/etc/zwo/esptool/`.

## Errors and log messages

| symptom | meaning |
|---|---|
| no reply to a motion command | normal; motion commands never reply |
| setter replies `0` | refused (out of range or wrong state) (OBSERVED for range checks; READ) |
| `:MT` with NN > 10 does nothing | out of range; silently ignored (OBSERVED) |
| `:GU` mode digit 5 | the d-axis top-sensor recalibration is running (OBSERVED) |
| vendor goto error 207 | the guider's error for the failed goto; mount not synced or aligned (OBSERVED, unresolved cause) |

The MCU's own log is not visible on ttyS3 in normal operation (OBSERVED: only replies
appear). The guider logs every byte it sends and receives to
`/tmp/zwo/log/log_guider*.txt` (`[write_port](tty_write)` / `[ReadCom]` lines). That log
is a ready-made capture of the vendor's command sequences (OBSERVED).

## Consumers

- `zwoair_guider` (stock, S50 firmware 4.27): opens `/dev/ttyS3`, sets the baud from
  `/serial_baud_rate`, and sends the extended-LX200 commands above. Format strings such
  as `:MTn%02d#` appear in its binary (READ, strings). Its jog is `:Qe# :Rvd1001.00# :MTn03#`
  (OBSERVED in its log). It reads the firmware version by running `strings` on
  `main.bin` (READ).
- Reference (ours; kept with the project's analysis files, not in this repository):
  - `seestar_mount.py`: the driver class. It provides
    `jog`, continuous `drive` with a 1 s heartbeat and a 3 s deadman, `stop`,
    `track_sidereal`, `park`, `counts` and `axis_deg`. Tested end to end on the unit.
  - `lx.py`: a raw command tool with timestamps.
  - `motion_tests.py`: the live tests in the table above.
  - `goto_d.py`: holds the arm at a firmware angle.

### Rust implementation notes

This is guidance only. The protocol contract above is the authority.

| need | crate | note |
|---|---|---|
| raw serial at 115 200 8N1 | `serialport`, or `nix::sys::termios` on the fd | raw mode, `CLOCAL`, no flow control; flush on open |
| one-in-flight command lock and the reply reader | `std::sync::Mutex`, or a single owner task (`tokio` + `tokio-serial`) | end the read on `#`, on a lone `0`/`1`, or after a ≈ 0.5 s timeout |
| deadman heartbeat | a 1 s interval task per active axis | re-send `:Rv` + `:MT…03`; stop the task means the axis stops within 3 s |
| process takeover | `nix::sys::signal::kill` + `/proc/<pid>/comm` | match exact names; never match on command lines |
| angle and coordinate maths | `f64` | counts ↔ degrees at 20 480/deg; × sidereal ↔ °/s via 15.041 08″/s |

Suggested shape: an `Axis { R, D }` enum. Velocity commands take a signed `f64` in ×
sidereal. Keep a state machine per axis (`Idle`, `Driving(rate)`, `Stopping`,
`TopLimit`). Make the top-limit detection a first-class state, not an error.

## Model variants

Only the S50 was examined. Other ZWO products are believed to use the same
ESP32 + LX200 board (INFERRED from the shared "harmonic mount" naming). The S30, S50 Pro
and S30 Pro mount firmware were **not** examined (**unresolved**).

## Version history

| version | where | status |
|---|---|---|
| 1.4.8 | rootfs image `main.bin` (`13bef898…`) | decompiled; motion subset renamed and partly emulated |
| 1.9.1 | separate download | not analysed |
| 2.0.3 | running on the unit | protocol OBSERVED |

Known differences between 1.4.8 (READ) and 2.0.3 (OBSERVED):

- The `:MT` argument is a duration in seconds (both versions). An early reading of the
  1.4.8 decompile guessed a rate band; it was wrong.
- `:GU` letters `h` and `G` are new in 2.0.3.
- The d-counter frame after a bounce differs (see [Limits](#the-top-sensor-and-the-automatic-bounce)).
- The pending/applied rate split behaves identically.

## Open questions

- `:GU` letters `h`/`G`, the first two digits, and `:GAT#`.
- The step ISR's ramp in detail (acceleration per ms at each rate), and the motion-task tick period.
- The 2.0.3 counter frame after a top-sensor bounce.
- r-axis travel limits, and what the GPIO 38 sensor marks physically.
- Whether stallGuard is used for anything in normal operation.
- How the total reduction of 144 splits into the belt/first stage and the harmonic stage (100 or 120).
- The exact TMC part, and whether the unpopulated per-axis footprints on the board are a
  second sensor or an encoder input (needs a board photo).
- The firmware-0° vs true-level offset (provisionally ≈ 0°, to be remeasured with an inclinometer).
- Goto (`:MS#`) behaviour and error 207.
