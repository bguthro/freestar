# Telemetry design

**Date:** 2026-12-12. **Status:** proposed; the owner has asked for a plan, not yet approved building.

## Intent

Let the owner watch Freestar's daemons from their own Grafana: how long each frame takes to capture, solve and stack, how often frames
are dropped and why, whether the camera failed, auto-focus sweep quality, and the SoC temperature. Two uses: proving things on clear
nights without Claude watching a terminal, and seeing performance change between releases.

## What the owner's Grafana has (inspected read-only, 2026-12-12)

- Prometheus at `http://prometheus:9090` (a container-style host name). It scrapes three jobs: `homeassistant`, `pihole`, `unpoller`. It does
  not scrape itself. Whether it accepts remote-write or OTLP is not visible from Grafana, so the design assumes neither.
- Logs: two VictoriaLogs datasources. One is healthy; the other points at `localhost:9428` and is refused.
- No Tempo or Loki datasource, so there is nowhere to send traces.
- The Grafana service account can read and, if the owner approves, write dashboards. Nothing was changed.

## Goals

- Metrics in Prometheus text format on a small HTTP port, scraped by the owner's Prometheus (pull). The owner adds one scrape job.
- Off unless asked for: a daemon serves metrics only when started with `--metrics ADDR`.
- Per-frame timing and outcome for the imaging path (camera, solve, stack); camera failures; focus sweeps.
- One committed dashboard the owner can import.

## Non-goals and anti-goals

- No OpenTelemetry SDK. Heavy for an armv7 unit that is also imaging.
- Traces only for `freestar-stackd` (added 2026-12-12 once the owner ran Tempo): one trace per frame, not per stack session, because Tempo
  drops spans past 5 MB a trace. A small exporter in the shared crate sends OTLP/HTTP JSON; no OpenTelemetry crates.
- No log shipping now (see deferred). Logs stay in journald.
- **Anti-goals:** the observing site, request or reply bodies, and target names never appear in a metric or a label. Labels are from fixed
  sets. A metrics port that blocks or slows a frame, or whose failure to bind stops a daemon, is a failure even if it "works".

## Approaches

1. **Pull, std-only crate (chosen).** A shared `freestar-telemetry` crate: counters, gauges, histograms, a text renderer and a blocking
   HTTP server on its own thread. Matches the daemons' conventions (blocking sockets, few dependencies, a shared crate like `sdnotify`).
   Costs the owner one scrape job.
2. **Push OTLP/remote-write.** No scrape job, but needs a receiver the owner may not have enabled, and an HTTP client plus protobuf or
   snappy in each daemon. Rejected: more code, more dependencies, and an outbound connection to approve.
3. **Full OpenTelemetry crates.** Rejected: binary size and dependency weight for no backend that can use traces.

## Design

- Crate `daemons/telemetry` (`freestar-telemetry`, std only). `Registry` holds metrics behind `Arc`; metrics use atomics so the hot path
  takes no lock. `Registry::render() -> String` is Prometheus text exposition 0.0.4. `serve(registry, addr) -> io::Result<()>` runs a
  thread answering `GET /metrics` only, one short request per connection, with read and write timeouts, and a size limit on the request.
- Metric names are prefixed `freestar_`, base units in the name (`_seconds`, `_celsius`), counters end `_total`.
- A bind failure is logged to stderr and the daemon carries on without metrics.
- The port is read-only and unauthenticated, bound to the address the owner passes. The owner's LAN is trusted; the doc says so.

## Metrics (first set)

| Metric | Type | Labels (fixed sets) | Daemon |
|---|---|---|---|
| `freestar_stack_frames_total` | counter | `result` = `stacked`, `dropped`; `reason` = `not_grbg`, `size_mismatch`, `no_match`, `no_tile`, `no_hint`, `too_few_stars`, `timeout`, `bad_fits`, `tile_load_failed`, `too_few_matches`, `improbable`, `mirrored`, `other` (the solver's own reasons that are not listed) | stackd |
| `freestar_frame_seconds` | histogram | `stage` = `capture`, `solve`, `stack` | stackd |
| `freestar_stack_frames` | gauge | none (frames in the current stack) | stackd |
| `freestar_stack_failed_total` | counter | none | stackd |
| `freestar_dark_runs_total` | counter | `result` = `ok`, `stopped`, `failed` | stackd |
| `freestar_camera_frames_total` | counter | `result` = `ok`, `failed` | camerad |
| `freestar_camera_capture_seconds` | histogram | none | camerad |
| `freestar_soc_temperature_celsius` | gauge | none | stackd, camerad |
| `freestar_front_replies_total` | counter | `method` (named by the classification or the stack routes, else `other`), `code` | front |
| `freestar_front_clients` | gauge | none | front |
| `freestar_front_refused_total` | counter | none | front |
| `freestar_guider_requests_total` | counter | `method` (the span list, else `other`), `code` | guider |

The front and guider rows were added 2027-01-02 (D40): the front counts where every line to a client passes, so the relay is unchanged;
the guider (9480) and the front (9481) are collected through `freestar-system`'s one port. Left out: updater metrics (the journal has
each install), front traces (a change to the relay with no latency question to answer), and authentication on the metrics port.

`freestar_focus_hfd_pixels` (last median HFD) is left out until auto-focus is wired into `freestar-stackd`; a gauge that always reads 0 would mislead.

## Left to the builder

Histogram bucket bounds (pick to cover 0.05 s to 30 s). Dashboard layout. Port number (suggest 9477 for stackd, 9478 for camerad).
