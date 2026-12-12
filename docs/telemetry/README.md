# Freestar telemetry

Metrics from `freestar-stackd` and `freestar-camerad`, and traces from `freestar-stackd`, for a Prometheus, Tempo and Grafana you run. Design:
[`../superpowers/specs/2026-12-12-telemetry-design.md`](../superpowers/specs/2026-12-12-telemetry-design.md).

1. Start the daemons with `--metrics 0.0.0.0:9477` (stackd) and `--metrics 0.0.0.0:9478` (camerad). Without the flag they open no port.
2. Add the job in [`prometheus-scrape.yml`](prometheus-scrape.yml) to your `prometheus.yml` (replace `UNIT_ADDRESS`) and reload Prometheus.
3. Import [`freestar-dashboard.json`](freestar-dashboard.json) in Grafana and pick your Prometheus datasource.

The ports answer `GET /metrics` only and have no authentication: bind them on your LAN, not wider. Labels come from fixed sets; there is
no target name, coordinate or file name in any metric. `freestar-camerad` counts the frames of its stream, not one-shot captures.
## Traces

Give `freestar-stackd` `--otlp http://HOST:4318` (a Tempo or other OTLP/HTTP collector; plain `http://host:port` only) and it exports a trace per
frame: `frame` with children `capture` and `stack`, and `solve` under `stack`; a dark run is a `dark_run` trace with a `capture` child per frame.
A camera failure puts an error status on `capture`. Attributes are `exposure_ms`, `result`, `reason` and `frames`, from fixed sets: no target
name, file name, coordinate or pose. Spans are sent in the background in batches; an unreachable collector costs nothing but the dropped spans.

Not yet: logs, the focus gauge, spans for `freestar-camerad` (see `docs/research/deferred.md`, "Telemetry beyond metrics").

| Metric | Type | Labels | From |
|---|---|---|---|
| `freestar_stack_frames_total` | counter | `result` (`stacked`, `dropped`), `reason` (`not_grbg`, `size_mismatch`, `no_match`, `other`; empty when stacked) | stackd |
| `freestar_frame_seconds` | histogram | `stage` (`capture`, `solve`, `stack`) | stackd |
| `freestar_stack_frames` | gauge | | stackd |
| `freestar_stack_failed_total` | counter | | stackd |
| `freestar_dark_runs_total` | counter | `result` (`ok`, `stopped`, `failed`) | stackd |
| `freestar_camera_frames_total` | counter | `result` (`ok`, `failed`) | camerad |
| `freestar_camera_capture_seconds` | histogram | | camerad |
| `freestar_soc_temperature_celsius` | gauge | | stackd, camerad |
