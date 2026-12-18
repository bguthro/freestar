# Freestar telemetry

Metrics from `freestar-stackd`, `freestar-camerad` and `freestar-system` (the battery), and traces from `freestar-stackd`, for a Prometheus, Tempo and Grafana you run. Design:
[`../superpowers/specs/2026-12-12-telemetry-design.md`](../superpowers/specs/2026-12-12-telemetry-design.md).

1. One port serves everything. On the unit, put one line in `/home/pi/freestar/system.env` (it survives updates) and restart the service:
   `FREESTAR_SYSTEM_ARGS=--metrics 0.0.0.0:9479`, then `sudo systemctl restart --no-block freestar-system`. The daemon serves the battery and charger itself, even while the stock imager is
   down, and adds the series of the imaging daemons it can reach on loopback. Start them with `sudo systemctl start freestar-stackd`: the units pass `--metrics 127.0.0.1:9477` and `--metrics 127.0.0.1:9478`, are not enabled at boot, and take the camera from the stock imager (`sudo systemctl start freestar-stock-world` gives it back; for traces, put `FREESTAR_STACKD_ARGS=--otlp http://HOST:4318` in `/home/pi/freestar/stackd.env`);
   they are not reachable from the LAN. A daemon that is not running is simply absent from that scrape. Without `--metrics` nothing opens a port.
   Every series carries a `daemon` label (`system`, `stackd`, `camerad`), so the same name from two daemons does not clash. `--source NAME=127.0.0.1:PORT` (repeatable) replaces the two default sources.
   **Low-battery park (opt-in, off by default).** Add `--park-below 5` to the same line (`FREESTAR_SYSTEM_ARGS=--metrics 0.0.0.0:9479 --park-below 5`): when the
   kernel gauge is at or below that percentage (1 to 50) and the charger is not online, `freestar-system` sends stock's `scope_park` once per low episode
   (retried every 10 s if stock does not accept it; ends when the charger comes online or the gauge is 5 points above the limit). It works without `--metrics`.
   It parks only: stock powers the scope off itself at its low-voltage cut. An unreadable gauge never parks. This is a move with nobody watching, which is why
   it is off until you set it. `night_run.py` uses the same limit, 5 percent (`--low-percent N` changes it).
2. Add the job in [`prometheus-scrape.yml`](prometheus-scrape.yml) to your `prometheus.yml` (replace `UNIT_ADDRESS`) and reload Prometheus.
3. Import [`freestar-dashboard.json`](freestar-dashboard.json) in Grafana and pick your Prometheus datasource.

The port answers `GET /metrics` only and have no authentication: bind them on your LAN, not wider. Labels come from fixed sets; there is
no target name, coordinate or file name in any metric. `freestar-camerad` counts the frames of its stream, not one-shot captures.
## Traces

Give `freestar-stackd` `--otlp http://HOST:4318` (a Tempo or other OTLP/HTTP collector; plain `http://host:port` only) and it exports a trace per
frame: `frame` with children `capture` and `stack`, and `solve` under `stack`; a dark run is a `dark_run` trace with a `capture` child per frame.
A camera failure puts an error status on `capture`. Attributes are `exposure_ms`, `result`, `reason` and `frames`, from fixed sets: no target
name, file name, coordinate or pose. Spans are sent in the background in batches; an unreachable collector costs nothing but the dropped spans.

[`tempo.yaml`](tempo.yaml) is the Tempo config the traces were proven against (single binary, local storage, OTLP on 4317 and 4318, 14 days). Its
`local-blocks` metrics generator, with `filter_server_spans: false` (Freestar's spans are internal, not server, spans), is what makes TraceQL metrics and
Grafana's Traces Drilldown Rate, Errors and Duration views show data; without it they are empty. It counts only spans received after it was on.
The dashboard's four trace panels (frames per second, p95 frame duration, slowest frames, camera failures) read Tempo through the `Tempo` datasource variable.

Not yet: logs, the focus gauge, spans for `freestar-camerad` (see `docs/research/deferred.md`, "Telemetry beyond metrics").

| Metric | Type | Labels | From |
|---|---|---|---|
| `freestar_stack_frames_total` | counter | `result` (`stacked`, `dropped`), `reason` (`not_grbg`, `size_mismatch`, `no_match`, `no_tile`, `no_hint`, `too_few_stars`, `timeout`, `bad_fits`, `tile_load_failed`, `too_few_matches`, `improbable`, `mirrored`, `other`; empty when stacked) | stackd |
| `freestar_frame_seconds` | histogram | `stage` (`capture`, `solve`, `stack`) | stackd |
| `freestar_stack_frames` | gauge | | stackd |
| `freestar_stack_failed_total` | counter | | stackd |
| `freestar_dark_runs_total` | counter | `result` (`ok`, `stopped`, `failed`) | stackd |
| `freestar_subframes_unsaved_total` | counter | `reason` (`no_room`, `write_failed`) | stackd |
| `freestar_camera_frames_total` | counter | `result` (`ok`, `failed`) | camerad |
| `freestar_camera_capture_seconds` | histogram | | camerad |
| `freestar_soc_temperature_celsius` | gauge | | stackd, camerad |
| `freestar_sensor_temperature_celsius` | gauge | | stackd. The IMU's reading, as stock takes the sensor temperature (the SoC runs about 15 C higher). Absent while the stock imager runs: reading it switches the IIO buffer off for a moment, so only the Freestar imaging daemons do it, and never as a stand-in. |
| `freestar_battery_percent` | gauge | | system (kernel `battery/capacity`) |
| `freestar_battery_volts` | gauge | | system (kernel `battery/voltage_now`) |
| `freestar_charger_online` | gauge | | system (kernel `bq25890-charger/online`, 1 or 0) |
| `freestar_charger_temperature_celsius` | gauge | | system (kernel `bq25890-charger/temp`, from release 0.3.1-319; whole degrees) |

The system gauges are read every 10 s from the kernel's own files, not from the stock imager. A file that cannot be read shows as `NaN`, never as the last value; a file that has never been readable has no series.
