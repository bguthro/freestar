# The event system: one place that builds events, and a table that says where every spec event stands

Date: 2026-12-21. Owner request: "a whole event system we're not implementing yet ... a completeness thing", and, on the design, "move them all".

## Intent

The app learns what the scope is doing from events. Today each daemon builds its own events as JSON literals (about 70 `"Event"` literals outside tests, in
`camera`, `imaging`, `front`, `system` and `updater`, and string-built lines in `guider`), and nothing checks the whole list. The spec
(seestar-spec `cb1c987`) has 111 events: 75 in `control`, 33 in `guider`, 3 in `updater`. Our daemons name 46 of the 108 distinct names. Nobody
can say which of the other 62 matter: stock may send them, they may belong to hardware or firmware we do not have, or they may be real gaps.
The 2026-12-21 stock baseline found one real gap by luck (`Setting` on a view stop, built that day) and one that points at missing behavior
(`ScopeTrack` at a view start: stock tells the mount to track, our view daemon does not).

Two things are wanted, and the second follows from the first:

1. **One place builds events.** Every event we send is made by a named function in one crate, and each function's output is checked against the
   spec's schema for that event on the host, with no unit and no live session.
2. **A table of every spec event** with its status and a reason, which a test keeps complete: a spec event with no row fails the build, so a new
   spec revision cannot add a gap unseen.

## Goals

- Each existing emitter moves to the crate, in every daemon, with the unit behaving as before (the same events, in the same order, with the same
  members; key order is not part of the contract, since `camera` already sends them alphabetically).
- A registry (`registry.json`) with one row per spec event: `ours`, `stock`, `not-applicable` or `to-build`, with an owner daemon for `ours` and a
  reason for the rest.
- Host tests: every constructor's output validates against the vendored spec schema; the registry is complete against the vendored catalog; no
  `"Event"` literal is built outside the crate.
- The `to-build` rows become deferred rows (`docs/research/deferred.md`, with the tag for where the work can be done), each with what it needs.

## Non-goals and anti-goals

- **Not** building the `to-build` events in this effort. Several need behavior we lack (`ScopeTrack` needs the mount told to track at a view start;
  `AutoExp`, `BatchStack`, `PlanetStack`, `FindStar` need whole functions). Each is its own design. The table makes the list; it does not close it.
- **Not** a generic event bus, queue or subscription layer. The front's pump (poll each daemon's `poll_events`, hand the lines to every client)
  stays as it is.
- **Not** a change to what the app sees. If a migration changes an event's members or order of emission, that is a bug in the migration.
- Anti-goal: a crate of 111 typed constructors nobody needs. Constructors exist only for events we send (status `ours`).

## Constraints

- Clean room and licensing: the vendored spec is CC0 and is copied, never edited (as `daemons/guider/spec` is); its commit goes in a `REVISION` file.
- The owner's site never appears in a fixture or sample: samples use made-up values.
- Cross-build for `armv7-unknown-linux-gnueabihf`; the crate is a path dependency like `freestar-telemetry`; no new third-party dependency in the
  daemons (the crate uses `serde_json`, already used everywhere).
- Event bodies are never logged (existing rule); the crate does not log.
- `camera` uses `serde_json` without `preserve_order`; the crate must not depend on key order.
- No subagents (CLAUDE.md); American spelling; each daemon README that describes events is updated in the same commit.

## Approaches considered

1. **A coverage table only.** One file, a completeness test, no change to emitters. Cheapest, and it shows the gap, but it checks nothing about the
   shapes we send and leaves about 70 literals as they are.
2. **A shared crate of typed constructors plus the registry (chosen by the owner).** One named function per event shape, output validated against the
   spec's schema, a registry that is the coverage table, a test that bans literals. Touches six daemons, staged one per commit.
3. **Add events piecemeal as features land.** The status quo; it never shows what is missing.

The owner chose 2 and asked that every existing emitter move.

## Design

### The crate: `daemons/events` (`freestar-events`)

- `src/lib.rs`: the shared helpers and the modules below. Constructors return `serde_json::Value` **without** `Timestamp` (the sender adds it, as
  the front's `event_line` and the guider's `protocol::event` do). Members the spec makes required are parameters, so a constructor cannot omit them;
  optional members are parameters only when some call site sets them. Plain types: `&str`, `u64`, `f64`, `bool`, `&[f64]`.
