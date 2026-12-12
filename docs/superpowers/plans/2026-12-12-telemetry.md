# Telemetry Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `freestar-stackd` and `freestar-camerad` serve Prometheus metrics on request, and the owner's Grafana shows per-frame timing, drops, failures and focus quality.

**Architecture:** A std-only shared crate `freestar-telemetry` (atomic counters, gauges, histograms, a text renderer, a blocking HTTP server on its own thread). Each daemon takes `--metrics ADDR` and, if given, instruments its own paths. The owner's Prometheus scrapes it; one dashboard JSON is committed.

**Tech Stack:** Rust (std only for the new crate), Prometheus text exposition 0.0.4, Grafana dashboard JSON, Python wiring test.

**Spec:** `docs/superpowers/specs/2026-12-12-telemetry-design.md`

## Global Constraints

- Off unless `--metrics ADDR` is given. A bind failure prints one line to stderr and the daemon carries on.
- The new crate has no dependencies beyond `std`. Release profile as the other crates (`opt-level = "s"`, `lto`, `panic = "abort"`, `strip`).
- Metric names start `freestar_`; units in the name; counters end `_total`.
- Label values come from fixed sets. Never a target name, coordinate, file name, request or reply body.
- Serving `GET /metrics` must never block or slow capture, solve or stack: recording takes no lock held across I/O.
- Commit and push to `main`; trailers as in `CLAUDE.md`. Update `docs/STATUS.md` in the commit that finishes a task's stage.
- Anything not built goes in `docs/research/deferred.md`.

## Review Focus

- A client that connects and sends nothing, sends a huge request, or never reads must not stall the server or the daemon (Task 1 test).
- The metrics port already in use must not stop the daemon (Task 2 test).
- An unknown drop reason from the solver must not create a new label value (Task 2 test: it lands in `other`).
- Two scrapes during a stack must not change the stack's output or lose frames (Task 2 test).
- A daemon started without `--metrics` opens no listening socket (Task 2 test).

---

### Task 1: The `freestar-telemetry` crate

**Files:**
- Create: `daemons/telemetry/Cargo.toml`, `daemons/telemetry/rust-toolchain.toml` (copy the pin from `daemons/sdnotify` or the nearest crate), `daemons/telemetry/src/lib.rs`, `daemons/telemetry/src/render.rs`, `daemons/telemetry/src/serve.rs`, `daemons/telemetry/tests/serve.rs`, `daemons/telemetry/README.md`
- Modify: `daemons/README.md` (add the crate to the table)

