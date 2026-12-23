# Power status on the unit (charger temperature)

Date: 2026-12-13. Release 0.3.1-319-gb67a036 (kernel patch 0003). Design: [`../superpowers/specs/2026-12-13-charger-temp-design.md`](../superpowers/specs/2026-12-13-charger-temp-design.md).

## Found

- Stock's `battery_capacity` read 100 on every call, `charger_status` was empty and `battery_temp` was -2147483648, while the kernel's gauge read 11 percent.
- Cause: stock's `BatteryChange` reads `battery/capacity`, `bq25890-charger/online` and `bq25890-charger/temp` in turn, and stops before it stores anything if the
  last read fails. Our kernel's charger driver had no `temp` attribute. OBSERVED: with a `temp` file added to stock's view (a tmpfs over its power-supply
  directory), stock immediately reported the kernel's capacity and the charger as online. That run used 188 (tenths of a degree), which stock reads as 188 degrees:
  it reported "Hot", and the scope shut down within a minute. (Stock's high-temperature limit is 60 degrees for four reads in a row; it is not proven that this
  was the cause, because the battery was also at 11 percent.)
- What stock expects, from its own code: whole degrees C. 0 or below is Cold, 1 to 10 Cool, 11 to 44 normal, 45 to 49 Warm, 50 or above Hot. Low-voltage
  shutdown on the S50 is below 3.1 V for three seconds.

## Fix

Kernel patch `0003` (`tools/kernel/patches/`): `bq25890-charger/temp` in whole degrees C from the chip's thermistor register, through the TI datasheet's
0, 10, 45 and 60 C points; the read fails when the ADC is not free-running or the register holds its reset value. Host test:
`tools/tests/test_kernel_bq25890_temp.py` (9 cases). The kernel was rebuilt with the initramfs extracted from the previous `p3i` kernel, so only the driver changed:
the decompressed kernels have the same length, the initramfs is byte for byte identical, `modules.builtin` is identical, and the new image has one more of the
instruction the patch adds. The previous kernel is kept as `out/p3i-before-0003` (not committed).

## Observed on the unit after the install (up 7 minutes, release confirmed, pending no)

| | kernel / chip | stock `pi_get_info` and `get_device_state` |
|---|---|---|
| capacity | 21 | 21 |
| charger online | 1 | true |
| temperature | thermistor 69.4 percent of REGN, so 8 C by the conversion | `battery_temp` 8, type normal |
| charger status | chip's NTC fault: cool (charging at reduced current) | `Cool` |

Before the install the same unit gave 100, empty, and -2147483648.

## Metrics (release 0.3.1-326-gae07d20, 2026-12-13)

`freestar-system --metrics 0.0.0.0:9479` serves the kernel's readings. Enabled on the unit with a systemd drop-in
(`/etc/systemd/system/freestar-system.service.d/metrics.conf`: an empty `ExecStart=` then the same command with the flag); off by default, as for the other daemons.
OBSERVED 09:24, scraped from the Mac, next to the kernel's own files read in the same second:

| | `/metrics` | kernel file |
|---|---|---|
| `freestar_battery_percent` | 26 | `battery/capacity` 26 |
| `freestar_battery_volts` | 3.6 | `battery/voltage_now` 3600000 |
| `freestar_charger_online` | 1 | `bq25890-charger/online` 1 |
| `freestar_charger_temperature_celsius` | 11 | `bq25890-charger/temp` 11 |

Tests: four unit tests in `daemons/telemetry/src/power.rs` (all four series, a file never readable is absent, a file that stops being readable is `NaN`, a negative
temperature) and a black-box test that starts the real binary with stock unreachable and scrapes it. Not yet seen: the owner's Prometheus scraping port 9479
(the job in `docs/telemetry/prometheus-scrape.yml` now lists it) and the two new dashboard panels in Grafana.

## One port (release 0.3.1-329-gddb84f9, 2026-12-13)

