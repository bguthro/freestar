# Single metrics port implementation plan

> Execute inline. Spec: [`../specs/2026-12-13-single-metrics-port-design.md`](../specs/2026-12-13-single-metrics-port-design.md)

- [ ] Task 1: `daemons/telemetry/src/aggregate.rs`, tests first. `merge(parts: &[(&str, String)]) -> String` (one HELP and TYPE per name; `daemon` label first;
  unlabelled and histogram samples); `fetch(addr, timeout) -> Option<String>` (a real loopback server in the test; a closed port returns None quickly; a server that
  never answers returns None within the limit). `serve_aggregated`: scrapes own registry plus sources.
- [ ] Task 2: `freestar-system --source NAME=ADDR`, defaults, loopback-only check; black-box test: two fake sources, one dead source, own battery gauge; update the earlier
  black-box test for the new `daemon` label.
- [ ] Task 3: README, scrape job (one target), wiring test (`targets == ["UNIT_ADDRESS:9479"]`), the on-unit recipes that say `--metrics 0.0.0.0:9477`.
- [ ] Task 4: release, install, drop-ins on the unit; run stackd and camerad on loopback and see all three daemons' series on 9479; check Prometheus once its job lists only 9479.
