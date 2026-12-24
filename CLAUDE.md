# Freestar: instructions for AI agents

Freestar is an open OS for the ZWO Seestar S50 (Rockchip RV1126, armv7). It boots beside the stock system and replaces ZWO's closed
userland piece by piece, behind a front that keeps the phone app working. Read `docs/STATUS.md` first: it is the one-page map of
what is done, in progress and blocked.

## Where to read

| You need | Read |
|---|---|
| Current state, what is blocked | `docs/STATUS.md` |
| What the owner's scope runs and still has to check | `docs/unit-status.md` |
| Intent, goals, hardware facts, recovery model, roadmap | `docs/superpowers/specs/2026-11-13-freestar-design.md` |
| A component's design | `docs/superpowers/specs/<date>-<topic>-design.md` (one per daemon: camera, solver, guider, front, updater, ...) |
| How a piece is being built | `docs/superpowers/plans/<date>-<topic>.md`. The imaging plan is `2026-12-11-imaging-stage4.md`; it has the phase table (4a to 4z). |
| Evidence that something works on the real unit | `docs/validation/*-on-unit.md` |
| Stock behavior we must match (protocols, methods, files) | `docs/validation/` (`image-socket-4800.md`, `imager-anatomy.md`, `guider-reference.md`, ...) and `docs/research/stock-host-contract.md` |
| Hardware and driver specs | `docs/CAMERA_SPEC.md`, `docs/specs/drivers/` |
| Anything decided "not now" | `docs/research/deferred.md` |
| Building and releasing the OS | `os/README.md`, `daemons/README.md`, `tools/README.md` |

Specs say what and why; plans say the order and the tests; validation notes say what was actually seen on the unit. When they
disagree, the validation note (real evidence) wins over the plan, and the spec wins over the plan.

## Layout

- `daemons/<name>/`: one Rust crate per daemon (`camera`, `imaging`, `solver`, `guider`, `front`, `fileserver`, `image-filer`,
  `discovery`, `updater`, `system`, `sdnotify`, `seestar-crypto`). Cross-built for `armv7-unknown-linux-gnueabihf`.
- `drivers/zwo/`: open kernel drivers. `os/`: the root image build (`os/build.sh`), overlay and the signed-update tooling in `os/update/`.
- `tools/`: Python (uv) tooling and the repo's wiring tests (`tools/tests/`).

## Workflow: use the superpowers skills

This project is developed with the `superpowers` plugin. Invoke the skill before acting; do not skip it because a task looks small.

- New feature or behavior: `superpowers:brainstorming`, then a design doc in `docs/superpowers/specs/`, then `superpowers:writing-plans`
  into `docs/superpowers/plans/`. Name files `YYYY-MM-DD-<topic>[-design].md`.
- Executing a plan: `superpowers:executing-plans` (inline) or `superpowers:subagent-driven-development`. **Do not spawn
  subagents unless the owner asks**, with one standing exception: reviews. The final whole-branch review that
  `superpowers:executing-plans` calls for (and `superpowers:requesting-code-review`) may use a fresh-context reviewer subagent. A reviewer
  only reads and reports: it edits no file, touches no unit, sends nothing to an outside service, and gets no private value (the
  observing site, keys). Fixing what it finds is still the main session's work, under the rules here.
- Code: `superpowers:test-driven-development` (write the test, watch it fail, then implement). Bugs: `superpowers:systematic-debugging`.
- Before saying anything is done, fixed or passing: `superpowers:verification-before-completion`. Run the command and read the output.
- Finishing: `superpowers:finishing-a-development-branch`. Review: `superpowers:requesting-code-review`.

## Plugins and MCP tools

Sources, so you can read what a tool does or install it:

