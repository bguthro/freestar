# SDD ledger — plan: docs/superpowers/plans/2026-12-08-guider-daemon-guiding.md
Pre-flight: Task 5 consumes Engine from tasks 1-4 (src/guiding.rs); no conflicts.
Plan 3 executed inline 2026-12-08; tasks written together with their tests (TDD red step not watched separately).
Task 1: complete (commit 6523c60; guiding_tests.rs state machine tests)
Task 2: complete (commit 6523c60; calibration tests)
Task 3: complete (commit 6523c60; algorithm parameter tests)
Task 4: complete (commit 6523c60; dither and settle tests)
Task 5: complete (wiring commit; tests/guiding_e2e.rs plus replay with the engine; crate 96 lib tests, e2e 2, replay 1, blackbox 2, clippy clean)
Ruling: tests and implementation written together, no separate RED run — cost: tests may pass for the wrong reason; mitigated by asserting exact event lists.
Ruling: wrong-state error codes are not in the spec; chose 300 for dither/guide when already guiding, 304 for find_star while calibrating, 316 for guide with no selected star, 318 for guide without a camera, 303 for loop without a camera — cost: clients see different codes than stock.
Ruling: the imager's guide template is [settle, recalibrate] but the spec lists [recalibrate, settle]; the settle object is found by its type — cost: none if both orders occur.
Ruling: guide algorithm control laws (hysteresis, lowpass, lowpass2, resist-switch) are reimplemented approximations; names, ranges and R34a substitutes are exact; defaults are PHD2-like (RA hysteresis 0.1/0.7/0.2, Dec resist-switch 1.0/fast/0.2) not stock values — cost: different tuning than stock until plan 4 reads defaults on the unit.
Ruling: GuideStarLostTooMuch is latched: sent once after 10 losses in 20 frames, re-armed by a good frame — cost: stock may repeat it.
Ruling: the engine's clock is virtual (frame_secs per frame) so settle times are deterministic — cost: real-time settle on the unit needs frame_secs matched to the real exposure.
Ruling: no real pulses are sent to the mount; the sim star moves — the serial form of guide pulses is unobserved — cost: guiding does not move the mount.
Final review: deferred — no subagent authorized in this session; a fresh-context review of plans 2 and 3 is still owed.
