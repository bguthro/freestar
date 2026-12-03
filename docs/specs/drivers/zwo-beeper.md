# `zwo-beeper`: PWM buzzer with ring patterns

> Clean-room specification. Written from analysis of ZWO's shipped binary
> module(s) listed under "Sources", observation of a unit, and public
> documentation. Contains no ZWO code. Implementations must be written from
> this document, public datasheets and public GPL source only.

Status: draft. Labels: **READ**, **OBSERVED** (date), **INFERRED**, **DOC**,
**unresolved** (see [README](README.md)).

## Sources

| build | file | sha256 | `.modinfo` |
|---|---|---|---|
| S50, packages v3.3.1–v3.5.0 | `iscope/others/S50/zwo-beeper.ko` | `51a018e28553…` | licence GPL, description "ZWO PWM beeper driver", alias `platform:zwo-beeper`, vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8` |
| common (installed on the S30, and on `S30P` units while that folder existed), v2.6.1–v3.5.0 | `iscope/others/zwo-beeper.ko` | `46d602859d34…` | the same |

The two builds decompile to identical code and differ only in build host
(READ). Provenance (READ, DWARF): one source file, `zwo-beeper.c`
(`…/zwo/sdk/beeper_ko/`).

## Absent on firmware 7.75

The 7.75 S50 has no `zwo-beeper` module loaded, no beeper DT node and no
`/dev/zwo-beeper`. The candidate PWM (`ff430020.pwm`) is unrequested
(OBSERVED 2026-12-02, see [observations](observations-2026-12.md)). The S50
started getting the beeper with package **v3.3.1** (READ, v3.5.0 update
scripts):

- `update_package.sh` installs `S50/zwo-beeper.ko` (and the package
  `pwm_gpio.ko`) into `/lib/modules/4.19.111/kernel/drivers/misc/` and runs
  `depmod`.
- The S50 boot images in the package (`update.img`, and `update_ext32k.img`
  for boards whose Wi-Fi 32 kHz clock comes from the PMIC) carry a `beeper` DT
  node (below). They are written when the running kernel is older than the
  package's (see [s50-ota-boot-images](../../validation/s50-ota-boot-images.md)).
- `asiair.sh` loads the module with `insmod` if `zwo_beeper` isn't loaded.

On 7.75, sounds come from **audio playback**: `zwoair_imager` runs `aplay` on
WAV files in `/home/pi/ASIAIR/sound/` (203 files in v3.2.0, named by language
and index, for example `en4.wav` and `fr8.wav`). `asiair.sh` primes the sound
card with `amixer` and a silent `aplay` (READ). The imager's beep-volume
setting (`SetBeepPwmPercent`, 0–100, stored as
`setting2/imager/beep_volume_percent`) controls that audio volume, not this
driver (READ).

## Purpose and hardware

The driver drives a buzzer from one hardware PWM channel. A ring is a sequence
of `counts` tones, each `duration` ms long at `freq` Hz and `duty` %, with
`intervals` ms of silence between them. It runs from a workqueue and can be
stopped at any time (READ).

## Loading

Module `zwo_beeper` (file `zwo-beeper.ko`), no parameters. On the S30 it is
loaded by `rc.local`; on the S50 (v3.3.1+) by `asiair.sh` (READ). The platform
driver name is `zwo-beeper`.

## Device-tree binding

Evidence for this section: READ, `zwo-beeper.ko` `51a018e2…`, `zwo_beeper_probe`; DT node from the v3.5.0 S50 `update.img` DTB.

As shipped in the v3.5.0 S50 boot image (READ, extracted DTB):

```
beeper {
    compatible = "zwo-beeper";
    pwms = <&pwm_ff430020 0 5000 PWM_POLARITY_INVERTED>;
    status = "okay";
};
```

| property | required | meaning |
|---|---|---|
| `compatible = "zwo-beeper"` | yes | the module has no OF modalias, so it isn't autoloaded; it is loaded explicitly (READ). How the node binds to the driver is **unresolved** (an OF match table may exist without a `MODULE_DEVICE_TABLE`) |
| `pwms` | yes | the first PWM is used. Probe fails if it can't be obtained (deferral is passed through) |
| `beeper-hz` | no | the default tone frequency; **1000 Hz** when absent. Not validated (a value of 0 would divide by zero) |

Probe applies an enabled, 0 % duty, normal-polarity state to check the PWM,
then switches it off (READ). Ringing uses the PWM's current polarity, which
after probe is normal. So the DT's inverted flag has no effect while ringing
(INFERRED).

## Userspace interface

### Device node

`/dev/zwo-beeper`, misc, dynamic minor. open binds the file to the single
beeper; there is no read or write (READ).

### ioctls

Evidence for this section: READ, `zwo_beeper_misc_ioctl`, `set_status`; enum values from DWARF.

Magic `'a'` (0x61). Each argument is a `u32` (READ):

| # | number | name | semantics |
|---|---|---|---|
| 1 | `0x40046101` | SET_FREQ | Hz, **20–20000**, else `-EINVAL` |
| 2 | `0x80046102` | GET_FREQ | |
| 3 | `0x40046103` | SET_DURATION | tone length, ms (not validated) |
| 4 | `0x80046104` | GET_DURATION | |
| 5 | `0x40046105` | SET_COUNTS | number of tones; 0 means a start rings nothing |
| 6 | `0x80046106` | GET_COUNTS | |
| 7 | `0x40046107` | SET_INTERVALS | silence between tones, ms |
| 8 | `0x80046108` | GET_INTERVALS | |
| 9 | `0x40046109` | SET_DUTY | percent. Not validated; above 100 the PWM's existing duty is used (READ) |
| 10 | `0x8004610A` | GET_DUTY | |
| 11 | `0x4004610B` | SET_STATUS | 1 = start, 0 = stop (see [Behaviour](#behaviour)) |
| 12 | `0x8004610C` | GET_STATUS | 0 Unused, 1 Ringing, 2 Awaiting (in an interval) |

- Any other command gives `-EINVAL` ("%d is not zwo beeper cmd!").
- A fault copying **out** gives `-EFAULT`.
- A fault copying **in** is not reported: the value is taken as 0 (READ). An
  open driver should return `-EFAULT` instead.

### sysfs

Evidence for this section: READ, `*_show` / `*_store` (`freq_store`, `status_store`, …).

There are attributes on the platform device, `freq`, `duration`, `counts`,
`intervals`, `duty` and `status`, with the same meanings (READ):

- the numeric attributes read and write decimal (`freq` enforces 20–20000);
- reading `status` gives `Unused`, `Ringing` or `Awaiting`;
- writing `start` or `stop` to `status` starts or stops a ring. Any other text
  gives `-EINVAL`; `start` while busy gives `-EBUSY`.

## Behaviour

Evidence for this section: READ, `zwo_beeper_probe` (defaults), `zwo_beeper_work`, `set_status`, `stop_ringing`, `zwo_beeper_remove`.

Defaults after probe: `freq` 1000 Hz (or `beeper-hz`), `duration` 1000 ms,
`intervals` 1000 ms, `counts` 1, `duty` 50 % (READ).

- **Start** (only when Unused): a ring runs in the background. For each of the
  `counts` tones:
  - the PWM is enabled with period = 10⁹ / `freq` ns and duty =
    `duty`% of that period, rounded to the nearest ns, for `duration` ms
    (status Ringing);
  - then it is disabled;
  - before every tone but the first, the driver waits `intervals` ms (status
    Awaiting).

  When the ring ends the status returns to Unused. Starting while busy gives
  `-EINVAL` (ioctl) or `-EBUSY` (sysfs).
- **Stop** interrupts any tone or interval at once (the waits are
  interruptible), switches the PWM off and returns to Unused. Stop while Unused
  does nothing and succeeds.
- Settings changed while ringing take effect at the next start: the
  background job reads them when it begins (INFERRED from the read order).
- Module removal stops any ring, then removes the sysfs group and device (READ).

## Errors and log messages

Each setter logs "<setter>: got %d" at info level, for example "set_freq: got
1000" (READ). Errors: "Failed to request PWM device: %d", "failed to apply
initial PWM state: %d", "Unrecognised option: %s", "%s is some error, please
check!" (impossible status, returns -1). Nothing parses these.

## Consumers

- **`beeper`** (`/home/pi/ASIAIR/bin/beeper`, present on 7.75 and in v3.5.0,
  READ from strings): `beeper -c COUNT -d DURATION -f FREQ -i INTERVAL`. It
  opens `/dev/zwo-beeper`, sets the values, starts the ring and polls the
  status.
- **`zwoair_imager`** runs `beeper -c 2 -d 100 -i 100` (two short beeps) on
  delayed shutdown (`DelayShutdownFunc`, READ; the same string is in v3.2.0).
  On a 7.75 S50 this has no effect, because the device doesn't exist.

## Model variants

The S30 (and `S30P` units, while that folder existed) use the common build, loaded from `rc.local`. A
2025-05-14 comment in the update script says a new build fixed "abnormal
beeper noise caused by ripple" on "30 and 30P" (READ, `update_package.sh`, translated). The
S50 build is functionally identical.


Naming: the shipping **S30 Pro and S50 Pro are 64-bit** (`iscope_64`, Linux 6.1 aarch64; owner's statement, consistent with the packages). The 32-bit packages v2.6.1–v3.3.1 also carry **`S30P` / `S50P`** folders (imx585/imx586 sensors, `dw9800` focus motor), and the 32-bit update script handles a unit reporting itself as `S30P` (READ, `update_package.sh`). These folders disappear in v3.4.0, when the 64-bit Pro packages appear, so they most likely served pre-release 32-bit Pro hardware (INFERRED); no shipping 32-bit Pro model is known. The 64-bit packages ship no `zwo-beeper.ko`.

## Version history

- **common:** unchanged v2.6.1–v3.5.0.
- **S50 build:** first shipped in v3.3.1, unchanged through v3.5.0 (READ,
  sha256 index).

## Open questions

- How the `compatible = "zwo-beeper"` node binds without an OF modalias.
- Whether the buzzer sits on `ff430020` channel 0 on every S50 board, or only
  on revisions with the v3.3.1+ DT.
- Behaviour when `duration` or `intervals` is 0 (a zero-length wait).