| Tool | What it is | Source |
|---|---|---|
| superpowers | skills for brainstorming, planning, TDD, debugging, review (plugin `superpowers@claude-plugins-official`) | https://github.com/obra/superpowers |
| rea | reverse-engineering MCP server and skill (`rea@rea`, npm package `rea-agents`) | https://github.com/morluto/rea |
| seestar | MCP server and skills that drive the scope through the stock imager (`seestar@seestar-alp`; the owner's fork) | https://github.com/bguthro/seestar_alp (`mcp/`) |
| ponytail | a skills plugin (not an MCP server) that keeps changes small: YAGNI, reuse what exists, standard library first | https://github.com/DietrichGebert/ponytail |

- `rea`: used on stock binaries, to learn names, counts and tables only. See the clean-room rules below.
- `seestar`: its safety skill applies to every slew, park, reboot or shutdown: confirm first.
- `ponytail`: apply it to the size of a change (no options, wrappers or abstractions nobody asked for; use the codebase's own helpers
  first). It does not relax anything else here: tests still come first, validation at trust boundaries stays, and the hardware
  calibration and clean-room rules are never "extra".
- Prefer a tool's own dedicated read/search function over shell where one fits.

## Conventions

- **Commit and push straight to `main`.** No feature branches. Every commit ends with these trailers:
  `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and `Claude-Session: <the session URL you were given>`.
- **Keep `docs/STATUS.md` current.** Any commit that finishes, proves or defers a stage or phase updates the matching row, the
  "Last updated" date and the blocked-on list. `STATUS.md` is external: no release numbers or notes about the owner's scope. An install updates `docs/unit-status.md` (installed release, table, open checks) instead.
- **Keep the daemon READMEs current.** A commit that changes what a daemon does (a method, flag, socket, file format or transport, or its
  status on the unit) updates `daemons/<name>/README.md` and that daemon's row in `daemons/README.md` in the same commit. Check each
  claim against the code. Do not edit tracked files while `os/build.sh` runs (the build version goes `-dirty`); do the edits after it.
- **Every deferral goes in `docs/research/deferred.md`**: one line in the Open table (the next `D` id, the tags for where the work can be done: `host`,
  `indoors`, `day`, `night`, `owner`, `blocked`; a one-line title; `open` or `partly done`; the date) and the detail under the same id in
  `docs/research/deferred-notes.md` (the reason, where it is picked up, the evidence). `cd tools && uv run python -m research.deferred_list --tag indoors` lists what a tag can start.
- **A release comes from a clean tree.** Build with `os/build.sh out/p2 out/os` (10+ minutes; run it in the background and log
  to a file), package with `os/update/freestar-release build --zimage out/p3i/zImage ...`, verify, then
  `os/update/freestar-upload <unit> <pkg>.iscope.sign`. Always package with `out/p3i/zImage` (p2i boots to stock and defeats rollback).
- **No apostrophes in `os/build.sh` comments.** The script is passed quoted to mmdebstrap, and one apostrophe breaks the build.
- Rust: `cargo test` and `cargo clippy --all-targets -- -D warnings` clean per crate before committing. Python: `uv run pytest` in `tools/`.
- Don't log request or reply bodies. The one exception is the front's debug session recorder (`handover.sh record on`): it writes bodies to a private 0600 file on the unit, only while its flag file exists, never to the log; recordings are never committed (a repo fixture is made up or scrubbed). Don't commit build output (`out/`), keys or captured frames.
- macOS shell: `sed -i ''`; use Python for multi-line edits; use `/bin/ls` or `find` when ls output is parsed (ls is aliased with color).
  zsh aborts a `&&` chain on an unmatched glob, so quote remote globs and never put destructive cleanup after a chain that may have failed.
- Never `pkill -f` with a self-matching pattern; stop only processes you started, by exact pid.
- Use the session scratchpad for temp files, not `/tmp` or the repo.

## Hard limits

- **The owner's observing site is private.** It lives only in the unit's `guider.json` and in the frames' FITS `SITELAT`/`SITELONG`.
  It never goes in the repo, logs, reports, fixtures or commits. Mount RA/Dec and public sky-target coordinates are fine.
- **Clean room.** No ZWO binaries, scripts or captures are committed. Decompiled output is read for names, counts and tables only.
  Never suggest asking ZWO for source.
- **Never use the Seestar app** to update the scope (it forces a firmware upgrade). **Never upload to port 4350 on a stock boot.**
- **Freestar daemons run only under a Freestar boot.** No camera module load or unload at runtime (it hung the unit once).
- **Never slew toward or near the Sun.** Slews, park, reboot and shutdown of a scope need that scope's owner's permission (the `seestar` safety skill's confirmation, or a standing permission the owner has given you outside this repo). Never send `popen` or `format_emmc`.
- **strace and camera traces only in a window the owner has approved** (strace kills the stock imager's compass thread).
- `~/dev/seestar_private_key.pem` is never committed. Nothing is sent to an external service without the owner's approval.
- Hardware-in-the-loop: the owner has given standing permission to install a release on the scope and test it, one release at a time,
  within the limits above. "Deploy" means build, install and test on the scope.

## Testing on the unit

The stock imager owns the camera. To test a Freestar daemon: close the wheel (`set_wheel_position "[0]"` via `/home/pi/rpc.py`, a copy of `tools/unit/rpc.py`), stop
`freestar-stock-world`, start `freestar-camerad` and then the daemon under `sudo nohup`, drive its control socket, kill both by pid,
start `freestar-stock-world`, wait for `test_connection` to answer, reopen the wheel (`[1]`), and remove the test files
(they are root-owned, so use `sudo rm` on the exact test directory only). Record what you saw in the matching `docs/validation/*-on-unit.md`.
