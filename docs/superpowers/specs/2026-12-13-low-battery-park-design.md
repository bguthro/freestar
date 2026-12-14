# Low-battery park: design

Date: 2026-12-13. Approved by the owner in conversation: configurable, and 5 percent rather than 20.

## Why

On 2026-12-13 the scope ran flat while unattended. Stock acts only near empty (it plays alarms and powers itself off at a low-voltage cut) and never
parks first; a scheduler on the host (seestar_alp) or a stock plan does not stop on a low battery. `night_run.py` has its own rule, but nothing covers
other runs. See [`2026-12-13-battery-metrics-design.md`](2026-12-13-battery-metrics-design.md), which left this open.

## Goal

`freestar-system --park-below PERCENT` (1 to 50): when the kernel gauge is at or below PERCENT and the charger is not online, `freestar-system` sends stock's
`scope_park` once. 5 is the value the owner picked. Set it in `/home/pi/freestar/system.env` (`FREESTAR_SYSTEM_ARGS`), like `--metrics`.

- Opt-in: no flag, no behaviour. The release never turns it on. The owner's enabling it is the authorization for an unattended park.
- Read every 10 seconds from the same kernel files as the metrics (`battery/capacity`, `bq25890-charger/online`); works without `--metrics`.
- Once per low episode (latched). A failed park (stock down or refusing) is retried on the next read. The latch re-arms when the charger comes online or the
  gauge is back at PERCENT + 5 or more, so a second low episode parks again.
- An unreadable gauge never parks (the metric shows it as `NaN`): acting on missing data could fold the arm in the middle of a manual session. An unreadable
  charger file counts as not charging.

## Anti-goals

- No shutdown or power-off: stock already powers off at its low-voltage cut.
- No stopping of the host scheduler: it is not ours. After a park it may try to slew again; stock decides.
- No new listener, no new port, no request or reply bodies in the journal (one line: the percentage, the threshold and whether stock accepted).

## Approach

A `lowbatt` module in `freestar-system` (a `Guard` holding the latch, a pure `check`, and a thread that reads the files and calls
`StockClient::call("scope_park")`). Rejected: putting it in `freestar-telemetry` (it would pull a stock client into a metrics crate), and in stackd or
camerad (they run only while imaging, and the battery matters most when nothing else is).

`night_run.py`'s own threshold changes from 20 to 5 to match the owner's choice, and is overridable with `--low-percent`.

## Testing

Host: the Guard's rules (above, at, below, charger, unreadable, retry, re-arm), the file reading against a temporary power-supply tree, the argument parser.
Unit: with `--power-root` pointing at a temporary tree holding a faked low gauge, and stock running, the arm is already parked (so a park is harmless);
this proves the call and the latch without draining the battery.
