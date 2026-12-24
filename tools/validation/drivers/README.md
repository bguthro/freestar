# On-device driver validation harness

Checks that an open replacement for a ZWO driver behaves like the stock one
on a real S50, with ZWO's app (`zwoair_imager`) unchanged. Each check makes
the app do something physical, samples the driver's observable state on the
scope, and prints a summary. Run it with the stock module, swap in ours, run
it again, and compare the summaries.

The specs these checks come from: [`docs/specs/drivers/`](../../../docs/specs/drivers/).
The stock results below are the baselines (OBSERVED 2026-12-02, firmware 7.75).

## Safety

- **Every host script performs a physical action** (focuser move, LED, heater,
  camera view). Run one only with the owner's explicit approval for that run;
  the scripts refuse to start without `--yes`.
- `long_exposure.py` starts a star-mode view. The scope must not be able to
  see the Sun. If the arm opens, the script parks it.
- **Do not open the sensor subdev** (`/dev/v4l-subdev*`, e.g. `v4l2-ctl`)
  while the imager runs: each open resets HFLIP, VFLIP, the test pattern and
  VBLANK. `cam_sync_sample.sh` avoids it on purpose.
- `device/swap.sh` unloads a driver the app depends on. It pauses
  `zwoair_daemon.sh` and stops the imager first, and reloads the stock module
  if ours fails to load. A reboot always restores stock (`/etc/rc.local`).

## Layout

| file | runs on | does |
|---|---|---|
| `host/common.py` | host | SSH/scp helpers and the authenticated JSON-RPC session (through a seestar_alp checkout) |
| `host/focuser_move.py` | host | focuser +N and back; summary per pulse train |
| `host/led_cycle.py` | host | every power-LED command, group by group, while someone watches; restores the style |
| `host/heater_duty.py` | host | heater at 10/20/30/80 %, duty of GPIO 82; off at the end |
| `host/long_exposure.py` | host | 5 s star-mode preview; master/XHS/hrtimer states and period |
| `device/eaf_sample.py` | scope (root) | eaf line states and read-only GET_MODE/GET_PWM, JSON lines |
| `device/led_cycle.py`, `device/led_style.py` | scope | LED commands with line sampling; read the current style |
| `device/gpio_duty.sh` | scope (root) | fraction of samples a GPIO reads high |
| `device/cam_sync_sample.sh` | scope (root) | `master-gpios`, `xvs-gpios`, XHS PWM, `imx462_hrtimer` expiry |
| `device/swap.sh` | scope (root) | swap `eaf`, `pwrled_gpio` or `pwm_gpio` between stock and ours (`--stop-holders` for `eaf`, `pwm_gpio`) |
| `device/imager.sh` | scope (root) | `stop`/`start` the imager (daemon paused/resumed) around a conformance test |
| `device/pwm_restore.py` | scope (root) | save the 14 `pwm_gpio` lines before a reload; restore channels 6–13 afterwards (used by `swap.sh pwm_gpio`) |
| `device/lib.sh` | scope | shared daemon/imager helpers, sourced by `swap.sh` and `imager.sh` |
| `device/conformance/conf.py` | scope | conformance runner: `@case`, `PASS`/`FAIL`/`SKIP` lines, exit code = failures |
| `device/conformance/pwrled_conf.py` | scope (root) | `pwrled_gpio` conformance cases |
| `device/conformance/eaf_conf.py` | scope (root) | `eaf` conformance cases (the focuser moves, net zero) |
| `device/conformance/pwm_gpio_conf.py` | scope (root) | `pwm_gpio` conformance cases (channel 5, the heater, only) |

Host scripts copy what they need to `/tmp/seestar-validation-host` on the
scope and delete that directory afterwards. It is separate from
`/tmp/seestar-validation`, where the swap and conformance scripts are copied
by hand, so a host script's cleanup cannot delete them mid-session. Run them as:

    export SEESTAR_ALP=/path/to/seestar_alp     # a checkout with its .venv-mcp
    $SEESTAR_ALP/.venv-mcp/bin/python host/focuser_move.py --yes

(do not run the seestar_alp server at the same time). The summary parsers are
unit-tested in `tools/tests/test_validation_summaries.py`.

## Copying to the scope