`freestar-system --metrics` now also folds in stackd (127.0.0.1:9477) and camerad (127.0.0.1:9478) at each scrape, with a `daemon` label on every sample.
OBSERVED 09:5x from the Mac, imaging daemons not running: port 9479 served the four battery and charger series, each labeled `daemon="system"` (32%, 3.688 V, online, 13 C).
NOT YET SEEN on the unit: stackd and camerad series appearing through 9479. Black-box tests cover it with fake sources (one live, one dead); the on-unit run needs stock stopped, so it waits for the next test window.
FIXED in release 0.3.1-332-g0abdb88: the unit reads `EnvironmentFile=-/home/pi/freestar/system.env` and runs `freestar-system $FREESTAR_SYSTEM_ARGS`. OBSERVED with the /etc drop-in deleted and the file holding `FREESTAR_SYSTEM_ARGS=--metrics 0.0.0.0:9479`: the process ran with that flag and 9479 answered. Surviving a further release is not yet seen (`/home/pi` is a separate mount, so it should).
FOUND earlier: the systemd drop-in that enables `--metrics` is lost on every release (the unit file ships in the root image and `/etc` is replaced), so it must be reapplied after each install until the flag has a persistent home (deferred).

## Still open

- The kernel's `bq25890-charger/status` stays `Not charging` while the chip's own register says fast charging (150 mA): the driver refreshes its state only
  on the chip's interrupt. Stock's text for the status comes from this file, so "Charging" and "Full" can lag.
- The conversion is exact at the four chip points and approximate between; whether it matches ZWO's driver away from them is unknown.
- The battery gauge's missing device-tree properties (`fb_temperature`, `energy_mode`, `zero_reserve_dsoc`); the DTB is ZWO's.
- Charging is refused below about 0 C and reduced below 10 C by the chip, correctly. A scope left outdoors in the cold on battery cannot recharge until it is warm.

## A further release keeps the metrics opt-in (0.3.1-338, 2026-12-13)

Release 0.3.1-338-g45f7825 (build caching and a Makefile, same image contents) was installed over 0.3.1-332 and confirmed
(`freestar status`: current 338, previous 332, pending no, tries 0). OBSERVED afterwards: `/home/pi/freestar/system.env` was
unchanged, `freestar-system` ran as `--metrics 0.0.0.0:9479`, and a scrape of 9479 returned
`freestar_battery_percent{daemon="system"}` and `freestar_charger_online{daemon="system"}`. So the opt-in survives a release.
Still not seen on the unit: stackd and camerad series through 9479.

## The imaging daemons through the one port (release 0.3.1-338, 2026-12-13)

Stock stopped, wheel closed, indoors, no slews. `freestar-camerad --metrics 127.0.0.1:9478` and `freestar-stackd --metrics 127.0.0.1:9477`
(loopback only), then `night_run.py stack 2000 6 identity` (7 frames stacked). OBSERVED on `GET :9479/metrics` from the Mac, with
`freestar-system --metrics 0.0.0.0:9479` running: series from all three daemons, each with its `daemon` label
(`stackd`: frame, stack and dark series; `camerad`: frame and capture series; `system`: battery and charger). `freestar_soc_temperature_celsius`,
which two daemons emit, appeared with one `# TYPE` line and two series. Then both daemons were killed by pid, stock was started and answered the
`set_wheel_position` that reopened the wheel (my `test_connection` poll used a bad argument, so it was not the check); the test directory was removed. So the single port carries the imaging daemons on the real unit.
Not yet seen: this wired into the shipped units (they are still started by hand with `--metrics`).

## The camera and stack units (release 0.3.1-343, 2026-12-13)

Installed over 0.3.1-338 and confirmed (pending no, tries 0). OBSERVED: `freestar-camerad` and `freestar-stackd` are `static` (not enabled)
and inactive after boot, stock world active. With the wheel closed, one `sudo systemctl start freestar-stackd` stopped the stock world and
started camerad and stackd; a scrape of 9479 then held `camerad` and `stackd` series beside `system`. `sudo systemctl start freestar-stock-world`
stopped both again, and the wheel reopened through stock. No frames were taken this time. Not seen: a stack run through the units, and traces
through `stackd.env`.

## Kernel patch 0004: the charger state refreshes on a read (release 0.3.1-346, 2026-12-13)

Patch `0004` (`tools/kernel/patches/`): a read of `status`, `online` or `health` re-reads the chip first; the interrupt handler's body is one helper both use.
Kernel rebuilt with the initramfs of the previous `p3i` (48 bytes larger, `modules.builtin` and config identical); the old kernel is kept as `out/p3i-before-0004`
(not committed). Installed over 0.3.1-343 on the charged unit (100 percent, on the charger): `CONFIRMED` after its reboot, kernel 4.19.111.

OBSERVED after the reboot: `status` Full, `online` 1, `health` Good, `temp` 15, capacity 100. All four read.

