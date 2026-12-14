# Charger temperature: design (power status stage)

Date: 2026-12-13. Status: approved by the owner in conversation (the fix belongs in the kernel driver, not in the front).

## Why

Stock's `pi_get_info` and `get_device_state` report `battery_capacity` 100 and an empty `charger_status`, whatever the cell holds. Found 2026-12-13: the scope
was left unattended outdoors, ran flat, and stock's figure never moved ([`validation/sky-night-2026-12-13.md`](../../validation/sky-night-2026-12-13.md)).

Cause, from stock's own code (`CPiStatusChecker::BatteryChange` in `zwoair_imager`, v3.5.0, the version on the unit) and from the unit: stock reads, in order,
`battery/capacity`, `bq25890-charger/online` and `bq25890-charger/temp`. If the `temp` read fails it logs "read temp failed" and stops before it stores the
capacity or the charge state, so the defaults stay. Our kernel is built from Firefly's tree, whose `bq25890` driver has no `temp` attribute (the kernel notes
list that driver as one of two differences from stock). Proven on the unit: with a `temp` file present in stock's view, stock reported 11 percent and the
charger as online.

## Goal

The charger driver exposes `temp` the way stock's code reads it, so stock's own status (and so the phone app, seestar_alp and our front) is right.

## Anti-goals

- No rewriting of replies in the front, and no change to stock's code. The kernel driver is the only change.
- No invented numbers: the temperature must come from the chip's thermistor reading, and a missing reading must read as an error, as it does today.

## The interface stock expects (read from the decompiled code)

- `temp` is whole degrees Celsius, parsed with `strtol` (the kernel convention is tenths; stock does not divide).
- Stock buckets it as: 0 or below Cold, 1 to 10 Cool, 11 to 44 normal, 45 to 49 Warm, 50 or above Hot; 60 or above counts toward a shutdown. A false hot
  reading would therefore shut the scope down, so a reading that is not trustworthy must fail the read.

## Approach

Add `POWER_SUPPLY_PROP_TEMP` to `drivers/power/supply/bq25890_charger.c`, as patch `0003`, with the conversion in a small header
(`bq25890_temp.h`) so it can be tested on the host.

- Source: register `TSPCT` (0x10), thermistor voltage as a percentage of the reference, `21 + 0.465 x value` percent (datasheet, REG10).
- Conversion: piecewise linear through the chip's own JEITA thresholds, typical values from the TI datasheet (SLUSC86D, electrical characteristics):
  73.25 percent = 0 C (T1), 68.25 = 10 C (T2), 44.75 = 45 C (T3), 34.375 = 60 C (T5). These are exactly stock's bucket edges, so the bucket is right where it
  matters; between them the conversion is approximate (a real thermistor is curved), and the same slopes extend beyond 0 C and 60 C. Result clamped to -40..125.
  Checked against the unit on 2026-12-13: the chip flipped from cold to cool between 72.6 and 72.2 percent, which agrees with T1 plus the 1.4 percent hysteresis.
- Trust: return `-ENODATA` when the ADC is not in continuous mode (`CONV_RATE` = 0, so the register is stale) or when `TSPCT` holds its reset value 0.

## Approaches considered

- Rewrite the battery fields in the front: works for the app, but it papers over a kernel gap and means the front starts editing stock replies. Kept as the
  fallback if the kernel path fails.
- A fixed temperature per fault band: invents numbers. Rejected.

## Left to the builder

- Exact C. The test fixes the conversion's values; the rest follows the driver's style.

## Not covered

- The wire strings of stock's `charger_status` beyond what the code shows, and the battery gauge's missing device-tree properties (`fb_temperature`,
  `energy_mode`, `zero_reserve_dsoc`; the DTB is ZWO's and stays).
- Whether the charger refuses a cold pack: that is correct chip behaviour.

## Checked against ZWO's driver (2026-12-13)

Read from the stock kernel (4.19.111, armv7) for structure and constants only; nothing from it is in the repo. ZWO's `bq25890-charger` supply lists
11 properties, including `TEMP` (46). Its `get_property` converts the raw TSPCT value (0 to 0x7f) with a **128-entry table in whole degrees C**
(84 at value 0, 0 at value 111, -18 at value 127), not a formula; it also uses the reading in its own charge-state logic (bands around 10, 45 and 50 C).

Our four-point formula (patch 0003) agrees with the table at the datasheet points and to within 1 C from 10 to 30 C. Between about 15 and 45 C it reads
up to 2 C **low** (value 90: ZWO 20, ours 18.0), and above 60 C it differs by up to 5 C (an extrapolation). That is fine for a metric and for a
warm-pack warning; do not use it for a threshold tighter than 2 C. Replacing the formula with the 128 values would match stock exactly; it needs a
kernel rebuild, so it is deferred.
