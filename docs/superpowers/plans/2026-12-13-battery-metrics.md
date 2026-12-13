# Battery metrics implementation plan

> Execute inline (superpowers:executing-plans). Spec: [`../specs/2026-12-13-battery-metrics-design.md`](../specs/2026-12-13-battery-metrics-design.md)

- [ ] Task 1: `daemons/telemetry/src/power.rs`. Tests first (they fail on a stub): all four series from a fixture directory; temperature absent until readable;
  a value that stops being readable becomes `NaN`; an unparsable value is treated as unreadable. Then the code. `cargo test` and `cargo clippy --all-targets -- -D warnings`.
- [ ] Task 2: `freestar-system --metrics ADDR` and the refresh thread; a test that the argument is parsed (the daemon's own style). Build for the unit.
- [ ] Task 3: README table and port 9479, `prometheus-scrape.yml`, dashboard panels; extend `tools/tests/test_telemetry_wiring.py` (the emitted-metrics sources
  include `power.rs`; the scrape job has three ports). `uv run pytest` in `tools/`.
- [ ] Task 4: a release, install, enable on the unit with a systemd drop-in, and read the four values from the unit, next to the kernel files. Record in
  `docs/validation/power-status-on-unit.md`, update STATUS and `deferred.md`.