From the repository root, the same harness copy serves every module. The
`tar` pipe keeps the `conformance/` layout: `swap.sh`, `lib.sh`, `imager.sh`
and `pwm_restore.py` land in `/tmp/seestar-validation/`, and `conf.py` and the
`*_conf.py` scripts in `/tmp/seestar-validation/conformance/`. It leaves out
the local, git-ignored `__pycache__` directories (which `scp -r` would copy),
`COPYFILE_DISABLE=1` keeps macOS `tar` from adding `._*` files, and
`--no-xattrs` keeps out the extended attributes GNU tar would warn about. It
works with macOS bsdtar or GNU tar on the host and GNU tar on the unit.

    ssh pi@seestar.local 'mkdir -p /tmp/ours /tmp/seestar-validation'
    COPYFILE_DISABLE=1 tar --no-xattrs -C tools/validation/drivers/device --exclude __pycache__ -cf - . \
      | ssh pi@seestar.local 'tar -xf - -C /tmp/seestar-validation'

Then our module, built by `tools/kernel/build-zwo-drivers.sh` into `out/p2/extra/`
(one command per module):

    scp out/p2/extra/pwrled_gpio.ko pi@seestar.local:/tmp/ours/   # pwrled_gpio
    scp out/p2/extra/eaf.ko pi@seestar.local:/tmp/ours/           # eaf
    scp out/p2/extra/pwm_gpio.ko pi@seestar.local:/tmp/ours/      # pwm_gpio

`/tmp/ours/<module>.ko` is the default `OURS_KO` of `swap.sh` and the default
`--ko` of each `*_conf.py`.

## Swapping a module

    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/swap.sh eaf ours --stop-holders'
    ... run the checks ...
    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/swap.sh eaf stock --stop-holders'

(`swap.sh` needs `lib.sh` in the same directory, and for `pwm_gpio` also
`pwm_restore.py`; `--stop-holders` may go anywhere after the script name).
Our module must keep the stock module name and device node, so the app and
`rc.local` find it.

Holders (OBSERVED 2026-12-02):

| node | held by |
|---|---|
| `/dev/eaf-misc` | `zwoair_imager`; the `sudo` wrapper of `zwoair_file_server` |
| `/dev/pwm-gpio-misc` | `zwoair_imager` (2); the file-server wrapper (2); `air_ble` |
| `/dev/pwrled-misc` | nobody (the imager opens it per write) |
| `/dev/video1`, `/dev/v4l-subdev2` | `zwoair_imager`; the file-server wrapper |

The imager launches `sudo zwoair_file_server`, and the `sudo` wrapper
inherits the imager's open descriptors. It survives an imager restart, so
stopping the imager does **not** free `eaf` or `pwm_gpio`. Without a flag,
`swap.sh` stops only the imager and aborts while other holders remain, so it
can swap only `pwrled_gpio`.

`swap.sh … --stop-holders` is the holder procedure:

1. After stopping the imager, it prints and stops (TERM, then KILL after 5 s)
   the file server, both the `sudo` wrapper and its child, and for `pwm_gpio`
   also `air_ble`. It records each one's cwd and user. `bsa_server` is left
   running.
2. If the node is still held, it aborts: it resumes the daemon, restarts the
   holders and exits 1.
3. It swaps the module, resumes the daemon and waits for the imager.
4. It waits up to 30 s for the imager to relaunch the file server. The
   imager's strings contain a launch command for it (found by the controller
   with `strings` on the unit; INFERRED that a fresh imager runs it; when is
   unknown). If it doesn't come back, the script
   starts it detached (`setsid sudo …/zwoair_file_server`) from its recorded
   cwd, without the imager's `killall -2 nginx`.
5. For `pwm_gpio`, it restarts `air_ble` detached, as its recorded user
   (`pi`) from its recorded cwd (`/tmp/bsa_server/config`).
