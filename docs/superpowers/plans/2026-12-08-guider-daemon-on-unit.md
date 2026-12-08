# freestar-guider, plan 4 of 4: image, wiring, and the on-unit plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (or subagent-driven-development).

**Goal:** `freestar-guider` ships in the Freestar image, replaces the stock guider under a Freestar boot, and is proved on the unit with the owner present.

**Architecture:** Option B from `docs/validation/guider-stock-world-without-guider.md`: a host systemd unit `freestar-guider.service` (`Type=notify`, `Before=freestar-stock-world.service`) plus a stub bind-mounted over `$W/home/pi/ASIAIR/bin/zwoair_guider` that keeps `pgrep zwoair_guider` true and does nothing else.

**Spec:** the design doc; the stock-world document; `docs/research/stock-host-contract.md`.

## Global Constraints

- Under a Freestar boot only; stock never runs Freestar. No reboot without announcing it; owner present for every on-unit step.
- No ZWO file edited: the stub is a bind mount in `stock-world.sh`; the unit file lives in `os/overlay/etc/systemd/system/`.
- The first start of a boot may pass the go-home flag once (marker in `/run`); restarts do not.
- Release flow: `os/build.sh`, `freestar-release build/verify`, `freestar-upload`; the package version comes from git.

## Review Focus

- The stub's process name: `comm` must equal `zwoair_guider` or the watchdog starts the real guider every 2 s.
- Order and restart: the stock imager starting before `freestar-guider` listens (it retries; check the first connect).
- The stock world's `/dev` copy must not hand it `/dev/ttyS3` (the daemon owns it).
- A crash loop of `freestar-guider` flooding the journal.

### Task 1: Unit, stub and `stock-world.sh` bind
- [ ] Wiring tests (unit ordering, `Type=notify`, stub path bound, `/dev/ttyS3` absent from the world's `/dev`); implement; commit.
### Task 2: Package and image
- [ ] Add the crate to the release flow and `os/build.sh`; `freestar-release verify`; commit.
### Task 3: On-unit proof (owner present)
- [ ] The five checks in the stock-world document's "Proof on the unit": one `zwoair_guider` process and it is the stub; the 4400 listener's `/proc/<pid>/exe` is `freestar-guider`; the imager's `CbConnectGuider` succeeds; kill and restart and measure the gap; no real stock guider runs all boot.
### Task 4: Read-only getters, then owner-approved goto/park, then a dither run
- [ ] Compare each reply byte for byte with `guider-reference.md`; capture the defaults of the algorithms and the owner-action serial sequences with the same stock-boot capture method (stock boot, then Freestar boot); write results to `docs/validation/guider-on-unit.md`.
