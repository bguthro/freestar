# Telemetry on the unit (2026-12-12)

Release 0.3.1-300-gf72c8d5, installed and confirmed. Plan: `docs/superpowers/plans/2026-12-12-telemetry.md` (Tasks 5 and 6).

## Run

Stock stopped, wheel closed. `freestar-camerad --metrics 0.0.0.0:9478` and `freestar-stackd --metrics 0.0.0.0:9477 --otlp http://<NAS>:4318`,
then a stack at 2 s exposures with identity registration, 57 s, 25 frames stacked. Stock restored and the wheel reopened afterwards.

## What was seen

- **Ports, from the Mac.** `GET /metrics` on both ports gave the metric set of the spec. After 12 frames: `freestar_stack_frames_total{result="stacked"}` 12,
  `freestar_frame_seconds_count` 13 for capture and 12 for solve and stack, `freestar_stack_frames` 12, `freestar_camera_frames_total{result="ok"}` 14,
  `freestar_soc_temperature_celsius` 40. No target name and no `SITE` string anywhere in the output.
- **Prometheus.** The owner's Prometheus (job `freestar`) reported `up` 1 for both targets.
- **Tempo.** The owner's Tempo held the frame traces from the unit (service `freestar-stackd`): `frame` with children `capture` and `stack`,
  attributes `exposure_ms`, `frames`, `result`. One trace opened in full had the parent links as designed.

## Notes

- A capture span is short (about 36 ms) in a steady stream, because the sensor exposes the next frame while the last one is stacked; a `stack`
  span of about 1.6 s of the 2 s cadence is the real per-frame cost with identity registration (no solve).
- A trace can read `<root span not yet received>` for a moment: a batch that ends before the root span ends splits a trace across two sends, and the
  rest arrives in the next batch.
- In identity mode no solver runs, and the solve histogram still counts a 0 s observation per frame (review minor, in `deferred.md`).
- Not done: a dark run and a camera failure under the exporter on the unit (host-tested only); the dashboard panels were not inspected with this run's data.