6. For `pwm_gpio`, it restores the static outputs the imager doesn't
   re-drive. Any `pwm_gpio` reload, stock or ours, probes all 14
   `seestar-gpios` lines as inputs. The imager re-drives channels 1–4 but not
   channel 7 (`esp`, GPIO 84, `out hi` at boot), which would stay an input
   until a reboot (OBSERVED 2026-12-02).
   - Before `rmmod`, `swap.sh` saves the 14 lines (`pwm_restore.py snapshot
     /tmp/pwm_gpio_lines.json`).
   - Right after `insmod`, before the imager is resumed, `pwm_restore.py
     restore --early` sets channels 6–13 that were outputs back at once, so
     the mount controller (channel 7) is off only for the reload itself. It
     doesn't report channels 1–5, which the imager hasn't re-driven yet.
   - After the imager and the holders are back, `pwm_restore.py restore
     --wait 30` re-checks the diff about every 2 s for up to 30 s, and stops
     early once nothing differs (the imager may take more than 10 s to
     re-drive channels 1–4; OBSERVED 2026-12-03). Only at the deadline does
     it set every channel 6–13 that was an output and still differs back to
     it with SET_MODE 1 and SET_LEVEL. It prints each restore and the
     remaining diff; if `/dev/pwm-gpio-misc` can't be opened it says so and
     still prints the diff.
   - It never drives channels 1–4. A power port left as an **input** gives a
     `WARNING` line. A level difference on a port that is still an output is
     only reported, because the imager can run a port as PWM (`is_pwm`): port 1
     was high in 201 of 400 samples (OBSERVED 2026-12-03). Channel 5 (the heater) is left to the imager; channel 0 and lines
     that were inputs are only reported.
   - It exits 1 if a difference remains.
   - The snapshot records the boot it was taken in (`boot_id`, and `btime`
     from `/proc/stat` as a fallback). A snapshot from an earlier boot, or in
     the old format, is **refused**, so a stale file from an earlier session
     is never used if a later snapshot write failed. Then only channel 7 is
     restored, and the tool exits 1.
   - Channel 7's expected state is always `out hi`. If the snapshot shows it
     as an input (an earlier restore failed), the tool prints a `WARNING` and
     restores it to `out hi` anyway.
   - **Channel 7 is the mount controller's enable** (OBSERVED 2026-12-03, see
     the `pwm_gpio` spec). Every `pwm_gpio` reload therefore power-cycles the
     mount controller until the restore. If anything queried the mount while
     channel 7 was released, the guider times out against it and stays
     disconnected after the restore. The early restore keeps that window to
     the reload itself. Check with a mount query
     (`scope_get_horiz_coord`). If it returns nothing, restart the guider:
     `sudo kill $(pgrep -x zwoair_guider)`. The daemon relaunches it without
     `-H`, so there is no homing move. Only swap `pwm_gpio` with the arm closed
     and the mount idle.
   - `swap.sh pwm_gpio` needs `pwm_restore.py` next to it.
7. It prints `state:` lines for the imager, each holder and the node's
   holders. It exits 1 if one of them is not running.

It needs `setsid`, `su` and `sudo`, and checks for them before stopping
anything. The camera modules are also held by the media pipeline and need
their own procedure.

## Conformance tests

A conformance test checks a driver's userspace interface (writes, reads,
errnos, line levels) against its spec, case by case, on the scope. It must pass
against the **stock** module first, which shows the test matches reality, and
then against ours. Running one is a physical action (the LED changes color
for about 30 s): only with the owner's approval for that run.

