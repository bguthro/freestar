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
| `device/swap.sh` | scope (root) | swap `eaf`, `pwrled_gpio` or `pwm_gpio` between stock and ours |
| `device/imager.sh` | scope (root) | `stop`/`start` the imager (daemon paused/resumed) around a conformance test |
| `device/lib.sh` | scope | shared daemon/imager helpers, sourced by `swap.sh` and `imager.sh` |
| `device/conformance/conf.py` | scope | conformance runner: `@case`, `PASS`/`FAIL`/`SKIP` lines, exit code = failures |
| `device/conformance/pwrled_conf.py` | scope (root) | `pwrled_gpio` conformance cases |

Host scripts copy what they need to `/tmp/seestar-validation` on the scope
and delete it afterwards. Run them as:

    export SEESTAR_ALP=/path/to/seestar_alp     # a checkout with its .venv-mcp
    $SEESTAR_ALP/.venv-mcp/bin/python host/focuser_move.py --yes

(do not run the seestar_alp server at the same time). The summary parsers are
unit-tested in `tools/tests/test_validation_summaries.py`.

## Swapping a module

    ssh pi@seestar.local 'mkdir -p /tmp/ours /tmp/seestar-validation'
    scp device/swap.sh device/lib.sh pi@seestar.local:/tmp/seestar-validation/
    scp our.ko pi@seestar.local:/tmp/ours/eaf.ko
    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/swap.sh eaf ours'
    ... run the checks ...
    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/swap.sh eaf stock'

(`swap.sh` needs `lib.sh` in the same directory). Our module must keep the stock module
name and device node, so the app and `rc.local` find it.

Holders (OBSERVED 2026-12-02):

| node | held by |
|---|---|
| `/dev/eaf-misc` | `zwoair_imager`; the `sudo` wrapper of `zwoair_file_server` |
| `/dev/pwm-gpio-misc` | `zwoair_imager` (2); the file-server wrapper (2); `air_ble` |
| `/dev/pwrled-misc` | nobody (the imager opens it per write) |
| `/dev/video1`, `/dev/v4l-subdev2` | `zwoair_imager`; the file-server wrapper |

The imager launches `sudo zwoair_file_server`, and the `sudo` wrapper
inherits the imager's open descriptors. It survives an imager restart, so
stopping the imager does **not** free `eaf` or `pwm_gpio`. Whether a new imager
relaunches the file server if it is gone is not yet known. `air_ble` is
restarted with `/home/pi/ASIAIR/bin/bluetooth.sh start`. `swap.sh` stops only
the imager and aborts while other holders remain; so today it can swap only
`pwrled_gpio`. Swapping `eaf` or `pwm_gpio` needs a holder procedure (planned
in `docs/superpowers/plans/2026-12-02-open-misc-drivers.md`, Task 4).
The camera modules are also held by the media pipeline and need their own
procedure.

## Conformance tests

A conformance test checks a driver's userspace interface (writes, reads,
errnos, line levels) against its spec, case by case, on the scope. It must pass
against the **stock** module first, which shows the test matches reality, and
then against ours. Running one is a physical action (the LED changes colour
for about 30 s): only with the owner's approval for that run.

Copy the scripts into one directory and stop the imager, so nothing else writes
the driver:

    ssh pi@seestar.local 'mkdir -p /tmp/seestar-validation'
    scp device/lib.sh device/imager.sh device/conformance/conf.py \
        device/conformance/pwrled_conf.py pi@seestar.local:/tmp/seestar-validation/
    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/imager.sh stop'
    ssh pi@seestar.local 'sudo python3 /tmp/seestar-validation/pwrled_conf.py --which stock'
    ssh pi@seestar.local 'sudo sh /tmp/seestar-validation/imager.sh start'

Options of every `*_conf.py`:

- `--which stock|ours`: the module loaded (`swap.sh` chooses it). Cases that
  only apply to ours print `SKIP` for stock.
- `--case NAME`: run one case only (an unknown name is a failure).
- `pwrled_conf.py --ko PATH`: our module, re-inserted by
  `rmmod_during_breathe` (default `/tmp/ours/pwrled_gpio.ko`).

Each case prints `PASS name`, `FAIL name: why` or `SKIP name: why`; lines
starting with `#` are information. The exit status is the number of failures
(64: a precondition failed, such as not root, the node missing or the imager
running). `pwrled_conf.py` reads the imager's LED style first and writes it
back at exit, also after a failure.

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
| `rmmod_during_breathe` | ours only: `9`, `rmmod pwrled_gpio`, no new `Oops`/`BUG`/`WARNING` in `dmesg`, `insmod --ko` again, `/dev/pwrled-misc` back |

The runner's helpers are unit-tested in `tools/tests/test_conformance_conf.py`.

## Stock baselines (OBSERVED 2026-12-02)

**Focuser** (+100 and back from 1563):

    train 0: period_ns=1500000 duty=50 count=100 backlash=0 dir=['out/lo'] en_during=['out/lo'] end(mode,remaining,step)=(2, 0, 'out/lo')
      timing: duration~0.15s en_release~0.85s
    train 1: ... dir=['out/hi'] ... (same otherwise)

**Power LED** (commands 1–12): steady commands show one state, blink and
breathe toggle. Colours: A (1, 4, 7) red, B (2, 5, 8) green, A+B (3, 6, 9)
yellow/orange, C (10, 11, 12) blue. Imager idle style: `2`.

**Heater**: 10/20/30/80 % → about 10.0/21.1/31.0/79.5 % of samples high.
Off leaves the line driven low; after an imager restart (before any heater
command) GPIO 82 reads as an input.

**Long exposure** (5000 ms):

    states (master, xhs-pwm, hrtimer): lo,off,no-timer -> hi,off,no-timer -> hi,on,timer -> hi,off,no-timer
    hrtimer periods (s): [4.833]

`master-gpios` returns to 0 only at a later exposure change.
