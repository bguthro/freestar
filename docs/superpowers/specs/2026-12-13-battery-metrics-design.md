# Battery and charger metrics: design

Date: 2026-12-13. Approved by the owner in conversation (the first step of "battery in telemetry and a low-battery rule", `docs/research/deferred.md`).

## Why

On 2026-12-13 the scope ran flat while unattended and nothing showed it ([`validation/power-status-on-unit.md`](../../validation/power-status-on-unit.md)). The
battery state should be in the owner's Prometheus and Grafana like the rest of the telemetry, so a falling cell can be seen and alerted on.

## Goal

`freestar-system` (always running under a Freestar boot) can serve the kernel's battery and charger readings on `/metrics`, opt in with `--metrics ADDR`,
like `freestar-stackd` and `freestar-camerad`: no flag, no port.

| Metric | Type | From |
|---|---|---|
| `freestar_battery_percent` | gauge | `/sys/class/power_supply/battery/capacity` |
| `freestar_battery_volts` | gauge | `battery/voltage_now` (microvolts) divided by one million |
| `freestar_charger_online` | gauge, 1 or 0 | `bq25890-charger/online` |
| `freestar_charger_temperature_celsius` | gauge | `bq25890-charger/temp`, the patch-0003 file: whole degrees C |

Read every 10 seconds. A value that cannot be read is exported as `NaN` once the series exists (never as a stale or zero value) and is not exported at all until it
has been read once; Prometheus then shows the gap, and an alert can fire on it.

## Anti-goals

- No port by default, and no new unauthenticated listener unless the owner turns it on.
- No battery or charger value that stock reports: the source is the kernel files, which are the truth.
- Not in this change: stopping or parking a run on low charge. That needs a decision on who parks (a stock call from a supervisor) and is on the deferred list.

## Approach

A `power` module in `freestar-telemetry` (the shared crate), reading a root directory (`/sys/class/power_supply` in the daemon, a temporary directory in the
tests), and `freestar-system --metrics`. The scrape job and README gain port 9479; the dashboard gains a battery panel and a charger temperature panel.
Rejected: putting it in stackd and camerad (they run only while imaging, and the battery matters most when nothing else is running).
