# freestar-guider, plan 3 of 4: the guiding workflow

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (or subagent-driven-development).

**Goal:** `loop`, `find_star`, `guide`, `dither`, `stop_capture`, calibration, paused state, algorithm parameters and the settle state machine, with the events the spec lists.

**Architecture:** Module `guiding` behind a `GuideEngine` trait that the server calls. **Because the stock guider has no real frame input (`guider-frame-source.md`), v1 drives a simulated guide star:** a deterministic model whose position responds to the mount pulses the engine sends. No recorded-frame replay and no image processing. If plan 1's open question (which camera choice runs; how `guide` and `dither` move the real mount) is answered otherwise by a later capture, this plan changes first.

**Spec:** the design doc; `daemons/guider/spec/guider/guiding.md` R26 to R34a; `docs/research/phd2-reuse.md`.

## Global Constraints

- Behaviour and parameters exactly as `guiding.md`: `settle` is `{pixels (arcsec), time, timeout}`, all required (102); `dither` refused unless guiding; reply 0 means accepted, not settled; out-of-range algorithm values answer 322 and persist the R34a substitute.
- PHD2 is BSD-3-Clause: any ported expression keeps its notice (see `phd2-reuse.md`); default is reimplement from behaviour.
- Events: those in `daemons/guider/spec/` for the typical sequence (LoopingExposures, LockPositionSet, StartCalibration, Calibrating, CalibrationComplete, StartGuiding, SettleBegin, Settling, SettleDone, GuideStep, GuidingDithered, GuidingStopped). `MoveByAngle` carries text containing `complete` or `fail`.

## Review Focus

- Every method called in the wrong state (guide before loop, dither when not guiding, find_star while calibrating, stop twice).
- Settle timeout versus settle success: `SettleDone` `Status` 0 only on success.
- The imager's `GuideStarLostTooMuch` handler restarts guiding: the engine must not emit it in a loop.
- Parameters: `aggression` boundaries, `minMove`, the R34a substitutes.

### Task 1: State machine and events (idle, looping, selected, calibrating, guiding, settling, paused)
- [ ] Table-driven tests of legal and illegal transitions and their error codes; implement; commit.
### Task 2: Simulated star and calibration
- [ ] Tests that calibration converges on the simulated mount response and sets `get_calibrated`; `clear_calibration`, `flip_calibration` (207 on failure), auto-load; commit.
### Task 3: Guide algorithms and parameters
- [ ] Hysteresis, lowpass, lowpass2, resist-switch with the names, ranges and substitutes from R34/R34a; defaults read from the stock guider (needs an on-unit read-only `get_algo_param` pass in plan 4); commit.
### Task 4: Dither and settle
- [ ] `dither` amplitude, random and spiral offsets (seeded in tests), settle by pixels/time/timeout; `GuidingDithered`, `SettleDone`; commit.
### Task 5: Wire into the server; replay the imager's guide and dither templates
- [ ] Replay `guide` and `dither` from `guider-imager-requests.md`; end-to-end sequence matches the spec's typical sequence; commit.
