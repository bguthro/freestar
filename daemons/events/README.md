# freestar-events

A library, not a daemon. One constructor per event shape our daemons send, so every event comes from one place and is checked against the
spec on the host. Design: `docs/superpowers/specs/2026-12-21-event-system-design.md`.

- `src/<area>.rs`: constructors (`view`, `stack`, `goto`, `guiding`, `polar`, `updater`, `system`). Each returns a `serde_json::Value` **without**
  `Timestamp`; the sender adds it. One constructor per distinct shape (same members), not per call site. Members the spec requires are
  parameters.
- `samples()` (`src/lib.rs`): one made-up event per constructor, named `module::function`. A unit test fails if a `pub fn` has no sample.
  `cargo run --bin event-samples` prints them as JSON lines.
- `registry.json`: one row per event in the vendored catalog, keyed `<area>/<Event>`: `ours` (with `owner`), `stock` (stock sends it, the
  front relays it), `not-applicable`, or `to-build` (each with a `reason`, and a deferred row in `docs/research/deferred.md`).
- `exceptions.json` (optional): `fields` lists members of ours that the spec does not have (`{"<area>/<Event>": ["<member>"]}`), which
  the conformance test then allows; `no_constructor` lists an `ours` row that has none. There is no such file today: nothing needs it.
- `spec/`: a copy of the seestar-spec event cards and schemas (CC0), never edited; `spec/REVISION` says which commit. To take a newer
  revision, copy the same paths again; `tools/tests/test_events_crate.py` then names every event with no registry row.

Tests (`cd tools && uv run pytest tests/test_events_crate.py`): the registry equals the vendored catalog; every sample validates against its
schema; samples build only `ours` rows; no daemon builds an event with a literal name outside the crate (the scan covers a file's
production code, up to its first `#[cfg(test)] mod`).

To add an event: add the constructor and its sample, make sure its registry row is `ours` with the owner (a daemon name, or a list when several build it), run the Python tests.