- Modules by spec area, not by daemon: `view` (`View`, `ContinuousExposure`, `Setting`, `RTSP`, ...), `stack` (`Stack`, `DarkLibrary`, `Exposure`,
  `AutoFocus`, `FocuserMove`, `SaveImage`, `DiskSpace`), `goto` (`AutoGoto`, `AutoGotoStep`, `PlateSolve`, `ScopeGoto`, `Target`, `ViewPlan`, `Initialise`),
  `guiding` (the guider's events), `updater` (`Receive`, `Update`, `OtaUpdate`), and `Version`, which the spec puts under `control`, goes with `view`. A constructor is named for the event
  and the case: `view::working(...)`, `view::cancel(...)`. One constructor per distinct shape, not per call site.
- `route`: most imager events carry `"route": ["View"]` or `[]`; a constructor takes it only where call sites differ, otherwise it fixes it.
- `src/bin/event-samples.rs`: prints one JSON line per constructor, `{"fn": "view::working", "event": {...}}`, built from made-up arguments, via
  `samples()`. A Rust test checks that every `pub fn` in the modules appears in `samples()` (by name, from the source text), so a constructor
  cannot ship without a sample.

### The registry: `daemons/events/registry.json`

`{ "<area>/<Event>": {"status": "ours|stock|not-applicable|to-build", "owner": "<daemon>", "reason": "..."} }`, one row per event in the vendored
catalog (`control`, `guider`, `updater`).

- `ours`: some daemon of ours sends it. `owner` names the daemon; at least one constructor exists for it.
- `stock`: stock's imager or guider sends it for something that runs in stock and the front relays it (`WheelMove`, `Station`, `Client`, ...). Reason
  names what runs in stock.
- `not-applicable`: hardware, firmware or a function we will not have (64-bit only, legacy autosave, factory test, a second camera). Reason says which.
- `to-build`: a function or behavior we have not built; reason says what it needs. Each gets a deferred row.

The first classification is made while writing the plan, from the spec cards and the stock baseline, and is reviewed by the owner (one table).

### The vendored spec: `daemons/events/spec/`

Copied from seestar-spec (`cb1c987`): `catalog/control/{events,schemas}`, `catalog/guider/{events,schemas}`, `catalog/updater/events`, `catalog/common`, plus
`LICENSE` and `REVISION`. About 1 MB. A later spec revision is a copy-in, and the completeness test then names the events with no row.

### The tests (all host, in `tools/tests/` as the discovery and guider conformance tests are)

1. **Conformance.** Run `event-samples`, add a `Timestamp`, validate each event against its resolved schema (`specload`-style `$ref` and `allOf`
   resolution, as `tools/validation/spec_shapes.py` does). Wrong type, missing required member or unknown member fails. A constructor whose event has
   no schema in the catalog is listed in an explicit exceptions file with a reason (none is expected).
2. **Completeness.** The registry's keys equal the vendored catalog's event set; each `ours` row has a constructor whose event name matches; each
   other row has a reason; no constructor exists for a non-`ours` event.
3. **No literals.** No file under `daemons/*/src` outside `daemons/events` and test code builds an event: no `"Event"` JSON key literal, and no
   call of the guider's `protocol::event` with a name from outside the crate. During migration the test carries an allowlist of files not yet
   moved; it shrinks to empty.

### Migration (every emitter, one daemon per commit, in this order)

1. `camera` (viewd): `view/control.rs`, `view/state.rs`, `view/manual.rs`. Its events leave as `Value`s already.
2. `imaging` (stackd): `stackd.rs`, `stocktemp.rs`, `bin/stackd.rs`.
3. `front`: `goto.rs`, `events.rs`, `initialize.rs`, `plan.rs`, `session.rs`, `backend.rs`. The front also relays stock's and daemons' events and rebuilds
   a few (the `View` cancel on a stop it answers itself); relayed ones are not built here and stay as they are.
4. `guider`: `guiding.rs` and the bridge's `emit(name, members)`, where members are raw JSON strings. The crate's constructors return a `Value`;
   `protocol::event` gets a sibling that serializes one. The guider already depends on `serde_json` with `preserve_order`.
5. `system` and `updater`: `protocol.rs` in each (about 4 literals).

For each daemon: write the crate's constructors for its events first (with samples and registry rows), then move the call sites; the daemon's
existing tests assert the events (names, members, order) and are the regression check; its `README.md` and the `daemons/README.md` row are updated in
the same commit. After a daemon, **install a release and check on the unit**: `spec_shapes.py control` and `guider`, plus one star view start and
stop (the `View`/`ContinuousExposure`/`Setting` sequence), and, for imaging, a dark start, stop and restart. The owner has given standing permission
to install and test one release at a time.

### Where this meets the existing tools

`tools/validation/spec_shapes.py events` (static key check) stays as a quick look and is superseded by the conformance test for our own events; its
live modes stay (they check the whole path, including the front's relays).

## What is left to the builder

- The exact constructor list and argument types: found by reading each call site; the rule is one function per distinct shape.
- The first registry classification (the table), from the spec cards and `docs/validation/stock-baseline-2026-12-21.md`.
- Names of modules and functions, within the rule above.

## My calls (marked so they can be changed)

- **Not building the `to-build` events here.** The owner said "move them all" about the existing emitters; whether to build the rest was left open,
  and each of those needs its own behavior and design.
- **Python tests, not a Rust schema validator.** There is no JSON-schema crate in the lock files and the repo's conformance tests are Python.
- **Registry keys include the area** (`control/ScopeTrack` and `guider/ScopeTrack` both exist).
- **Key order is not preserved** (the crate builds `Value`s; `camera` is already alphabetical and the app works).
- **Per-shape constructors**, not one builder with free-form members: a builder cannot be checked at every call site, which was the point.

## Risks

- A migration changes an event by accident. Mitigation: each daemon's tests assert its events; the unit check after each daemon; one daemon per commit.
- The guider's string-built lines (`("X", &num(p.0))`) hide number formatting (for example `1` against `1.0`); the migration keeps the formatting the
  spec's schema expects and a test pins each guider event's text.
- Spec events with several producers under one name (`3PPA`, `Alert`) have more than one shape; the constructors cover only the shapes we send.

## Approaches, summary

Chosen: the shared crate with the registry (2). The table-only approach (1) is the first step of it. Piecemeal (3) is rejected: it is how the gap
grew.