**Interfaces:**
- Produces:
  - `Registry::new() -> Arc<Registry>`
  - `Registry::counter(&self, name: &'static str, help: &'static str, labels: &[(&'static str, &str)]) -> Counter`
  - `Registry::gauge(...) -> Gauge`, same arguments
  - `Registry::histogram(&self, name, help, labels, bounds: &'static [f64]) -> Histogram`
  - `Counter::inc(&self)`, `Counter::add(&self, n: u64)`; `Gauge::set(&self, v: f64)`; `Histogram::observe(&self, v: f64)`
  - `Registry::render(&self) -> String`
  - `serve(registry: Arc<Registry>, addr: &str) -> std::io::Result<std::net::SocketAddr>` (binds, spawns the thread, returns the bound address)
  - `serve_or_warn(registry: Arc<Registry>, addr: Option<&str>, who: &str)` (the binaries' call: does nothing for `None`, prints `"{who}: metrics on {addr}"` or the bind error to stderr)
- Handles are cheap to clone and use atomics; asking for the same name and labels twice returns a handle to the same series.

- [ ] **Step 1: Write the failing tests** in `src/render.rs` (unit) and `tests/serve.rs`:
  - `render_is_prometheus_text`: a counter with `result="stacked"` incremented 3 times, a gauge set to 2.5, and a histogram with bounds `[0.1, 1.0]` observing 0.05 and 0.5 and 5.0, render exactly (`# HELP`, `# TYPE`, `name{labels} value`, cumulative `_bucket{le="0.1"} 1`, `le="1"` 2, `le="+Inf"` 3, `_sum`, `_count`). Label values containing `"`, `\` or a newline are escaped.
  - `the_same_name_and_labels_share_one_series`.
  - `serve_answers_get_metrics_only`: `GET /metrics` returns 200, `Content-Type: text/plain; version=0.0.4`, the rendered body; `GET /` returns 404; `POST /metrics` returns 405.
  - `a_silent_client_a_huge_request_and_a_client_that_never_reads_do_not_stall_the_server`: open a connection that sends nothing, one that sends 1 MiB of header, and one that sends a valid request and never reads a large body; a fourth normal scrape still answers within 2 s.
- [ ] **Step 2: Run** `cd daemons/telemetry && cargo test` — Expected: FAIL (crate does not exist / types undefined).
- [ ] **Step 3: Implement** the types above. `serve` accepts connections on one thread and handles each on a short-lived thread, or inline with a 1 s read timeout and 1 s write timeout; read at most 4 KiB of request; close after one response. Counters and histogram buckets are `AtomicU64`; a gauge stores `f64::to_bits` in an `AtomicU64`; the histogram sum is kept the same way with a compare-and-swap loop. The registry's series list is behind a `Mutex` used only at registration and render.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings` — Expected: all pass, clean.
- [ ] **Step 5: Commit** `feat(telemetry): a std-only metrics crate with a Prometheus text endpoint`.

### Task 2: Instrument `freestar-stackd`

**Files:**
- Modify: `daemons/imaging/Cargo.toml` (path dependency on `../telemetry`), `daemons/imaging/src/stackd.rs`, `daemons/imaging/src/bin/stackd.rs`
- Test: `daemons/imaging/tests/stackd.rs`

**Interfaces:**
- Consumes: Task 1's `Registry`, `Counter`, `Gauge`, `Histogram`, `serve_or_warn`.
- Produces: `StackService::with_metrics(self, registry: Arc<Registry>) -> Self`; the metrics `freestar_stack_frames_total{result,reason}`, `freestar_frame_seconds{stage}`, `freestar_stack_frames`, `freestar_stack_failed_total`, `freestar_dark_runs_total{result}`, `freestar_soc_temperature_celsius` as in the spec table; the flag `--metrics ADDR` on `freestar-stackd`.
- Drop reasons: `not_grbg`, `size_mismatch`, `no_match` (the solver's), and `other` for anything else. A function `reason_label(&str) -> &'static str` does the mapping.

- [ ] **Step 1: Write the failing tests** in `tests/stackd.rs`, using a `Registry` passed through `with_metrics` and reading `registry.render()`:
  - `a_stack_records_frames_and_timings`: after 3 stacked frames the output contains `freestar_stack_frames_total{result="stacked",reason=""} 3`, a `freestar_frame_seconds_count{stage="stack"}` of at least 3, and `freestar_stack_frames 3`.
  - `a_dropped_frame_is_counted_with_a_fixed_reason`: an unsolved frame counts under `reason="no_match"`; a solver reason the code does not know counts under `reason="other"`.
  - `a_failed_camera_counts_a_failure`: the dying-camera test from the existing suite also shows `freestar_stack_failed_total 1`.
  - `scraping_while_stacking_changes_nothing`: run the grow test with a loop calling `render()` and a real `serve` scraped twenty times; the stack has the same frame count and file as without scraping.
  - A unit test for `reason_label`.
- [ ] **Step 2: Run** `cd daemons/imaging && cargo test --test stackd` — Expected: FAIL (`with_metrics` undefined).
- [ ] **Step 3: Implement** the instrumentation in the worker loop (time capture, solve and stack around the existing calls; no extra allocation per frame beyond the timers) and the `--metrics` flag in `src/bin/stackd.rs` (call `serve_or_warn`). Read `/sys/class/thermal/thermal_zone0/temp` at most once per scrape-interval-independent 10 s, from the worker, not from the scrape thread. The focus gauge is set where `focus::measure` is called, if it is wired in; otherwise leave it registered and unset and say so in the README.
- [ ] **Step 4: Bin tests** in `src/bin/stackd.rs` (unit): `no_flag_means_no_listener` (parse arguments without `--metrics`, assert `serve_or_warn` was not asked to bind) and `a_port_in_use_does_not_stop_the_daemon` (occupy a port, call `serve_or_warn` on it, assert it returns).
- [ ] **Step 5: Run** `cargo test && cargo clippy --all-targets -- -D warnings` — Expected: all pass, clean.
- [ ] **Step 6: Commit** `feat(imaging): freestar-stackd serves frame, drop and failure metrics with --metrics`.

### Task 3: Instrument `freestar-camerad`

**Files:**
- Modify: `daemons/camera/Cargo.toml`, `daemons/camera/src/service.rs` (or wherever frames are served), `daemons/camera/src/bin/camerad.rs` (the binary that takes `--socket`)
- Test: `daemons/camera/tests/` (the existing service test file)

**Interfaces:**
- Consumes: Task 1's crate.
- Produces: `freestar_camera_frames_total{result="ok"|"failed"}`, `freestar_camera_capture_seconds`, `freestar_soc_temperature_celsius`; the flag `--metrics ADDR` on `freestar-camerad`; a service constructor option that takes `Option<Arc<Registry>>`.

- [ ] **Step 1: Write the failing tests**: `frames_and_failures_are_counted` (a fake device that gives 3 frames then fails: `ok` 3, `failed` 1) and `no_registry_means_no_overhead_path` (the service works with `None`).
- [ ] **Step 2: Run** `cd daemons/camera && cargo test` — Expected: FAIL.
- [ ] **Step 3: Implement** the counters around `Device::next_frame` and the flag in the binary.
- [ ] **Step 4: Run** `cargo test && cargo clippy --all-targets -- -D warnings` — Expected: pass, clean.
- [ ] **Step 5: Commit** `feat(camera): freestar-camerad serves frame and failure metrics with --metrics`.

### Task 4: Dashboard and scrape config

**Files:**
- Create: `docs/telemetry/README.md`, `docs/telemetry/freestar-dashboard.json`, `docs/telemetry/prometheus-scrape.yml`
- Test: `tools/tests/test_telemetry_wiring.py`

**Interfaces:**
- Consumes: the metric names from Tasks 2 and 3.

- [ ] **Step 1: Write the failing test** `test_telemetry_wiring.py`: the dashboard JSON parses; every `freestar_*` metric name in its panel queries appears as a string literal in `daemons/imaging/src/stackd.rs` or `daemons/camera/src/` (a dashboard that queries a metric nobody emits fails); the scrape file parses as YAML and its job is named `freestar`; neither file contains a coordinate-like number pair or the words `SITELAT` or `SITELONG`.
- [ ] **Step 2: Run** `uv run pytest tools/tests/test_telemetry_wiring.py` — Expected: FAIL (files missing).
- [ ] **Step 3: Write** the dashboard: frame time by stage (p50 and p95 of `freestar_frame_seconds`), frames per minute stacked and dropped by reason, camera failures, stack frame count, focus HFD, SoC temperature. Template variable for the Prometheus datasource. The scrape file is a `scrape_configs` job with a placeholder target `UNIT_ADDRESS:9477` and `UNIT_ADDRESS:9478`. The README tells the owner to add the job to their `prometheus.yml` and to import the dashboard, and states that the port is read-only and unauthenticated.
- [ ] **Step 4: Run** the test — Expected: PASS.
- [ ] **Step 5: Commit** `docs(telemetry): dashboard, scrape job and wiring test`.

### Task 5: Release, scrape and prove it

Needs the owner for the Prometheus and Grafana changes (both are the owner's systems).

- [ ] **Step 1:** Build, package, verify and install a release from a clean tree (`CLAUDE.md`, "Workflow"). Expected: `freestar status` shows `CONFIRMED <ver>`.
- [ ] **Step 2:** On the unit with stock stopped and the wheel closed, start `freestar-camerad --metrics 0.0.0.0:9478` and `freestar-stackd --metrics 0.0.0.0:9477`, run a 2 s-exposure stack for 30 s, and `curl` both ports from the Mac. Expected: the metrics from Tasks 2 and 3, `freestar_stack_frames_total{result="stacked",...}` of about 14, no label with a target name. Restore stock afterwards.
- [ ] **Step 3: Ask the owner** to add the scrape job and, if they approve, to let Claude import the dashboard through the Grafana API. Do neither without that approval.
- [ ] **Step 4:** After a scrape, `query_prometheus` for `freestar_stack_frames_total` and `rate(freestar_frame_seconds_count[1m])`. Expected: series present.
- [ ] **Step 5:** Record the run in `docs/validation/telemetry-on-unit.md`, update `docs/STATUS.md`, commit.

### Deferred (already in `docs/research/deferred.md`, row "Telemetry beyond metrics")

- **Traces:** no Tempo datasource; per-stage histograms answer the timing question. Revisit if the owner adds one.
- **Logs:** journald to the owner's working VictoriaLogs needs a forwarder on the unit or a host that reads the journal; a separate decision. The other VictoriaLogs datasource points at `localhost:9428` and is refused, which the owner may want to fix.
- **IMU sensor temperature as a metric:** waits on whoever owns the IMU buffer (`deferred.md`, dark library row).
- **Guider, front and updater metrics; TLS and authentication on the port;** a `freestar-telemetry.service` config file for the daemons that run as services.