INCIDENT (power-cycled by the owner; see below): right after those reads I ran, over SSH, a recursive `grep -rl` of `/sys/kernel/debug/regmap` as root (looking for the chip's registers). That command
did not return, and the unit then stopped answering ping and SSH (checked for more than 10 minutes). The cause is NOT established: it may be that reading debugfs
register files hangs the kernel (nothing in 0004 touches debugfs), or it may be the new driver code. The unit needed a power cycle (see below for what was seen after it).
Lesson: never do a blind recursive read of debugfs on the unit.

After the power cycle (up 1 minute, release 0.3.1-346 current, pending no): `status` Full, `online` 1, `health` Good, `temp` 15, no charger, oops or hung-task line in `dmesg`.
Then 500 rounds of reading `status`, `online` and `health` back to back (1,500 chip refreshes through the new path): no failure, no kernel message, the unit stayed up.
So the new read path survives heavy use, which points at the debugfs read as the cause of the hang. That is not proof: the hang was not reproduced, and debugfs was not read again.
Still not seen: the original stuck case (status behind the chip) fixed, which needs the charge state to change while no interrupt arrives (the battery was full).

## A stack through the units, with traces (release 0.3.1-346, 2026-12-13)

`/home/pi/freestar/stackd.env` held `FREESTAR_STACKD_ARGS=--otlp http://<the owner's Tempo>:4318` (kept out of the repo; removed afterwards). Wheel closed, indoors, no slews.
One `sudo systemctl start freestar-stackd` stopped the stock world and started camerad and stackd; the process ran as
`freestar-stackd --metrics 127.0.0.1:9477 --otlp ...`. `night_run.py stack 2000 8 identity` stacked 9 frames, 0 dropped. OBSERVED in the owner's Tempo
(service `freestar-stackd`): a `frame` root per frame with its child spans, 1.8 to 3.2 s long. Then `systemctl start freestar-stock-world` stopped both units, the wheel was
reopened, and the test directory and `stackd.env` were removed. So the unit files, the env file and the trace export all work on the unit.

## Low-battery park on the unit (2026-12-13, release 0.3.1-362)

Release 0.3.1-362-gaec68cf installed and confirmed (`pending: no`, `tries: 0`). The rule is off in the release (no `--park-below` in `system.env`).
Tested with a second `freestar-system` started by hand on a spare loopback port (4799), its own state file, `--park-below 5` and `--power-root` on a
fake power-supply tree in `/tmp`, against the real stock imager. The arm was folded (`close: true`) before and after; stock accepted each `scope_park`.
The real service and the real gauge (100 percent) were not touched.

OBSERVED:

| fake gauge, charger | result |
|---|---|
| 4 percent, offline | `scope_park` accepted once, at the first read |
| still 4 percent, 25 s (two more reads) | no second park (latched) |
| back to 12, then 4 again | parked again (the gauge had risen 5 or more above the limit, so the episode ended): 2 parks |
| charger online at 4, then offline at 4 | parked again after the charger went off: 3 parks |

No panic in the process output; the process was stopped by its exact pid and `/tmp` was cleaned. NOT seen: stock actually moving the arm (it was already folded),
and a real discharge. The unreadable-gauge and unreadable-charger cases are host-tested only.

### Enabled on the unit (2026-12-13, owner-approved)

`/home/pi/freestar/system.env` is now `FREESTAR_SYSTEM_ARGS=--metrics 0.0.0.0:9479 --park-below 5` (the previous file is kept beside it as
`system.env.before-park`; it survives releases, see the release 338 section). After `systemctl restart --no-block freestar-system` the journal showed the
one-line notice that the park is armed, the daemon seeded within a second, the metrics still served (100 percent, charger online), and no park was sent
(the real gauge is 100). To turn it off: remove the flag from that file and restart the service.

## The charger status through an unplug and replug (release 890, 2026-12-23)

The chip's status register (0x0B, read directly) beside `bq25890-charger/status` and stock's `pi_status`, sampled every 2 s from a full battery:

| time | chip | kernel | stock |
|---|---|---|---|
| start | done, power good | Full, online 1 | Full |
| unplugged | not charging, no power | Discharging, online 0 | Discharging (2 s later) |
| replugged | fast charging, power good | Charging, online 1 | Charging |
| 70 s on | done, power good | Full, online 1 | Full (2 s later) |

The kernel matched the chip at every sample, the original fault (`Not charging` while fast charging) included. The gauge (`battery/status`,
`current_now`) lags by about a minute: it read `Full` for 56 s after the unplug and `Charging` for 70 s after the replug, with a negative
current for much of the fast charge. Nothing of ours decides on those two fields (the low-battery stops use `capacity`).
