# SDD ledger — plan: docs/superpowers/plans/2026-12-08-guider-daemon-on-unit.md
Pre-flight: no shared interfaces beyond the crate's binary name freestar-guider and its config path.
Task 1: complete (unit, stub, stock-world.sh bind and ttyS3 exclusion; tools/tests/test_guider_unit_wiring.py 11 passed with test_stock_world.py)
Task 2: complete in the tree (build.sh builds and installs the crate; the armv7 cross build was run in freestar-os-build: 527488 bytes, offline, locked). Not run: os/build.sh whole-image build, freestar-release build/verify (they produce a release; see Task 3 stop).
Ruling: the go-home flag (-H) is not passed or implemented — what -H does in the stock guider was never established — cost: a stock boot's first-start behaviour (possibly a move to the horizon) is not reproduced.
Ruling: the stub is bound only when ZWO's file exists in the world (it is on p5, always present); if absent a warning is printed and nothing is bound — cost: none (the watchdog cannot start a missing binary).
Task 3 and 4: not started — they need a release image, an upload to the unit and a reboot into Freestar with the owner present; asked the owner before doing any of it.
