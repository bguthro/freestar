# Open ZWO misc drivers: provenance and results

Open GPL-2.0 replacements for seven ZWO kernel modules on the Seestar S50:
`pwrled_gpio` (power LED), `eaf` (focuser pulse generator), `pwm_gpio`
(GPIO and software-PWM channels, including the dew heater), `zwo-beeper`
(PWM buzzer, not installed on firmware 7.75), `imx462` (the camera
sensor), `video_rkcif` (the CIF capture driver) and `ak09915` (the
magnetometer, an IIO driver). The sources are in
`drivers/zwo/`. They build out of tree against the gcc6 4.19.111 object tree
(`tools/kernel/build-zwo-drivers.sh`), and `modinfo -F vermagic` gives stock's
exact `4.19.111 SMP preempt mod_unload ARMv7 p2v8`.

The first three were validated on 2026-12-02 and 2026-12-03 by **runtime swaps** on the unit (firmware
7.75, app 3.2.0), with the stock kernel. `/lib/modules` and `rc.local` were not
touched, so a reboot always loads stock. Making the open drivers the default
is out of scope here.

`zwo-beeper` has no stock counterpart on the unit to swap with: the 7.75 S50
has no beeper DT node and no `zwo-beeper` module. It is built and host-tested
only; see [`zwo-beeper`](#zwo-beeper-built-load-only-check-on-the-unit) under Results.

`imx462` (the camera sensor) is the public Firefly driver with ZWO's
documented changes applied. A runtime reload of the camera stack took the
unit offline on 2026-12-03 (`kernel-source.md`), so it was tested with a
**boot-time load on 2026-12-04**, together with `video_rkcif`. See
[`imx462`](#imx462-boot-time-test-2026-12-04).

`video_rkcif` (the Rockchip CIF capture driver, `video_rkcif.ko`) is the
public Firefly v2.2.5e `rockchip/cif` driver with ZWO's documented
changes applied. It had the same boot-time test on 2026-12-04, together
with `imx462`. See
[`video_rkcif`](#video_rkcif-boot-time-test-2026-12-04).

`ak09915` (the compass magnetometer, `ak09915.ko`) has no public source;
it was written from a full behavioural spec. It is built and host-tested
only: **not run on the unit**. See
[`ak09915`](#ak09915-built-not-run-on-the-unit).

Plans: `docs/superpowers/plans/2026-12-02-open-misc-drivers.md` and
`docs/superpowers/plans/2026-12-03-open-zwo-beeper.md`. Harness:
[`tools/validation/drivers/`](../../tools/validation/drivers/README.md).


> **Rename (2026-12-04).** The project was renamed from seestar-os to
> Freestar after these runs. On the unit, the runs used
> `/home/pi/seestar-open`, `seestar-open-camera.sh`/`.conf` and the kernel-log
> marker `seestar-os: …`. This document now writes them with the new names
> (`freestar-open`, `freestar:`). The module hashes recorded below are the
> builds that ran on the unit, with `MODULE_AUTHOR("seestar-os")`. The rebuilt
> modules differ only in that string; see "Rebuilt after the rename".

## Provenance

### Inputs

| driver | spec (revision when implemented) | commit named in the source headers | implementation commits |
|---|---|---|---|
| `pwrled_gpio` | [`pwrled_gpio.md`](../specs/drivers/pwrled_gpio.md) (`5584ff2`) | `98194cd` (logic), `460123a` (module) | `460123a`, `cc9bedd`, `7ea23b6` |
| `eaf` | [`eaf.md`](../specs/drivers/eaf.md) (`5584ff2`) | `cc9bedd` (logic), `4208978` (module), ramp corrected at `52ae858` | `c6a2e77`, `52ae858`, `d557160`, `7ea23b6` |
| `pwm_gpio` | [`pwm_gpio.md`](../specs/drivers/pwm_gpio.md) (`b48412b`) | `d557160` (logic), `169f579` (module) | `169f579`, `3c936e8`, `f45733b` |
| `zwo-beeper` | [`zwo-beeper.md`](../specs/drivers/zwo-beeper.md) (`24e6237`) | `24e6237` (logic and module) | `26fa026` (logic), `cc2e71e`, `eb174fe`, `a7e9b58` (module) |
| `imx462` | [`imx462-zwo-delta.md`](../specs/drivers/imx462-zwo-delta.md) (`437b979`) | `437b979` (logic and module) | `b8f806b` (public base), `d3394e3` (logic), `ed90def` (build), `15df734`, `a042338`, `c01b776`, `e17bcd1`, `9b8eca1`, `bf84028`, `4312f5c`, `13fec39` (delta), `b1e81e0` (review fixes), `9fc1011` (spec `fbfdfeb`), `c61185d` (spec `e592a4e`) |
| `video_rkcif` | [`video_rkcif-zwo-delta.md`](../specs/drivers/video_rkcif-zwo-delta.md) (`de7ced1`, then `bcf60b3`) | `de7ced1` (§1–§3), `bcf60b3` (§2 second forward, §4, §5) | `6cc86d4` (public base), `cb76549` (build), `5cc88b2` (§1, with the logic header), `6d9546d` (§2), `2a5e556` (§3); round 2 from `bcf60b3`: `77be032` (§4, with tests), `404e5a7` (§2 second forward), `9542067` (§5) |
| `ak09915` | [`ak09915.md`](../specs/drivers/ak09915.md) (`e33e2ea`) | `e33e2ea` (logic and module) | `882f164` (logic, with tests), `5dc321b` (module), `24cd516` (log device fix) |

The first three also used [`observations-2026-12.md`](../specs/drivers/observations-2026-12.md)
(`68783cc`, pin and channel tables) and the spec rules in
[`README.md`](../specs/drivers/README.md) (`9b59a93`). The specs did not change
during implementation: `git diff 98194cd 3503d41^ -- docs/specs/drivers/` is
empty: the specs did not change while the modules were first written. From
`3503d41` on, each spec commit (`git log 98194cd.. -- docs/specs/drivers/`)
records what the unit showed:

- `3503d41` (with this document): `eaf` ramp rate (a decrement every second
  pulse, 359 ms for 400 at 0.5 ms), STOP after a self-ended train and the
  remaining count after STOP; `pwm_gpio` GET_PWM default, channel 7's boot
  state, and SET_MODE to the current mode marked INFERRED; `pwrled_gpio`
  stock conformance confirmations.
- `bc977e6`: `eaf` ENABLE high blocks steps (the gating check).
- `65ed66c`, `8184764`, `6383983`: `pwm_gpio` channel 7 is the mount
  controller enable (strings, then the function test), and its boot
  timeline.
- `791fc1b`: `pwm_gpio` power port 1 runs as PWM at idle; this also took
  channel 7 (`esp`) off the list of unresolved channel roles.

The ramp and STOP results in `3503d41` had already reached the code before
that commit, as black-box results (`52ae858`/`d557160`, Ruling 11;
`4208978`, Ruling 9). Module commits did continue after `3503d41`:
`7ea23b6` (`.suppress_bind_attrs` and `mutex_destroy` in `pwrled_gpio`, an
`eaf` comment), `414b864` (an `eaf` comment) and the deferred minors
(`25259f4`, `ac07d51`, `35b5705`). Those came from code reviews, not from
the later spec text: none of them uses a fact first written in a spec commit
after `98194cd`.

Each implementer worked from:

- the specs in `docs/specs/drivers/` listed above;
- public kernel source: the public 4.19.111 tree this project builds
  (Firefly `rv1126_rv1109/linux_release_v2.2.5e`). It was used for kernel API
  behaviour, for example that `pinctrl_gpio_direction` takes a mutex, and to
  keep to APIs present in both 4.19 and 6.1 (gpiod descriptors, hrtimer,
  miscdevice, `devm_*`);
- **black-box results of the stock modules running on the unit**, which the
  clean-room rules allow (design D4/A2): the STOP return after a self-ended
  train (Ruling 9), the ramp timing of 400 pulses at 0.5 ms (Ruling 11), and
  the GET_PWM default of (1,000,000,000, 0) on `pwm_gpio` channel 5. These
  went into the code and are recorded in the specs by this commit.

The holder tooling (`swap.sh --stop-holders`, not a driver) also used one
fact about the imager. The controller, not an implementer, ran `strings` on
the `zwoair_imager` binary on the unit and learned that the imager relaunches
the file server (`zwoair_file_server`). That fact was used only for the holder
tooling (the file-server relaunch wait and fallback), never for any module.

**`zwo-beeper`** (2026-12-03) was written by one implementer session from
`zwo-beeper.md` as of `24e6237`, the plan's rulings, this repository's other
open drivers (structure only) and the public 4.19 tree:
`drivers/input/misc/pwm-beeper.c`, `include/linux/pwm.h` and
`drivers/pwm/core.c` (the PWM state API, and that `pwm_apply_state` rejects a
duty above the period). No observed stock results were used: there is no
stock beeper on the unit to observe. The session did not connect to the unit.

**`imx462`** (2026-12-03/04) was written by one implementer session from
`imx462-zwo-delta.md` as of `437b979` (a delta against the public driver),
[`observations-2026-12.md`](../specs/drivers/observations-2026-12.md) (the
S50 DT), the plan `docs/superpowers/plans/2026-12-03-open-imx462.md`, this
repository's other open drivers (structure only) and the public 4.19 tree:
`drivers/media/i2c/imx462.c` (copied verbatim as the base, sha256
`4ea7956a3141f6f21ffa16662964de7bf71f6829b30242a29897f6cb4fc467e9`,
version 00.01.00), `include/uapi/linux/rk-camera-module.h` (the plan named
`rkmodule.h`, which this tree doesn't have; the RKMODULE ioctls are in
`rk-camera-module.h` and end at `BASE_VIDIOC_PRIVATE + 19`), and the
hrtimer, PWM, gpiod and regulator headers. No observed stock results were
used beyond those already in the spec. The session did not connect to the
unit.

**`video_rkcif`** (2026-12-04) was written by one implementer session from
`video_rkcif-zwo-delta.md` as of `de7ced1` (a delta against the public
driver), and then, for round 2, as of `bcf60b3` (the spec READ that
added the §4 sanity-check tolerance, the §2 second forward and §5), the plan `docs/superpowers/plans/2026-12-03-open-video-rkcif.md`,
`drivers/zwo/include/zwo_rkmodule.h` (the sensor-offset ioctl, from the
`imx462` work), the open `imx462` (to see what it reports) and the public
4.19 tree: `drivers/media/platform/rockchip/cif/` (its 15 `.c`/`.h` files
copied verbatim as the base, driver version v00.01.0a; `capture.c` sha256
`94050862802310e0da30c62ba9951319682623f3df7205bc59c6937c79aadb4f`), its
`Makefile` and `Kconfig` (which objects make up the module),
`include/media/v4l2-subdev.h` (`v4l2_subdev_call` returns `-ENODEV` for a
NULL subdev and `-ENOIOCTLCMD` for a missing op) and `scripts/Makefile.lib`
(the composite-module rules). No observed stock results were used. The
session did not connect to the unit.

**`ak09915`** (2026-12-04) was written by one implementer session from
`ak09915.md` as of `e33e2ea` (a full behavioural spec: there is no public
source to apply a delta to), the plan
`docs/superpowers/plans/2026-12-04-open-ak09915.md`, this repository's other
open drivers (structure only) and the public 4.19 tree:
`include/linux/iio/{iio,trigger,trigger_consumer,triggered_buffer,sysfs}.h`,
`drivers/iio/industrialio-core.c` (`of_iio_read_mount_matrix` and its
identity message, and `iio_dev_release` dropping the current-trigger
reference), `drivers/iio/industrialio-trigger.c`,
`include/linux/timekeeping.h` (`ktime_get_boot_ns`), `include/linux/pm.h`
(`UNIVERSAL_DEV_PM_OPS`) and `lib/vsprintf.c` (how `%#x` prints zero).
Mainline `ak8975.c` was not opened. No observed stock results were used
beyond those already in the spec. The session did not connect to the unit.

### Statement

No driver binary, decompiler output or unpacked firmware copy was read by
anyone writing module code. Each driver task
was given to a fresh agent session that had never loaded decompiler output.
Those sessions never connected to the unit (Ruling 1), and their dispatches
carried no ZWO details from outside the specs (Ruling 3), apart from the
observed stock results and the tooling fact above. Every source file starts
with `// SPDX-License-Identifier: GPL-2.0` and names the spec and commit it
was written from.

## Results

The device runs were on 2026-12-02 and 2026-12-03, each approved by the owner
in advance. The 2026-12-02 `eaf` and `pwm_gpio` runs happened overnight, so nobody watched them; the
`pwrled_gpio` A/B had the owner watching. Hashes are sha256 prefixes. Those
in the "ours tested on the unit" column are of the `.ko` actually copied to
the unit; those in the last column are local builds that were never copied
there. The builds up to and including the 2026-12-03 retest were **not
bit-reproducible**: the random build directory was embedded in the object, so
those hashes identify the file that was tested, not the source. Since
`cadb25f` the build uses a fixed path and is reproducible: two builds of the
same source give identical hashes.

| driver | stock `.ko` | ours tested on the unit | later builds (**not run on the unit**) |
|---|---|---|---|
| `pwrled_gpio` | `432c7108f678` | `dcb8680d03eb` (built at `cc9bedd`) | `4ee66579cdb8` (`7ea23b6`: `.suppress_bind_attrs`, `mutex_destroy` in remove) |
| `eaf` | `7039f119c5c3` | `9d24f873a9ac` (built at `d557160`) | `4949bea53298` (`7ea23b6`: re-arm comment, `mutex_destroy` in remove) |
| `pwm_gpio` | `88ff9a7788fc` (factory rootfs build) | `42f0c5d619db` (built at `2c1067e`) | `de925d608f9b` (`f45733b`: timer comment, `mutex_destroy` in remove; Ruling 13), then `36308d6e3b81` (rebuilt with the others, same source as `f45733b`) |

Only the "ours tested on the unit" column was run on the unit. Every module
was rebuilt after the final review. The rebuild (`tools/kernel/build-zwo-drivers.sh`) gave vermagic
`4.19.111 SMP preempt mod_unload ARMv7 p2v8` for all three.

**Retest of rebuilt modules (2026-12-03, owner present):**

- **ENABLE gating** (`enable_gating_check` on stock `eaf`, focuser at 1563): the
  owner watched 20 + 20 pulses at 1.5 ms with ENABLE high and saw and heard
  nothing. As a positive control, a normal 100-step move out and back (ENABLE
  low) was clearly noticed. ENABLE high blocks steps: OBSERVED.
- **`eaf` `4949bea53298`** (holders stopped, `--gating confirmed`): 14 PASS, no
  SKIP, including `rmmod_during_train` (rmmod during a running train) and the
  gated `start_stop_storm` (STOP 0–2 ms after START, which covers the
  STOP-versus-expiry race). `ramp_500us_duration` 359.3 / 358.9 ms; STOP
  returned 67; step ledger +0; dmesg clean. Swapped back to stock
  `7039f119c5c3`.
- **`pwrled_gpio` `4ee66579cdb8`:** 8 PASS, including `rmmod_during_breathe`;
  style restored to `2`; dmesg clean. Swapped back to stock `432c7108f678`.
- **`pwm_gpio` `36308d6e3b81`:** 9 PASS. With holders stopped,
  `rmmod_during_pwm` and `rmmod_during_pwm_running` PASS. Heater 9.4 % of 2524
  samples at 10 %; dmesg clean. The `pwm_restore.py` re-check loop restored
  channel 7 automatically after every reload. After the first swap it reported
  power port 1 (GPIO 110) changing from `out lo` to `out hi`: the imager drove
  it during the run, and the tool only warned. Its final state, `out hi`, is the
  boot state in the observations table. Swapped back to stock `88ff9a7788fc`,
  and the other 13 lines match the pre-run snapshot.

**Deferred minors (run on the unit 2026-12-03).** Rebuilt at `331e839`
with the deferred-minor fixes (`pwrled_gpio`: probe writes the initial mode
under the lock; `eaf`: SET_MODE keeps the stored level when the direction
change fails; `pwm_gpio`: a floored high phase no longer stretches the
period). Two consecutive builds gave identical full sha256s; vermagic
`4.19.111 SMP preempt mod_unload ARMv7 p2v8` for all three:

| driver | sha256 |
|---|---|
| `pwrled_gpio` | `16332af8ff893c6c7a327623ae42bc7ca132d7fec99a69641eb00d926edf0467` |
| `eaf` | `e91fc6723cd675d02b334837803c55e464892334911f32075af982a6377c8351` |
| `pwm_gpio` | `98f2d529b47baff06e5875c3f0bf3cc7836d485081a68fc8709d82f617efb725` |

New conformance cases: `eaf` `get_level_mode2_einval`,
`set_level_outside_mode1_einval`, `set_mode_leaving_2_halts`,
`efault_bad_pointer`, `unlimited_train_counts_down`; `pwrled_gpio`
`previous_group_off`; `pwm_gpio` `set_mode_same_mode` (the last two take the
stock run's value with `--stock-ref`).

Retest after deferred minors (OBSERVED 2026-12-03, one detached run, the
imager and the node's holders stopped for each conformance run):

- **Stock reference runs of the new cases:** all 7 PASS.
  - `previous_group_off`: `85=hi,86=lo,87=lo`.
  - `set_mode_same_mode`: GET_LEVEL 1, GPIO 82 `out hi` after the second
    SET_MODE 1.
  - `set_mode_leaving_2_halts`: remaining 367 both before and after SET_MODE 0
    and 50 ms later; the line is `in lo`, and STOP afterwards returns 0.
  - `unlimited_train_counts_down`: GET_PWM count 4294967295; remaining counts
    down from 4294967295; STOP returns the completed count (34).
- **`pwrled_gpio` ours (`16332af8ff89`):** 9/9 PASS, `previous_group_off`
  matching stock.
- **`eaf` ours (`e91fc6723cd6`):** 19/19 PASS, including `rmmod_during_train`
  and all five new cases with the same values as stock (STOP 33 against 34:
  the train is stopped after about 50 ms, so the count varies). The step
  ledger is +0; the focuser ended where it started.
- **`pwm_gpio` ours (`98f2d529b47b`):** 12/12 PASS, including both rmmod
  cases and `set_mode_same_mode` matching stock.
- **After the run:** all three stock modules were back, there were no new
  kernel-problem lines in dmesg, the mount answered, and the services were
  running.
- **One harness bug found:** each rmmod case in `pwm_gpio_conf.py` saved a new
  snapshot. The second save recorded the first reload's inputs, so channel 11
  (GPIO 78, `out lo` at boot) was left an input. Channel 7 was restored anyway
  (its special case), and channel 11 was put back by hand. Fixed in `d3a75cf`:
  the snapshot is now taken once per run. Rerun on the unit the same day:
  `pwm_gpio` ours 12/12 PASS; the snapshot still held channel 11 `out lo`
  after both reloads; all of 6–13 were restored, and all 14 lines matched the
  pre-run state on ours and again after the swap back to stock (apart from port
  1's PWM level).

### `pwrled_gpio`

- **Stock conformance:** 7 PASS, 1 SKIP (`rmmod_during_breathe` applies to
  ours only). The imager's style was restored to `2`. A first attempt aborted
  before any case because a zombie `zwoair_imager` matched `pgrep`; the stop
  check was fixed (`8b132af`) and the run repeated.
- **Ours conformance:** 8/8 PASS, including `rmmod_during_breathe`. At probe,
  lines 85 and 86 were high and 87 low, as the spec says (Ruling 5).
- **A/B** (`led_cycle.py`, owner watching): the line states for every command
  were identical to stock's, and the owner judged the colours and patterns
  "Same as stock". Only ours was run that session; the stock colours came from
  the baseline recorded the same day (Ruling 6).
- Stock was then restored (`432c7108f678`, style `2`).

### `eaf`

- **Holder dry run** (stock to stock, `--stop-holders`): rc 0. The imager
  relaunched the file server, and the holders (the imager and the `sudo`
  wrapper) came back.
- **Stock conformance** (`--gating unconfirmed`, first direction 0, focuser at
  1563): 12 PASS, 1 FAIL, 1 SKIP (`rmmod_during_train`, Ruling 10).
  - The FAIL was `count_and_remaining`: STOP after a train that had ended by
    itself returned 20, not 0. That is the stock behaviour, so the test was
    changed to expect the configured count (Ruling 9, `4208978`).
  - In that first run, `ramp_500us_duration`: **359.0 / 359.9 ms** (two legs
    of 400 pulses at 0.5 ms).
  - `stop_returns_completed`: return 66, 66 counted before STOP, mode 0 after
    STOP, remaining 334.
  - Step ledger +0; static outputs restored.
  - **Re-run on stock with the corrected test** (2026-12-03, focuser at 1563):
    13 PASS, 1 SKIP (`rmmod_during_train`). `ramp_500us_duration`
    359.9 / 360.1 ms; `stop_returns_completed` returned 67; step ledger +0.
- **Ours** (`9d24f873a9ac`): `/dev/eaf-misc` was `crw-rw-rw-`, the probe logged
  13 channels, and the idle line states matched the spec. Conformance gave 13
  PASS and 1 SKIP (`rmmod_during_train`, Ruling 10).
  - `ramp_500us_duration`: **359.1 / 359.3 ms** (stock 359.0 / 359.9).
  - `stop_returns_completed`: return 66, remaining 334 (the same as stock).
  - Ledger +0; dmesg clean.
- **A/B, `focuser_move.py`** (+100 and back), ours twice and stock twice in
  the same session: the trains were identical (1.5 ms period, duty 50, count
  100, backlash 0, DIR low then high, ENABLE low while moving, end state mode
  2, remaining 0, STEP `out/lo`). Each train took 0.14–0.16 s.
  `en_release` was 0.85 s or 1.85 s on **both** stock and ours. That timing is
  the imager's polling, not the driver. The focuser was back at 1563.
- **Manual rmmod** (Ruling 10): ours was removed by the swap back to stock,
  with the train stopped and ENABLE high. dmesg was clean, stock
  `7039f119c5c3` reloaded, and the holders were restored.

### `pwm_gpio`

Conformance drives channel 5 (the heater, GPIO 82) only.

- **Stock conformance:** 9 PASS, 1 SKIP (`rmmod_during_pwm`, ours only). The
  heater case read 10.1 % high over 2663 samples, and the START/STOP storm
  added 0 dmesg lines. Channel 5 was mode 0, GET_PWM (1000000000, 0), `in lo`,
  before and after.
- **Holder dry run** (stock to stock, `--stop-holders`, run detached with
  `setsid`): rc 0. The imager, file server and `air_ble` were restored, and SSH
  was unaffected.
  - **Finding:** after the reload, channel 7 `esp` (GPIO 84) stayed `in lo`.
    It had been `out hi`, and nothing re-drove it, even 60 s later. It was
    restored by hand (SET_MODE 1, SET_LEVEL 1). All other lines matched. See
    Ruling 12.
- **A/B, `heater_duty.py`** (10/20/30/80 %, the percentage of samples high):

  | | 10 % | 20 % | 30 % | 80 % | final line |
  |---|---|---|---|---|---|
  | stock | 10.2 | 20.2 | 30.8 | 81.5 | `gpio-82 out lo` |
  | ours | 10.2 | 20.0 | 30.8 | 80.0 | `gpio-82 out lo` |

- **Swap to ours:** rc 0, holders restored. Compared with the snapshot, two
  lines differed: 82 went from `out lo` to `in lo` (the same as a stock
  probe), and 84 (channel 7) was restored per Ruling 12.
- **Ours conformance:** 9 PASS, 2 SKIP (the `rmmod_*` cases need
  `--holders-stopped`). The heater read 9.8 % over 2617 samples. dmesg was
  clean; the storm's "1 new line" was imager start-up noise.
- **Holders stopped:** `rmmod_during_pwm` PASS, `rmmod_during_pwm_running`
  PASS (rmmod with the channel-5 PWM running). dmesg was clean and the holders
  were restored.
- **Swap back to stock** (`88ff9a7788fc`): rc 0, channel 7 restored. All lines
  matched the snapshot except 82, which was `in lo`: the boot state (heater
  never switched on), per the observations.
- **Fix verification** (2026-12-03, owner approved): a stock-to-stock
  `pwm_gpio` swap with the automated restore (`b5c045b`, then a single check
  after 10 s). Channel 7 was restored automatically. Channel 1 had not yet
  been re-driven by the imager at the 10 s check, so the tool gave a WARNING
  and rc 1 (fail-safe: channels 1–4 are never driven). A diff seconds later
  showed all 14 lines identical to the pre-swap snapshot, so the WARNING was
  false. This led to the re-check loop in `pwm_restore.py restore`: it
  re-checks about every 2 s for up to 30 s (`swap.sh` passes `--wait 30`),
  stops early once nothing differs, and only then restores channels 6–13 and
  warns about 1–4. The loop is unit-tested on the host and has not yet run on
  the unit.

### Host checks (2026-12-03, after the final-review fixes)

- `make -C drivers/zwo/tests`: `test_eaf_logic`, `test_pwm_logic` and
  `test_pwrled_logic` each report 0 failures.
- `cd tools && uv run --python 3.13 --with pytest python -m pytest -q`:
  362 passed.
- After the deferred minors (`331e839`): the three host tests 0 failures
  (more cases, and an exit status that no longer wraps at 256 failures);
  the tools suite 414 passed (after fix round 1).

After `zwo-beeper` (`a7e9b58`): `make -C drivers/zwo/tests` gives 0
failures for all four host tests (`test_beeper_logic` included), and the
tools suite 415 passed.

### `zwo-beeper` (built; load-only check on the unit)

Built at `a7e9b58` (remove, and a probe failing after the sysfs group exists, stop the ring and wait for the work item; interruptible waits) with `tools/kernel/build-zwo-drivers.sh`. Two consecutive
builds gave the same sha256 for every module; vermagic
`4.19.111 SMP preempt mod_unload ARMv7 p2v8`; `modinfo` shows `name:
zwo_beeper` and `alias: platform:zwo-beeper`, as stock (spec "Sources"). The
build log has no warnings, and every undefined symbol is a kernel export.
The other three modules' hashes are unchanged (the table above).

| driver | sha256 |
|---|---|
| `zwo-beeper` | `9e6854c6ccad59fb94eb6ee2306021f7ba6723948f6c70cadeecaa3d99bda48a` |

On the unit, without a beeper node, only a load-only check is possible:
`insmod`, confirm that nothing probed (no `/dev/zwo-beeper`, the driver
listed under `/sys/bus/platform/drivers/zwo-beeper` with no device bound,
the PWM `ff430020` still unrequested) and that dmesg has no new lines, then
`rmmod`. The module is out of tree, so if no out-of-tree module has been
loaded since boot (taint flag `O`, 4096, clear) the kernel prints one
"loading out-of-tree module taints kernel" line; that line is expected, and
nothing else is. Run 2026-12-03 (OBSERVED): the hash on the unit was
`9e6854c6ccad`. The taint was already 4096, because ZWO's own modules are out
of tree, so no taint line was expected. `insmod` and `rmmod` both returned 0,
and the driver was listed with no device bound. There was no
`/dev/zwo-beeper` and no new dmesg lines. The ring, ioctls and sysfs can only
be exercised on a board with the v3.3.1+ beeper DT node.

### `imx462` (boot-time test 2026-12-04)

Built at `d9d07a5` (the `cam_s_pwr` log lines, spec as of HEAD) with `tools/kernel/build-zwo-drivers.sh`. Two consecutive
builds gave the same sha256 for every module; no compiler warnings;
vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8`. `modinfo`: `license:
GPL v2`, `description: Sony imx462 sensor driver`, `alias:
of:N*T*Csony,imx462` (and `…C*`), `depends: v4l2-fwnode`, `name: imx462`,
as the spec's "Sources". Every undefined symbol is a kernel export (no
`__aeabi_uldivmod`). The other five modules' hashes are unchanged.

| driver | sha256 |
|---|---|
| `imx462` | `d85f77d4099d6df12b5a2c80ee45c008effbffda3e8aed543ce0e35afd71cfeb` |
| `imx462` at `274ef61`, the build in the second boot and the sysfs test | `2b695c44bd730d6a1ea71293795bf649e95350c5306db7e4dea2bc9c702849bb` |
| `imx462` at `c61185d`, the build tested on the unit | `3db99e4d203da8d68063f1843c8f035d0f4bccdd0e0df83013367e0335697197` |

Host checks at `274ef61`: `make -C drivers/zwo/tests` gives 0 failures for
all six host tests, and the tools suite 424 passed at `d9d07a5` (422 at `274ef61`, 415 at `c61185d`). The `e592a4e` round
added the `set_fmt` mode-choice tests (fourcc, size, ties, no match), which
gave 17 failures against a stub first. The `fbfdfeb` round
changed the tests first (slave period, LVDS codes, test-pattern maximum,
`cam_s_off` byte), which gave 22 failures before the header changed. `test_imx462_logic`
gave 57 CHECK failures against a stub header first (`d3394e3`). The review
fixes added tests for the black-level high byte and the HDR SHS1 clamp,
which gave 14 failures against stubs before they passed (the 0x300b test
was replaced in the `fbfdfeb` round). They also added a
test that pins both mode tables (`imx462_regs.h`): 78/81 entries and every
row the spec adds, changes or removes.

**Boot-time test 2026-12-04** (OBSERVED). The open `imx462` `3db99e4d…`
and `video_rkcif` `0b5569d7…` were loaded at boot through the one-shot arm
(`tools/validation/drivers/boot/`) and compared against stock on the same
unit with the same script (`tools/validation/drivers/boot/camtest.sh`):

- both probes clean;
- the media graph identical to stock;
- the controls identical except `analogue_gain` maximum 238 against stock's
  240. Fixed in `274ef61` (spec `a8e5528`, `2b695c44…`). That build was
  armed for a second boot the same day: the control ranges and the media
  graph identical to stock, a 1000-line interval mean of 74 ms, the
  110,000-line interval 3190.0 ms, the imager back, no kernel problems
  (OBSERVED 2026-12-04);
- a 1000-line capture of 6 frames: mean 19,565 (stock 19,570), frame
  interval mean 74 ms (stock 70 ms);
- a 110,000-line slave exposure: frame interval 3190.0 ms (stock 3190.1),
  which is 110,000 × 29 µs; the master GPIO high, and the hrtimer and PWM
  active during the exposure and released afterwards;
- the imager resumed and reopened both nodes; no Oops or WARNING.

**Imager path through seestar_alp, 2026-12-04** (OBSERVED; `2b695c44…` and
`0b5569d7…`, indoors with the arm open,
`tools/validation/drivers/host/imager_path.py`, not the app, which can
upgrade the firmware). `zwoair_imager` itself drove the drivers:
- star-mode view at 1000 ms: master mode (master GPIO low, no hrtimer);
- `set_control_value gain` 0, 240 and 80 accepted and read back;
- star-mode view at 5000 ms: slave mode, master high, the XHS PWM and the
  hrtimer on, hrtimer period **4.833 s**, as stock (2026-12-02); the state
  sequence matched stock's, and both were released on stop;
- a stack at 10 s: the imager reached its `Stack` stage and processed one
  frame every 10 s (all dropped: no stars indoors), slave mode throughout;
- the kernel log (with `video_rkcif` `debug=1`), across 11 stream
  start/stop cycles: the remote format SRGGB12 (`0x3012`) 1920×1080, no
  "get sensor offset config failed", **no `S_SELECTION` from the imager**
  (so it sets no ROI in these modes), no Oops or WARNING. Each start logs
  `write reg[53]:0x70012 failed, maybe useless!!!`, a public-driver message
  that stock logs too.

**Stock comparison, same day** (OBSERVED; a stock boot, the same script, the
arm opened and parked the same way): the 1000 ms and 5000 ms views, the
master/slave, PWM and hrtimer states, and the gain sweep printed lines
identical to the open build's. The kernel log had the same messages and
buffer sizes (`0x3012` 1920×1080, `size 3391488`, the `reg[53]` line), and no
`S_SELECTION` either. The stack's `Initialise` stage lasted from under 10 s
to over 60 s on both builds; the first stack after the arm opened stayed in
it for the whole 60 s on both. Once in `Stack`, both dropped one frame every
10 s.

Not tested: ROI/S_SELECTION (the imager did not use it here), HDR mode
(the imager stayed in SRGGB12), and a stack on stars.

**`cam_s_*` sysfs test 2026-12-04** (OBSERVED; method
`tools/validation/drivers/boot/camsys.sh`, arm closed, dark 1000-line frames
at gain 0; run against stock and against `2b695c44…`). It wrote `cam_s_off`
0/30/100/200/255/256/300/511/-1/512/abc/64, `cam_s_cg` 0/1/0/2 and
`cam_s_pwr` 0/1/7, with a dark capture after each:

- the mean 12-bit level tracks the low byte of `cam_s_off`: 0→87,
  30→1231, 100→811, 200→1671, 255→2277, 256→87 (as 0), 300→1154 (as 44),
  511→2278 (as 255);
- -1, 512 and `abc` are rejected with "wrong offset", and the value is
  kept;
- `cam_s_cg` 1 raises the mean 980→1050; 2 is rejected;
- `cam_s_pwr` 0 then 1, then a capture: frames normal;
- stock and the open build agree within run-to-run noise (≤ 5 counts), and
  the log lines match, except the `cam_s_pwr` messages ("set power %d";
  "…power-up, cur %d"), now fixed in `d9d07a5` (`d85f77d4…`);
- the imager resumed; no Oops or WARNING.

`d85f77d4…` was then armed (the seventh armed boot, up in about 20 s) and
both scripts run again (OBSERVED 2026-12-04): `camtest.sh` with the control
ranges and the media graph identical to stock, a 1000-line interval mean of
70.4 ms, a 110,000-line interval of 3190.3 ms, and no kernel problems;
`camsys.sh` with every imx462 log line identical to stock's (the
`cam_s_pwr` ones included) and the same means within noise (off 0 → 87,
30 → 1231, 255 → 2279, 256 → 87, cg 1 → 1051).

**Armed boot that never reached the network, 2026-12-04** (OBSERVED). The
fifth armed boot of the day (`2b695c44…`, `0b5569d7…`, the same pair that
booted cleanly at its two earlier armed boots) logged both open modules
loaded in `boot.log`, then never answered on the network (no mDNS, no SSH)
for 15 minutes; the LEDs looked normal. A power cycle came back on stock.
No pstore oops or panic record (only an empty `pmsg-ramoops-0`). The test
queued for that boot (`camsys.sh`) never started. Unresolved: whether it was
a kernel hang, `rc.local` blocked after our modules (the ISP drivers, then
`dhcpcd`, come after the loader), or a network failure unrelated to the
camera. The loader now leaves `snapshot-<boot_id>.txt` in
`/home/pi/freestar-open` at 0, 60 and 240 s on every boot with ours
(processes with their wait channel, modules, addresses, the kernel log), so
a repeat says how far the boot got.

### `video_rkcif` (boot-time test 2026-12-04)

Built at `9542067` with `tools/kernel/build-zwo-drivers.sh`. Two
consecutive builds gave the same sha256; no compiler warnings, and none
from the verbatim public base either (built at `cb76549`, sha256
`6628086c0c7fd6cea05d773d7436f10b4dd820fb560ef4b47a4070a94c62f2ea`).
vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8`. `modinfo`: `name:
video_rkcif`; the stock four parameters `debug`, `debug_csi2`, `version`
and `clr_unready_dev`; the public descriptions, authors and OF aliases
(`rockchip,rkcif-sditf` and the four `*-mipi-csi2`). The other five
modules' hashes are unchanged (`imx462` is `810230dc…` since `9fc1011`).
The first round (§1–§3, at `2a5e556`) gave `28b9bc93…`.

| driver | sha256 |
|---|---|
| `video_rkcif` | `0b5569d77685c0e5d3e94285e462eb6913b9a7cf93a60433ff59bde0ccabc09a` |

Diff against the public base (`git diff --stat 6cc86d4 9542067 --
drivers/zwo/video_rkcif`): `capture.c`, plus our `Kbuild` and
`rkcif_zwo_logic.h`:

```
 drivers/zwo/video_rkcif/Kbuild            |  14 +++
 drivers/zwo/video_rkcif/capture.c         | 202 ++++++++++++++++++++++--------
 drivers/zwo/video_rkcif/rkcif_zwo_logic.h |  61 +++++++++
 3 files changed, 225 insertions(+), 52 deletions(-)
```

The other 14 public files are unchanged.

Host checks at `9542067`: `make -C drivers/zwo/tests` gives 0 failures
for all six host tests, and the tools suite 415 passed.
`test_rkcif_zwo_logic` covers the offset, the S_SELECTION result rule,
the §4 tolerance (13 + 1080 passes, 18 + 1080 fails, width + 4) and
crop plus offset at full size and for an ROI. The §4 and crop-plus-offset
tests ran first against a stub with the public bound: 7 CHECK failures,
then 0 (`77be032`).

**Boot-time test 2026-12-04** (OBSERVED): run with the open `imx462`; see
[`imx462`](#imx462-boot-time-test-2026-12-04) for the method and results.
`0b5569d7…` probed clean, the media graph was identical to stock, captures
and the 110,000-line slave exposure matched stock, and the imager resumed
and reopened both nodes with no Oops or WARNING. The imager-path run
through seestar_alp (see the `imx462` section) streamed SRGGB12 1920×1080
through 11 start/stop cycles, with the sensor-offset query succeeding and no
S_SELECTION from the imager. Not tested: ROI/S_SELECTION, HDR mode, and a
stack on stars.

### `ak09915` (runtime swap on the unit 2026-12-04)

Built at `24cd516` with `tools/kernel/build-zwo-drivers.sh`. Two consecutive
builds gave the same sha256 for every module; no compiler warnings;
vermagic `4.19.111 SMP preempt mod_unload ARMv7 p2v8`. Every undefined
symbol is in the object tree's `Module.symvers` (no `__aeabi_uldivmod`;
the period arithmetic is u32). The other six modules' hashes are
unchanged (`e91fc672…`, `d85f77d4…`, `98f2d529…`, `16332af8…`,
`0b5569d7…`, `9e6854c6…`).

| driver | sha256 |
|---|---|
| `ak09915` | `2663db217309417f676f5e2c6f7a4d07111b471cd595306b439028416b7eb527` |
| `ak09915` at `5dc321b`, superseded (logged `error reading reg` on the IIO device, not the I²C client) | `be57c2a22259b2ed7fd56cfc168b58e37c9c3c821ba3475d682dbc5d71c0e1e6` |

`modinfo`:

```
license:        GPL
author:         freestar
description:    AK09915 Compass driver
alias:          i2c:ak09915
alias:          of:N*T*Casahi-kasei,ak09915C*
alias:          of:N*T*Casahi-kasei,ak09915
depends:        industrialio-triggered-buffer
name:           ak09915
vermagic:       4.19.111 SMP preempt mod_unload ARMv7 p2v8
```

As the spec's "Sources", except `author` (ruling 3 below) and no
`intree: Y` (an out-of-tree build, like the other open drivers). IIO core
is built in (`CONFIG_IIO=y`) and the triggered buffer is a module
(`CONFIG_IIO_TRIGGERED_BUFFER=m`), so `depends` is exactly stock's.

Host checks at `24cd516`: `make -C drivers/zwo/tests` gives 0 failures for
all seven host tests, and the tools suite 424 passed. `test_ak09915_logic`
(chip ID, CNTL2 byte, ST1/ST2 bits, raw decode and clamp, scale and its
`0.001500` text, the period for every rate 1–100 Hz and its round trip,
rejection of 0 and 101, the 16-byte record from distinct bytes, the
timestamp offset, the dump register list and format) gave 271 CHECK
failures against a stub header first, then 0 (`882f164`).

**Runtime swap on the unit, 2026-12-04** (OBSERVED; `2663db21…`,
`tools/validation/drivers/device/ak09915_swap.sh`, run twice). With the
imager stopped and its daemon paused, stock was unloaded, ours loaded, the
imager resumed on ours, then stock put back:
- the boot log on insmod was the same two lines as stock's (`WIA 48 0e`,
  `mounting matrix not found: using identity...`);
- freshly loaded, every attribute matched stock's freshly loaded module
  (name, `sampling_frequency` 5, `current_timestamp_clock`, the identity
  `in_mount_matrix`, the scales 0.001500, buffer length 2 and watermark 1,
  `current_trigger` `ak09915-hrtimer1` set at probe, the scan elements
  `le:s16/16>>0` ×3 and `le:s64/64>>0`);
- the imager reopened it (the only holder) and configured it exactly as on
  stock (buffer on, length 10, watermark 2, the three axes enabled);
- raw reads (buffer off) in the same range as stock's (x about 21–24k,
  y about −23k, z about 10–14k: the register bytes read as little-endian,
  as stock), and the `debug_reg_dump` text in the same format;
- the imager's compass through seestar_alp (`get_device_state`
  `compass_sensor`, 10 samples each, the scope still): direction
  192.31 ± 0.50° on stock, **192.64 ± 0.75° on ours**, 192.96 ± 0.82° on stock
  again; x, y and z within noise. `cali` read 0 for part of the run on ours,
  just after the imager restarted, then 1;
- rmmod/insmod/modprobe all returned 0; no Oops or WARNING.

The swap procedure: with the imager stopped. Like stock, the module pins itself: probe makes
its own trigger the current trigger and takes a reference on it (and so
on the module), so `rmmod ak09915` needs `buffer/enable` = 0 and
`trigger/current_trigger` cleared first; that applies to ours and to
stock alike. A stock-matching boot log is two lines: `WIA 48 0e` (err)
and the IIO core's `mounting matrix not found: using identity...` (info).

### Unit state after the runs

Stock restored (2026-12-03): `lsmod` shows `pwrled_gpio`, `eaf` and
`pwm_gpio` loaded, each last loaded by `swap.sh` from
`/lib/modules/4.19.111/kernel/drivers/misc/` with sha256 `432c7108f678`,
`7039f119c5c3` and `88ff9a7788fc`, the factory files. Every service that holds
them (the imager, the file server and `air_ble`) is running. The temporary copies
under `/tmp` on the unit were removed.

Boot hooks removed (2026-12-04, at the owner's request): `uninstall.sh` put
back the saved `/etc/rc.local` (sha256 check OK, `3a467504d171`, no
`freestar-open-camera` line), and deleted the blacklist
`/etc/modprobe.d/freestar-open-camera.conf` and the loader
`/usr/local/sbin/freestar-open-camera.sh`. The root filesystem is read-only
again. Every boot now loads stock exactly as the factory image does. The
logs, snapshots and our modules under `/home/pi/freestar-open` were left in
place.

## Rulings

Made during execution, in order.

1. Implementer sessions never connect to the unit. Each on-device step is run
   by the controller after the owner approves it, and the results go back to
   the implementer. *Why:* only the owner can approve physical actions.
2. The tasks with device steps (2, 4 and 6) run in two phases. First the
   conformance test and tooling are written and run against **stock**; then
   the module is written and run. *Why:* it keeps the plan's order, where
   conformance passes on stock before the module exists.
3. Implementers are told never to read the unpacked firmware or any
   decompiler output, and their dispatches carry no ZWO details from outside
   the specs. *Why:* clean room (D4); fresh sessions keep the provenance
   simple.
4. `pwrled_gpio` `read_reports_last_cmd` expects `read()` to return the text
   length on ours and 0 on stock. *Why:* the spec recommends that an open
   driver return the length.
5. `pwrled_gpio` probe requests each line `GPIOD_OUT_HIGH` (the logical
   asserted level), not the plan's `GPIOD_OUT_LOW`. *Why:* the spec says stock
   drives each line to its asserted level (85/86 raw high, 87 raw low).
   `GPIOD_OUT_LOW` would have lit blue at load.
6. The `pwrled_gpio` A/B ran ours only. The stock colours had been observed
   and recorded the same day.
7. The plan put the conformance outputs in the module commit's body. They are
   recorded in the ledger and in this document instead, because the module
   commit came before the device runs.
8. `eaf` floors every hrtimer re-arm at 1,000 ns, for the 0 ns phases of
   duty 100 or a sub-100 ns ramp step. *Why:* it avoids a hardirq re-arm loop
   and matches the 1 µs floor adopted for `pwm_gpio`. *Cost:* a duty-100 train
   runs 1 µs per pulse slower than stock.
9. `eaf` STOP after a train that ended by itself returns configured −
   remaining, which is the configured count (for example 20).
   `count_and_remaining` was changed to expect that. OBSERVED on stock, and
   consistent with the spec's "configured − remaining".
10. `enable_gating_check` was skipped: the owner was asleep and nobody could
    watch whether ENABLE high blocks steps. All `eaf` runs used `--gating
    unconfirmed`. `rmmod_during_train` therefore SKIPs, and a manual ours-only
    rmmod (train stopped, ENABLE high, dmesg checked) replaced it.
11. Accepted `d557160`'s change to the `eaf` ramp in `eaf_logic.h` (reviewed
    Task 3 code). The working period now shrinks on every **second** pulse.
    Stock took 359.0 / 359.9 ms for 400 pulses at 0.5 ms. The old logic gave
    319 ms; the new logic gives 359.0 ms on the host and 359.1 / 359.3 ms on
    the unit. *Cost if wrong:* the model fits one measured point only.
12. Every `pwm_gpio` swap snapshots the 14 `seestar-gpios` lines before the
    reload. Afterwards it restores any output among channels 6–13 that the
    imager does not re-drive (SET_MODE 1, SET_LEVEL). *Why:* the function of
    channel 7 `esp` is unknown, so leaving it changed is the riskier choice.
    It was `out hi` at boot, so driving it high is low risk. Automated in
    `b5c045b` (`pwm_restore.py`). Channels 1–4 are never driven.
13. The `pwm_gpio` build `de925d608f9b` (`f45733b`: a comment and
    `mutex_destroy`, against the tested `42f0c5d619db`) was not re-run on the
    unit. *Why:* the change is trivial and only in the remove path. *Cost if
    wrong:* an untested remove-path line until the next swap.

Unnumbered decisions:

- **Holder restart method** (Task 4, adopted in `swap.sh`): wait for the
  imager to relaunch the file server, and fall back to the imager's own launch
  command, detached. Start `air_ble` directly rather than through
  `bluetooth.sh`, so `bsa_server` is left alone. *Cost if wrong:* the fallback
  file server runs without the imager's `killall -2 nginx`.
- **Carried review fixes:** `.suppress_bind_attrs` in `eaf` and `pwm_gpio`
  (and in `pwrled_gpio` after the final review);
  `resume()` waits for a live imager; the build script checks every module
  before copying any; `swap.sh` restarts the holders when rmmod aborts; the
  host scripts use their own remote directory (`/tmp/seestar-validation-host`).

## Differences from stock

Behaviour left different on purpose, or chosen where the spec is silent.

### `pwrled_gpio`

- **`read()` returns the text length** (stock returns 0). Ruling 4. It honours
  the file position, so a second `read()` on the same fd returns 0 and `cat`
  ends.
- **The lines come from the DT by index** (0/1/2 = groups A/B/C), not the
  fixed Linux GPIOs 85/86/87. On the S50 they are the same lines.
- **A failed probe removes `/dev/pwrled-misc` again.** Stock registers it
  before the DT checks and leaves it. This can't be seen on the S50, whose DT
  is valid.
- **Remove cancels the timer** and drives all lines low. Stock doesn't
  explicitly stop a running timer.
- **Bind/unbind through sysfs is suppressed**, as in ours `eaf` and
  `pwm_gpio`. Probe still registers the misc device before the DT checks, as
  stock does and the spec documents (kept from Task 1's review).
- **"Previous group off" switches all three lines off** before the new
  pattern starts. After `2`, an invalid write, then `1`, only line 85 is
  high on both stock and ours (OBSERVED 2026-12-03, `previous_group_off`). The
  invalid write does not stop the next valid one from switching group B off.
  This case can't tell "all lines off" from "the previous group off", because
  the previous group is B either way.
- **A payload with an embedded NUL** (for example `1\0`, 2 bytes) gives
  `EFAULT`: the whole payload must be the command. Parity with stock is
  unspecified.

### `eaf`

- **Re-arm floor of 1 µs** (Ruling 8): a duty-100 train is 1 µs per pulse
  slower than stock.
- **Re-arm uses `hrtimer_forward_now`**, not a re-arm from the previous expiry
  (spec item 7). While on time the two are the same. After a late expiry, ours
  skips the missed periods instead of replaying them in a burst, which is
  gentler on the motor. Stock's behaviour when overrun is not specified.
- **Probe fails** if any DT GPIO can't be requested. Stock logs and skips the
  line. On the S50 all 13 resolve.
- **The misc device is registered last** in probe, and bind/unbind through
  sysfs is suppressed.
- **STOP's return is clamped to `INT_MAX`**, for an unlimited (0xFFFFFFFF)
  train.
- **Remove makes every line an input**: each channel's train is stopped (timer
  cancelled first) and its line released to input, static outputs included.
  Ours `pwm_gpio` remove differs: it leaves static outputs as they are. Stock's
  removal is not specified.
- **SET_MODE when the GPIO direction change fails** returns that error and
  leaves the mode and the stored level unchanged (the spec says stock returns
  0). Not seen on the unit. Leaving mode 2 is the exception: the train is
  stopped first (mode 0, line released to input), so if the switch to mode 1
  then fails the channel is left in mode 0, not mode 2.

### `pwm_gpio`

- **Commands 9–11 give `-EINVAL`**, as in the factory build that the unit
  runs. The package build's global PWM is not implemented; the S50 imager uses
  commands 1–8 only.
- **Toggle model with a 1 µs floor** (from the package build). A high phase
  shorter than 1 µs is floored, and the low phase is the period minus the
  floored high phase, so the period stays exact (for example duty 500 ns of
  100,000 ns). Only a low phase shorter than 1 µs (duty within 1 µs of the
  period) still stretches the period. The package build computes the level
  from the time since START modulo the period, which would need a 64-bit
  division.
- **The GET_PWM default (1,000,000,000, 0) is applied to every channel.** It
  was observed on channel 5 only.
- **SET_LEVEL stores `!!level`**, so GET_LEVEL in mode 1 returns 0 or 1. The
  factory build returns the last value written; the package build normalises
  it, as ours does.
- **SET_MODE to the current mode does nothing.** So SET_MODE 1 on a channel
  already in mode 1 doesn't drive it low again. Stock behaves the same: the line
  stays `out hi` and GET_LEVEL returns 1 (OBSERVED 2026-12-03,
  `set_mode_same_mode`). SET_MODE ≥ 3 while in mode 2 is
  unspecified.
- **Remove** cancels every timer, returns running PWM channels to input, and
  leaves inputs and static outputs as they are (the power ports stay
  powered). The spec doesn't describe stock's removal, and stock's rmmod
  wasn't tested.
- **Probe fails** if any line can't be requested (stock skips it), and the misc
  device is registered last.
- **Platform driver name `zwo-pwm-gpio`**, to avoid the in-tree `pwm-gpio`
  driver of Linux 6.11+. The `compatible` string is unchanged. Nothing binds
  by driver name: the DT matches on `compatible`, and userspace uses the
  module name (`rmmod pwm_gpio`, `rc.local`'s `insmod`) and the node
  `/dev/pwm-gpio-misc`, both unchanged. `eaf` keeps stock's `zwo-eaf`
  (spec). `pwrled_gpio`'s platform driver is named `pwrled_gpio`, after the
  module; the spec does not record stock's name, and nothing depends on it.

### `zwo-beeper`

The plan's rulings first, then choices where the spec is silent.

- **A fault while copying an ioctl argument in gives `-EFAULT`.** Stock takes
  the value as 0 (READ, spec). Ruling.
- **`beeper-hz` of 0, or outside 20–20000, gives 1000 Hz**, with a warning
  in dmesg. Stock doesn't validate it, and 0 would divide by zero (READ,
  spec). Ruling.
- **A `duration` or `intervals` of 0 means no wait.** A 0 ms tone still
  switches the PWM on and straight off again. The spec leaves this open.
  Ruling.
- **OF match table `compatible = "zwo-beeper"`, platform driver name
  `zwo-beeper`.** How stock binds is unresolved in the spec. Ruling. There is
  no `MODULE_DEVICE_TABLE`, so, like stock, the module has no OF modalias and
  isn't autoloaded; `MODULE_ALIAS("platform:zwo-beeper")` matches stock's
  modinfo.
- **SET_STATUS with a value other than 0 or 1 gives `-EINVAL`.** The spec
  defines only 1 (start) and 0 (stop).
- **A start with `counts` 0 returns 0** and queues nothing; the status never
  leaves Unused. The spec says only that it rings nothing.
- **Stop is synchronous.** It wakes the tone or interval wait, waits for the
  ring's work item to finish, and switches the PWM off before it returns, so
  the status is Unused when the ioctl or `echo stop` returns.
- **A PWM error during a ring ends it** (status Unused, PWM off, a
  rate-limited warning). For example, duty above 100 keeps the PWM's last
  duty (spec), and if that is longer than the new period `pwm_apply_state`
  rejects it. The spec doesn't describe errors while ringing.
- **Period and duty:** the period is 10⁹ / `freq` ns, truncated (as the
  public `pwm-beeper`); the duty is rounded to the nearest ns, halves up
  (spec). Computed in u32, exact for every `freq`.
- **The setters log at debug level**, not stock's info-level "set_freq: got
  %d", and an unknown command is logged at debug level too. Nothing parses
  these messages (spec).
- **`/dev/zwo-beeper` mode `0666`**, as the other ZWO nodes. Stock's mode is
  unobserved: no unit has been seen with the device.
- **Start after removal has begun gives `-ENODEV`.** Remove stops the ring,
  then removes the sysfs group and the device (spec order); the flag stops a
  ring starting in between.
- **The ring runs on `system_long_wq`**, and the misc device is registered
  last in probe. Bind/unbind through sysfs is suppressed, as in the other
  three. Remove waits for the work item even after a ring ended by itself.
- **Polarity:** probe applies normal polarity and rings keep it, as stock
  (READ, spec), so the DT's inverted flag has no effect while ringing
  (INFERRED, spec). Not a difference; noted because the DT says inverted.

### `imx462`

**Rulings** where the spec is unresolved or silent (only the parts listed
under the boot-time test above have run on the unit):

1. **Regulators:** the public three names (`avdd`, `dovdd`, `dvdd`) are
   kept and each is requested optionally; only those present are enabled,
   in order, and disabled in reverse. Which supply ZWO's two-supply list
   drops is unresolved. On the S50 the DT names its supplies `vdddo`,
   `vdda` and `vddd`, so none of the three is found and none is switched
   (the public driver gets dummy regulators there, so its effect is the
   same). *Cost if wrong:* if ZWO's driver switches real supplies, ours
   leaves them as the bootloader set them.
2. **Test pattern:** as the spec (`fbfdfeb`, "Test pattern"): the public
   16-entry menu (maximum 15), `0x308c` = `(n << 4) | 1` with `0x300a` = 0;
   off writes the stored `cam_s_off` low byte to `0x300a`, then clears bit 0
   of `0x308c`. `0x300e` and `0x300b` are never written. Matches stock.
3. **`cam_s_off`:** as the spec (`e592a4e`, "sysfs"), matches stock: 0…511
   (base-10 `kstrtoint`, below 512 as unsigned); one module-wide value, 30
   after probe; only the low 8 bits are written, to `0x300a`, at once and
   whatever the power state (the error is ignored); `0x300b` is never
   written; a bad value logs "wrong offset, %d"; every write returns the
   byte count. This replaces both earlier rulings (0…0xFFF, then 0…0x1FF
   with `0x300b` bit 0). **Re-applied at an `s_stream` start** through the
   control replay (test-pattern off), **not at a long-exposure restart**,
   which runs the start routine without the replay, so the table value
   (0x1e, or 0x3c in HDR) stays until the next write, pattern off or
   `s_stream` start. The earlier guard against re-applying it is removed.
4. **Register tables:** the trailing `{0x3002, 0x00}` entry is dropped from
   both tables. This gives exactly the spec's 78 and 81 entries (the spec's
   lists applied literally give 79 and 82), and `0x3002` stays 1 until the
   master start, as the spec describes. The added registers are placed in
   address order (ZWO's order is not in the spec).
5. **Pixel rate** 148.5 MHz and link-frequency index 0 in both modes, as
   the spec (`e592a4e`); the earlier ruling of 178.2 MHz for mode 1 is
   withdrawn. `RKMODULE_SET_HDR_CFG` does the same, with public's VBLANK
   range (the spec doesn't describe it). LVDS sync codes as the spec (`fbfdfeb`,
   "LVDS configuration"): mode 0 `0x800`/`0x9d0`/`0xab0`/`0xb60`
   (public's << 2), mode 1 public's. Resolved; matches stock.
6. **Chip id:** up to 5 reads, 1–2 ms apart (the spec says "with retries"
   only).
7. **HWID** is read 10 ms after `power-gpios` goes high (the id lines may
   be pulled up from the module rail), before the regulators and the PWM. A failure to set up the PWM at probe fails probe.
   `master-gpios` and `xvs-gpios` are optional, but a lookup error other
   than "absent" fails probe.
8. **Exposure** as the spec (`fbfdfeb`, "Exposure"), matches stock:
   `f1h_ns` is computed once at probe from mode 0 (29,629 ns) and never
   updated; `vsync_ms` = ⌊exposure × ⌊`f1h_ns`/1000⌋ / 1000⌋ (29 µs, so
   166,666 lines give the observed 4833 ms); master VMAX = max(mode VTS
   default, exposure + 2), which becomes the current VTS; slave VMAX = the
   mode height; the period is computed in both modes and kept as the last
   period (`vsync_ms` 1,000,000 in master, no timer); a restart happens on a
   mode change or a slave period different from the last.
9. **Restart on a mode or period change:** as the spec (`e592a4e`,
   "Long-exposure restart"): the stop steps of the running mode,
   `master-gpios`, the SHS1/VMAX writes, then the start routine **without**
   the control replay (mode table, crop table, HCG, start). The tables then
   overwrite part of the writes (`0x3020` = 0x02, VMAX = crop height + 45,
   `0x3007` = 0x40, `0x300a` the table value), as stock.
10. **HDR×2:** the exposure control keeps public's behaviour (SHS1 from the
    current VTS, clamped at 2 so it can't wrap, no slave mode); a stream in
    HDR always starts in master mode with `master-gpios` 0, whatever slave
    choice linear mode left. A crop sets the current mode's VTS default to
    height + 45 in HDR too, and the crop table is shared by both modes, so
    a crop made in mode 0 reaches an HDR stream's window and VMAX (spec
    `e592a4e`, "Window crop"; the earlier doubled-VTS ruling is withdrawn).
    Whether any ZWO consumer uses HDR×2 is unresolved.
11. **Crop:** negative offsets and an empty rectangle are rejected too;
    `V4L2_SUBDEV_FORMAT_TRY` only validates. CROP_BOUNDS returns the
    current mode size, which a crop shrinks (as READ).
12. **VBLANK** no longer narrows the exposure range (public did; the
    range must stay 2…66,666,666, and open sets VBLANK to 2). It writes
    `0x301a` and `0x3018` only, not `0x3019` (spec `e592a4e`). After
    `set_fmt` its range is VTS default − height … 0x3FFFF − height (spec);
    at probe the minimum stays 0 (the earlier spec's range; ruling), so
    open's VBLANK = 2 is not clamped until a `set_fmt`. In linear mode the
    next exposure write sets VMAX from the mode VTS default (spec).
13. **`0x300e`:** written only by the mode tables (0x00), never by the
    test pattern (spec `fbfdfeb`). Resolved; matches stock.
14. **XVS pulse:** `udelay` of `f1h_ns` rounded up to whole µs (30 µs). The
    hrtimer callback only queues the work; the work never takes the driver
    mutex, so stop can cancel it. The callback never re-arms with a 0
    period, and a restart stores the new period only after the halt has
    cancelled the timer. A slave start enables the PWM before it arms the
    timer, and any failure tears the slave pacing down again (review
    fixes, `b1e81e0`).
15. **Sensor-offset ioctl name:** `RKMODULE_GET_SENSOR_OFFSET`, in
    `drivers/zwo/include/zwo_rkmodule.h`; ZWO's name is not known. The
    number (`0x800856D4`) and layout are the spec's, checked at build time.
16. **A non-LVDS endpoint** is warned about and run as LVDS.
17. **`set_fmt`/`get_fmt`:** as the spec (`e592a4e`, "Format
    negotiation"): the mode is chosen by fourcc (`pix_fmt` = the request's
    `code`), then the nearest current size, a tie to the later mode, mode 0
    when nothing matches; the reply carries `bus_fmt`, the mode's current
    size and FIELD_NONE, always 0. ACTIVE sets the mode, the blanking
    ranges, 148.5 MHz, link index 0 and the current VTS, leaves the crop
    alone and writes no registers. `get_fmt` ACTIVE reports 1920×1080 and
    the current `bus_fmt`. Matches stock.

**Other differences from the public driver**, not from the spec:

- The sysfs attributes are removed again on remove (public leaves them).
- Remove cancels the slave-mode timer and work, disables the PWM, and
  leaves XVS high and `master-gpios` low (the idle states).
- The probe log line says "driver version: 00.01.09 (open freestar
  build)".

### `video_rkcif`

**Rulings** where the spec is unresolved or silent (only the parts listed
under the boot-time test above have run on the unit):

1. **Base:** the 15 `.c`/`.h` files of the public directory, verbatim. Its
   `Makefile` and `Kconfig` are not copied; `video_rkcif/Kbuild` (ours)
   lists the same seven objects, and the parent `Kbuild` descends into it
   (4.19's composite-module rules can't link one listed with a
   subdirectory path). Nothing outside the spec's items (§1–§5) changes.
2. **Sensor offset (§1), where:** only at the end of
   `rkcif_sync_crop_info`, as the spec says. That runs at stream start and
   in `rkcif_set_fmt` (S_FMT, TRY_FMT, and `rkcif_set_default_fmt` at
   probe), so a sensor without the ioctl logs the error at each of those,
   in line with the spec's compatibility note. Only `rkcif_s_crop`
   (VIDIOC_S_CROP) builds its own active crop without the offset; the
   next stream start adds it.
3. **Sensor offset, when:** queried only if a terminal sensor is known; with
   none, nothing is queried or logged (the spec covers a sensor that lacks
   the ioctl, not a missing sensor). It is added whether or not
   `crop_enable` is set; without it the active crop isn't used by the
   hardware, so it has no effect. A failure logs "Err: get sensor offset
   config failed!!" at error level on every call (spec compatibility note),
   and the offset is 0. The ioctl is `RKMODULE_GET_SENSOR_OFFSET` from
   `zwo_rkmodule.h` (ZWO's name is not known; the number is the spec's).
4. **S_SELECTION (§2), sensor lookup:** the terminal sensor is found at
   call time by the media-graph walk (`get_remote_terminal_sensor`), since
   `terminal_sensor.sd` is only filled by `rkcif_update_sensor_info`. With
   no sensor in the graph it returns `-EINVAL`, the handler's existing
   error.
5. **S_SELECTION, success:** `-ENOIOCTLCMD` (no `set_selection`, or the
   sensor returns it) takes the success path: the requested rectangle,
   unchanged, is copied back and stored as the sensor crop and the
   sensor's selection. Storing doesn't depend on the target (the spec
   doesn't make it). The active crop is not recomputed here: the next
   `rkcif_sync_crop_info` does it, and if the sensor implements
   CROP_BOUNDS that replaces the stored sensor crop (the open `imx462`
   then reports the cropped mode size).
6. **S_SELECTION, logs:** the failure message is at error level; the
   debug line's wording for the rectangle is ours.
7. **Reset (§3):** both loops call `s_stream` on every subdev for every
   reset source. The CSI-2 SOF resync (`rkcif_csi2_set_sof`) before the
   sensor's restart is kept, as resume logic rather than quick stream.
   `reset_src` is now unused in `rkcif_do_reset_work`.

8. **§1, stream-on order:** the spec's READ confirms public's order
   (sensor info, crop sync with the offset, then the sanity check), which
   this build already had; no code change was needed for §1 in round 2.
9. **§4 tolerance:** `rkcif_zwo_crop_fits` in `rkcif_zwo_logic.h`; the
   values (4, 17) are READ, their purpose (absorbing the offset) INFERRED.
   The fields are compared as `u32`, as READ.
10. **§2 second forward, pad:** "the same target and pad" is taken as the
    first call's pad, 0, not the remote's own pad index.
11. **§2 second forward, no terminal sensor:** the second call gets the
    request with left and top set to 0 (the spec says only that the first
    step is skipped). This replaces round 1's `-EINVAL` (ruling 4).
12. **§2, first-step error:** an error other than `-ENOIOCTLCMD` from the
    sensor is still logged and returned at once; the second call is not
    made (the spec's tables describe the second call only after the
    sensor's step).
13. **§2, unit result unresolved:** on the S50 the immediate remote is the
    CSI D-PHY, whose public driver has no `set_selection`, so
    S_SELECTION on the video node most likely crops the sensor and then
    returns `-ENOIOCTLCMD` (INFERRED in the spec; ZWO's D-PHY driver is
    unresolved). Implemented as READ, without a workaround. With no bridge
    (the sensor is the immediate remote), the sensor gets a second
    `set_selection` with its origin at 0, 0, as READ.
14. **§5 S_CROP, CROP_BOUNDS query:** pad 0 and ACTIVE (the spec names
    only the target). An answer is stored as the sensor crop before the
    checks, so it stays even when the checks fail. With no terminal sensor
    the query gives `-ENODEV`, which is returned after the crop is applied.
    The bounds-or-raw choice keeps public's condition (a recorded sensor
    crop), which an answer sets.
15. **§5 G_SELECTION:** with only a user crop it returns the active crop,
    as public (the spec names the sensor-crop and no-crop cases).
16. **§5 set_fmt forward:** sent only when a terminal sensor is known; the
    format struct is zeroed apart from which, pad, width, height and the
    fourcc in `code`. It is sent before the clamp, with the requested
    size, on S_FMT, TRY_FMT and the probe defaults. Resolved by the
    `imx462` spec (`e592a4e`, "Format negotiation"): the open `imx462`
    matches the fourcc against its modes' `pix_fmt`, so `RG12` selects the
    linear mode and `RG10` HDR×2, and anything else gives mode 0, as ZWO's
    pair. Because the forward is ACTIVE even for TRY_FMT, a TRY on the
    video node changes the sensor's mode too (spec, INFERRED).
17. **§5 LVDS `set_selection`:** on `-ENOIOCTLCMD` the requested
    rectangle is also stored as the LVDS subdev's crop (the spec says only
    that 0 is returned).

Rulings 2 and 4 are superseded in part: S_CROP no longer adds the sensor
crop's origin either (§5), and S_SELECTION without a terminal sensor now
runs the second forward (ruling 11).

### `ak09915`

**Rulings** where the spec is unresolved or silent, or where the plan and
the spec disagree. None has run on the unit.

1. **Active scan mask ignored** (spec "Buffered sample"): the 16-byte
   record is always pushed as is, and `available_scan_masks` is not
   declared. The spec suggests packing by the mask or declaring {XYZ}; the
   plan requires stock's behaviour, and the spec's channel list says there
   is no `available_scan_masks`, so the plan wins. *Cost if wrong:* a
   consumer enabling only some axes gets wrong data in the lower slots, as
   with stock; the imager always enables all three.
2. **Byte order (open question 2):** the six axis bytes are pushed as read
   from `0x11`–`0x16`, labelled `le`, and `read_raw` decodes the SMBus word
   little-endian, both as the spec. Nothing is "fixed". *Cost if wrong:*
   none relative to stock; whichever side is wrong stays wrong in the same
   way, and the imager's calibration keeps matching.
3. **`MODULE_AUTHOR("freestar")`**, not the stock author string the
   plan lists. The description (`AK09915 Compass driver`), licence and
   aliases are stock's. *Why:* this is new code; naming a person who did
   not write it would misattribute it, and the other open drivers use
   `freestar`. *Cost if wrong:* one `modinfo` field differs; nothing
   reads it.
4. **Short I²C block reads are errors.** A block read returning fewer bytes
   than asked (the 2-byte WIA read, the 8-byte data read, a 1-byte dump
   read) is treated as a failure: the same message as a failed read, with
   `-EIO` (probe fails; the sample is dropped; the dump returns `-EIO`).
   The spec covers only failed reads. *Cost if wrong:* none expected; an
   I²C adapter returns the full count or an error.
5. **Timer restart keyed on our trigger being on.** `sampling_frequency`
   writes, suspend and resume cancel or restart the hrtimer only when the
   buffer is enabled **and** our trigger's set-state last turned it on.
   The spec says "if the buffer is enabled". With the stock consumer (the
   buffer always runs on our trigger) the two are identical. *Why:* if a
   buffer ran on another trigger, starting our timer would leave it
   running after the buffer stopped, and remove doesn't cancel it.
   *Cost if wrong:* none for the imager.
6. **`debug_reg_dump` format:** the spec's `"%#2x: %#2x\n"` is used through
   the kernel's `sprintf`, so the text is whatever stock's produced. The
   spec says zero prints without the `0x` prefix (glibc's rule); the 4.19
   kernel `vsprintf` prints `0x0` (DOC, `lib/vsprintf.c` `number()`). The
   host test checks only the format string. *Cost if wrong:* none; the
   format string is stock's.
7. **No `INDIO_DIRECT_MODE`**: the driver sets no `modes` flag, as stock;
   the triggered-buffer helper adds `INDIO_BUFFER_TRIGGERED`.
8. **IIO device name** is the I²C id's name (`ak09915`); if probe ever
   ran without an id entry it would fall back to the client name. On the
   S50 the OF match yields the id `ak09915`.
9. **The period is a u32 of ns** under the spinlock (the spec says
   64-bit). It is at most 10⁹ (1 Hz), so nothing changes but the type, and
   `sampling_frequency` needs no 64-bit division.
10. **The IIO device lock is held for the whole raw read** (≥ 5 ms, at
    most about 55 ms), not only for the buffer check. The spec doesn't say
    when it is released. *Cost if wrong:* a `sampling_frequency` write or a
    dump waits for a raw read in progress.
11. **`debug_reg_dump` takes only the IIO device lock**, not the driver
    mutex (the spec's mutex list doesn't include it). With the buffer off
    and raw reads excluded by the same lock, nothing else touches the chip.
12. **"sensor overflow" is not rate-limited** (once per sample, as the
    spec).
13. **Bind/unbind through sysfs is allowed** (no `.suppress_bind_attrs`),
    unlike the other open drivers: the spec doesn't say stock suppresses
    it, and the IIO core handles an unbind.
14. **Open question 1 (fitted part):** only WIA `48 0e` is accepted, as
    stock. *Cost if wrong:* a genuine AK09915C (WIA2 `0x10`) fails probe
    with `-ENODEV`, as it would with stock.
15. **Open question 3 (dropped samples):** a sample with DRDY clear after
    the 4.5–5 ms wait is dropped silently, with no counter or log, as
    stock. *Cost if wrong:* the drop rate stays unmeasured.
16. **Open question 4 (S30 build):** only the S50 unit build
    (`c60a274d`) is implemented: modes `0x01` and `0x00`, the low-noise
    flag never set, CNTL1 never written. *Cost if wrong:* on an S30 the
    driver behaves as the S50's, not as the S30's stock module.

Matching stock on purpose (the plan's list): the trigger made current at
probe, the device and trigger names (`ak09915`, `ak09915-hrtimer<id>`),
the `CLOCK_BOOTTIME` timestamp plus 4.5 ms (not `iio_get_time_ns`, so
`current_timestamp_clock` has no effect), every log text and level
(including the error-level `WIA` line), the identity mount matrix (the
`axis_map_*`/`negate_*` properties are not read), the silent drop when
DRDY is clear, and remove's order (no power-down, no timer cancel, no put
of the current-trigger reference; `iio_device_free` drops it).

## Not verified

- **`ak09915` on the unit:** nothing has run on hardware: not the probe
  log, the trigger name, the buffered records against stock's, raw reads,
  `sampling_frequency`, `debug_reg_dump` or PM. Open questions 1–3 of the
  spec (fitted part, byte order, dropped samples) remain unresolved; the
  driver reproduces stock's choices (rulings 2, 14 and 15).
- **`imx462` beyond the 2026-12-04 tests:** ROI/S_SELECTION, HDR mode and
  a stack in the app are untested, and the `cam_s_pwr` log fix
  (`d9d07a5`) has not run on the unit. The
  `CONFIG_COMPAT` ioctl path is not compiled for this 32-bit kernel.
- **`video_rkcif` beyond the 2026-12-04 boot-time test:** ROI/
  S_SELECTION (both forwarding steps), the sensor-offset path through the
  imager's own capture, S_CROP/G_CROP/G_SELECTION, the LVDS selection and
  the reset path are untested. That stream-on passes for an ROI is shown
  only by the host test of the arithmetic.
- **`zwo-beeper` on the unit:** only the load-only check has run (it passed,
  2026-12-03). Its ring, ioctls and sysfs have never run on hardware, since no
  available unit has the beeper DT node.
- Ruling 10's gaps (gating, `rmmod eaf` during a train, the STOP-versus-expiry
  race) and Ruling 13's untested build were closed by the 2026-12-03 retest
  (see Results).
- **The `eaf` ramp beyond 400 pulses.** The full ramp from 1 ms to 0.5 ms
  (about 1000 pulses, about 750 ms) is INFERRED from the host model, which
  fits one measured point.
- **Nobody watched** the `eaf` and `pwm_gpio` conformance runs, apart from the
  gating check. The evidence is line states, ioctl results and positions.
- **GET_PWM's default on channels other than 5.**
- **Who sets channel 7 `esp` (GPIO 84) high at boot.** `rc.local` only
  inserts the modules. `air_ble` and `zwoair_imager` open the node, but neither
  re-drove channel 7 when restarted. Possibly a first-boot or one-time path.
  This is for the owner to find.
- Conformance gaps:
  - `eaf`: GET_LEVEL in mode 2, SET_LEVEL outside mode 1, SET_MODE leaving
    mode 2, `EFAULT` and count 0: covered, run on the unit 2026-12-03 (see
    Results, deferred minors);
  - "previous group off" after an invalid write (`pwrled_gpio`): run, but the
    case can't tell all lines from the previous group (see Differences);
  - `pwm_gpio`: `rmmod_during_pwm_running` can't tell a released line from one
    still driven low;
  - the dmesg check now compares kernel timestamps, so a wrapped ring buffer
    no longer hides a new line.

### Rebuilt after the rename (2026-12-04)

Rebuilt from the renamed sources with the same container and kernel objects.
Built with no warnings. Compared section by section with the builds above
(READ, ELF section hashes):

| module | sha256 | sections that differ from the tested build |
|---|---|---|
| `ak09915.ko` | `ab6fb1f7090ede2f59c09dbec6da187932d1dd7c36209677a50d7fe8c172cc40` | .debug_info .modinfo .note.gnu.build-id .rel.debug_info .symtab |
| `eaf.ko` | `2140ff886a0f57960164935ea9552cfcd108f7ccdf2b5833a0f224d98f5c3bdb` | .debug_info .modinfo .note.gnu.build-id .rel.debug_info .symtab |
| `imx462.ko` | `29b7ed742a497a85a27fbe25eaa27b2844abd4864b8a9e8795207e22135643c5` | .note.gnu.build-id .rodata.str1.4 |
| `pwm_gpio.ko` | `70b6a957e787763c72d8167b7faf09c60e67417cf6a3df8225016cc7a1ea7d2b` | .debug_info .modinfo .note.gnu.build-id .rel.debug_info .symtab |
| `pwrled_gpio.ko` | `1921feb1a4c8ddb690cc6759b65c5272591e0514d221e6a4ab6c3894ffdc21f5` | .debug_info .modinfo .note.gnu.build-id .rel.debug_info .symtab |
| `video_rkcif.ko` | `0b5569d77685c0e5d3e94285e462eb6913b9a7cf93a60433ff59bde0ccabc09a` | none |
| `zwo-beeper.ko` | `e14daae87a99e12185969b87d3971afb57f6f5974195713077bdc0cbcc399eed` | .debug_info .modinfo .note.gnu.build-id .rel.debug_info .symtab |

`.text`, `.data` and every other code or data section are byte-identical.
The differences are `MODULE_AUTHOR` (`.modinfo`), the debug info and
symbol table entries that refer to it, the build ID, and the `imx462` log line
"open freestar build" (`.rodata.str1.4`). `video_rkcif` is unchanged. Not
rerun on the unit (INFERRED equivalent: no code changed).
