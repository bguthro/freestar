# freestar-telemetry

Counters, gauges and histograms with a Prometheus text endpoint, shared by Freestar's daemons (std only). Design:
`docs/superpowers/specs/2026-12-12-telemetry-design.md`.

```rust
let registry = freestar_telemetry::Registry::new();
let frames = registry.counter("freestar_stack_frames_total", "Frames offered to the stack.", &[("result", "stacked")]);
frames.inc();
freestar_telemetry::serve_or_warn(registry.clone(), Some("127.0.0.1:9477"), "freestar-stackd"); // None: no listener
```

- `aggregate::serve_aggregated_or_warn` serves one registry plus the `/metrics` of other daemons on loopback (500 ms each, a dead one is left out), adding a `daemon` label to every sample. `freestar-system` uses it so the unit has one scrape port.
- `GET /metrics` only (404 for other paths, 405 for other methods). Read-only and unauthenticated: bind it on the owner's LAN, not wider.
- Each client has 1 s read and write timeouts, 4 KiB of request, and at most 16 are served at once. A bind failure prints one line and
  the daemon carries on.
- Label values come from fixed sets. Never put a target name, coordinate, file name or message body in a label.