Copy the harness as in [Copying to the scope](#copying-to-the-scope) and stop
the imager, so nothing else writes the driver. For `pwrled_gpio`:

    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/imager.sh stop'
    ssh pi@seestar.local 'sudo python3 /tmp/seestar-validation/conformance/pwrled_conf.py --which stock'
    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/imager.sh start'

The others run the same way: `conformance/eaf_conf.py` and
`conformance/pwm_gpio_conf.py` in `/tmp/seestar-validation/`.

Options of every `*_conf.py`:

- `--which stock|ours`: the module loaded (`swap.sh` chooses it). Cases that
  only apply to ours print `SKIP` for stock.
- `--case NAME`: run one case only (an unknown name is a failure).
- `pwrled_conf.py --ko PATH`: our module, re-inserted by
  `rmmod_during_breathe` (default `/tmp/ours/pwrled_gpio.ko`).
- `pwrled_conf.py` and `pwm_gpio_conf.py --stock-ref VALUE`: for a case whose
  expected value stock settles (`previous_group_off`, `set_mode_same_mode`).
  On stock the case always passes and prints `ref=VALUE`. Pass that VALUE to
  the ours run; without it the case SKIPs on ours.

Each case prints `PASS name`, `FAIL name: why` or `SKIP name: why`; lines
starting with `#` are information. The exit status is the number of failures
(64: a precondition failed, such as not root, the node missing or the imager
running). Each script's teardown runs on every exit: normal, a failure,
Ctrl-C, and SIGTERM or SIGHUP (an ssh drop), which raise `SystemExit` through
`conf.exit_on_signals`; further signals are ignored during the teardown.
`pwrled_conf.py` reads the imager's LED style first and writes it back at
exit.

`pwrled_conf.py` cases (`docs/specs/drivers/pwrled_gpio.md`):

| case | checks |
|---|---|
| `write_valid_returns_len` | write `7` returns 1 |
| `write_newline_efault` | `1\n` gives `EFAULT` |
| `write_13_efault` | `13` gives `EFAULT` |
| `write_21_bytes_efault` | a 21-byte payload gives `EFAULT` |
| `read_reports_last_cmd` | after `5` the read buffer holds `5`; `read()` returns 0 (stock) or the text length (ours, as the spec recommends) |
| `steady_levels` | for `0`, `1`, `2`, `3`, `10`, GPIO 85/86/87 levels equal the group mask (raw high = on) |
| `invalid_keeps_lines` | after `2` then `x` (`EFAULT`), line 86 is still high |
| `previous_group_off` | `2`, then `x` (`EFAULT`), then `1`: which of 85/86/87 are high. Does "previous group off" mean only the last group or every line? Stock passes and prints `ref=85=…,86=…,87=…`; ours is compared with `--stock-ref` |
| `rmmod_during_breathe` | ours only: `9`, `rmmod pwrled_gpio`, no new kernel problem in `dmesg` (see below), `insmod --ko` again, `/dev/pwrled-misc` back |

`eaf_conf.py` (`docs/specs/drivers/eaf.md`) **moves the focuser**. Channel 3
is STEP, 6 is DIR (0 = towards higher positions) and 10 is ENABLE
(active-low). Every train sent with ENABLE low is paired with an equal one in
the other direction, so the net motion is zero. The largest excursion is 400
steps (`ramp_500us_duration`, `stop_returns_completed`). Before a run, check
that the focuser is at least 400 steps from the end it moves towards first
(positions 0–2600), or pick the other end with `--first-dir 1`.

Safety net and restore:
- The script keeps a ledger of the steps it sent with ENABLE low. At exit it
  drives any non-zero balance back with ENABLE low (up to 500 steps), except
  after a train timed out, when it only prints the balance.
- Steps sent with ENABLE high are not booked with `--gating confirmed`.
  With `--gating unconfirmed` they go to a second ledger that is only
  printed, never driven back: driving them back with ENABLE low would move
  the focuser if ENABLE high does in fact block steps.
- At start it saves every static output (mode 1). At exit it writes them back
  with ENABLE high, and leaves STEP stopped (an input).

Extra options:
- `--gating confirmed|unconfirmed` (default `confirmed`): whether ENABLE high
  blocks steps. It does: `enable_gating_check` with the owner watching, 20 + 20
  pulses with ENABLE high gave no motion or sound (OBSERVED 2026-12-03,
  `docs/specs/drivers/eaf.md` channel table). Use `unconfirmed` on another
  unit until that check has been repeated there.
- `--gating-wait SECONDS` (default 10): the lead-in before
  `enable_gating_check` pulses.
- `--first-dir 0|1`: the direction of each pair's first leg.
- `--ko PATH` (default `/tmp/ours/eaf.ko`): our module, used by
  `rmmod_during_train`.

| case | checks |
|---|---|
| `open_ioctl_numbers` | GET_MODE and GET_PWM succeed on channels 0–12; channel 13 gives `EINVAL` |
| `errno_bad_magic`, `errno_number_0`, `errno_number_9` | magic `'Z'`, number 0 and number 9 give `EINVAL` |
| `errno_duty_101` | SET_PWM with duty 101 gives `EINVAL`; GET_PWM is unchanged |
| `errno_start_period_0` | ENABLE high: START after SET_PWM with period 0 gives `EINVAL` |
| `errno_start_twice` | net-zero pair of 20 at 1.5 ms; a second START during the first leg gives `EINVAL` |
| `set_pwm_returns_to_input` | ENABLE high: STEP SET_MODE 1, then SET_PWM; GET_MODE reports 0 |
| `count_and_remaining` | net-zero pair of 20 at 1.5 ms; each leg ends in mode 2 with remaining 0, and STOP then returns the configured count, 20 (stock, OBSERVED 2026-12-02) |
| `stop_returns_completed` | 400 at 1.5 ms, STOP after 0.1 s: the return value is > 0 and lies between the count completed before STOP and 400. The reverse leg is the return value + 1 (the partial pulse has risen). PASS prints the values |
| `backlash_excluded` | net-zero pair, count 10 and backlash 5; remaining never exceeds 10 |
| `ramp_500us_duration` | net-zero pair of 400 at 500,000 ns, polled every ~1 ms; each train takes < 2 s. PASS prints both durations (compare stock and ours within 5 %) |
| `start_stop_storm` | 1000 START/STOP cycles of count 1; then mode 0 and no new kernel problem in `dmesg` (`conf.KERNEL_PROBLEM`, below). `--gating confirmed`: ENABLE high and STOP a random 0–2 ms after START (near the timer's expiries). Otherwise: ENABLE low, DIR flipped every cycle, and STOP after remaining 0 (the STOP-versus-expiry race is not covered) |
| `get_level_mode2_einval` | ENABLE high, a net-zero pair of 2-pulse trains; each ends in mode 2, where GET_LEVEL gives `EINVAL` |
| `set_level_outside_mode1_einval` | SET_LEVEL 0 on STEP in mode 0 gives `EINVAL`; the mode stays 0 |
| `set_mode_leaving_2_halts` | `--gating confirmed` only: ENABLE high, START 400 at 1.5 ms, SET_MODE 0 after 50 ms: mode 0, the remaining count no longer falls, the line is `in`. PASS prints the remaining counts (unspecified) and STOP's return afterwards |
| `efault_bad_pointer` | GET_MODE with the user pointer 1 gives `EFAULT` (read-only) |
| `unlimited_train_counts_down` | `--gating confirmed` only: ENABLE high, count 0: GET_PWM shows 4294967295, remaining starts there and falls; STOP after ~50 ms returns 4294967295 − remaining. PASS prints the values |
| `rmmod_during_train` | ours and `--gating confirmed` only: ENABLE high, a train of 200 at 1.5 ms, `rmmod eaf` after 0.1 s. Then no oops, no channel line left an output, `insmod --ko` works, and all 13 lines are inputs. Fails first if another process holds `/dev/eaf-misc` (rmmod would be refused) |
| `enable_gating_check` | **only with `--case enable_gating_check`**, while the owner watches: after `--gating-wait` s, ENABLE high, 20 pulses at 1.5 ms with DIR 0, then 20 with DIR 1 |

`pwm_gpio_conf.py` (`docs/specs/drivers/pwm_gpio.md`) **pulses the dew
heater** and drives **channel 5 (GPIO 82) only**. Every ioctl passes one guard
that refuses any other channel index (index 14 is allowed for
`errno_index_14`, which the driver rejects); channels 1–4, the user's power
ports, are never addressed. The number-9 probe sends an all-zero payload, so
a package-build unit (where 9 is GLOBAL_SET) rejects it too. At start it saves
channel 5's mode, PWM settings and (in mode 1) level; at exit it STOPs
channel 5, writes back the PWM settings and, if it was a static output, mode
1 and its level. A channel that was running is left stopped (the imager
re-applies its heater setting when it restarts). Extra options:
- `--ko PATH` (default `/tmp/ours/pwm_gpio.ko`): our module, re-inserted by
  the `rmmod_*` cases.
- `--holders-stopped`: nothing else holds `/dev/pwm-gpio-misc` (the file
  server and `air_ble` are stopped). The `rmmod_*` cases SKIP without it.
- `--stock-ref VALUE`: see above (`set_mode_same_mode`).

| case | checks | heater on |
|---|---|---|
| `errno_bad_magic`, `errno_number_0`, `errno_number_9` | magic `'Z'`, number 0, number 9 (all-zero payload) give `EINVAL` | no |
| `errno_index_14` | GET_MODE on index 14 gives `EINVAL` | no |
| `errno_set_pwm_duty_gt_period` | after SET_PWM 100,000/10,000, SET_PWM with duty 100,001 gives `EINVAL`; GET_PWM unchanged | no |
| `set_mode_2_is_noop` | SET_MODE 2 from mode 0 returns 0; mode stays 0, GPIO 82 stays `in` | no |
| `set_level_needs_mode_1` | SET_LEVEL 0 in mode 0 gives `EINVAL` | no |
| `heater_10pct_duty` | period 100,000, duty 10,000, START, 2 s of GPIO 82 samples: mode 2, line `out`, high in 5–15 % of ≥ 100 samples; STOP returns 0 and the line is `in` | 2 s at 10 % |
| `start_stop_storm` | 1000 START/STOP cycles at 10 %, STOP 0–0.3 ms after START: every STOP returns 0, then mode 0, line `in`, no new kernel problem in `dmesg` (`conf.KERNEL_PROBLEM`, below). PASS reports the new "not in PWM mode" lines | ~1000 × < 1 ms at 10 % |
| `set_mode_same_mode` | SET_MODE 1, SET_LEVEL 1, SET_MODE 1 again, then GET_LEVEL and GPIO 82's state: is a SET_MODE to the current mode a no-op (still high) or does it drive low? Stock passes and prints `ref=get_level=…,gpio82=…`; ours is compared with `--stock-ref`. Fails if the heater was on for 0.5 s or more; STOP in `finally` | < 0.5 s static high |
| `rmmod_during_pwm` | ours and `--holders-stopped` only: 0.1 s at 10 %, STOP, close, `rmmod pwm_gpio`; GPIO 82 released, no oops; `insmod --ko`; node back, GPIO 82 `in`. Fails first if another process holds the node. Afterwards channels 1–4 are inputs (as after any swap) until the imager restarts | 0.1 s at 10 % |
| `rmmod_during_pwm_running` | ours and `--holders-stopped` only: START at 10 %, close the fd with the PWM running, `rmmod pwm_gpio` after 0.1 s (remove must stop it). GPIO 82 then released, or listed only as `in` / `out lo` (not driven); no oops; `insmod --ko`; node back, GPIO 82 `in` | ~0.1 s at 10 % (more only if rmmod fails; teardown STOPs it) |

Both `rmmod_*` cases also reprobe all 14 lines as inputs.
- They save the lines to `/tmp/pwm_gpio_lines.json` before `rmmod`. That
  needs `pwm_restore.py`: next to the script, or one directory up as the
  copy above leaves it (`/tmp/seestar-validation/pwm_restore.py`).
- After `insmod` they print a `# WARNING` with the diff. They don't restore
  it themselves: this script drives channel 5 only.
- After `imager.sh start`, run `python3 /tmp/seestar-validation/pwm_restore.py
  restore /tmp/pwm_gpio_lines.json --wait 30` as root.

The `dmesg` checks of all three scripts use one pattern, `conf.KERNEL_PROBLEM`:
`Oops`, `BUG:`, `WARNING:` or `hrtimer: interrupt took` (not `DEBUG:`). They
take the lines logged after the case started by kernel timestamp
(`conf.dmesg_mark` / `conf.dmesg_since`), not by line count, so a wrapped
ring buffer cannot hide a new line.

The runner's helpers are unit-tested in `tools/tests/test_conformance_conf.py`;
`eaf_conf.py`'s helpers, and its cases against a fake driver that follows the
spec, in `tools/tests/test_eaf_conf.py`; `pwm_gpio_conf.py`'s, with its
channel guard, in `tools/tests/test_pwm_gpio_conf.py`.

## Stock baselines (OBSERVED 2026-12-02)

**Focuser** (+100 and back from 1563):

    train 0: period_ns=1500000 duty=50 count=100 backlash=0 dir=['out/lo'] en_during=['out/lo'] end(mode,remaining,step)=(2, 0, 'out/lo')
      timing: duration~0.15s en_release~0.85s
    train 1: ... dir=['out/hi'] ... (same otherwise)

**Power LED** (commands 1–12): steady commands show one state, blink and
breathe toggle. Colors: A (1, 4, 7) red, B (2, 5, 8) green, A+B (3, 6, 9)
yellow/orange, C (10, 11, 12) blue. Imager idle style: `2`.

**Heater**: 10/20/30/80 % → about 10.0/21.1/31.0/79.5 % of samples high.
Off leaves the line driven low; after an imager restart (before any heater
command) GPIO 82 reads as an input.

**Long exposure** (5000 ms):

    states (master, xhs-pwm, hrtimer): lo,off,no-timer -> hi,off,no-timer -> hi,on,timer -> hi,off,no-timer
    hrtimer periods (s): [4.833]

`master-gpios` returns to 0 only at a later exposure change.
