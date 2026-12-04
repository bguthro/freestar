# Freestar P1: backup guide and backup marker, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a tester, or the tester's AI agent, can go from a stock S50 to a
verified backup, a rehearsed USB recovery path, and a backup marker on the
scope, by following one guide literally.

**Architecture:**
- **The marker:** `seestar-backup` writes a small JSON file to the scope
  after a verified backup. It records the backup's hashes, so that Freestar's
  first install (plan P4) can prove that a backup of this exact unit exists.
- **The loader:** a script rebuilds the RV1126 USB loader from Rockchip's
  public `rkbin`, pinned by sha256.
- **The guide:** a Markdown file with copy-paste steps. A test keeps its
  commands in step with the CLI.
- **The walkthrough:** the guide is followed literally on the owner's unit,
  and the result is recorded.

**Tech stack:** Python ≥ 3.11, standard library only (`tools/seestar_recovery`);
pytest; POSIX shell; `rkdeveloptool`.

**Spec:** `docs/superpowers/specs/2026-12-04-userspace-os-design.md` (U7,
§7.3 "Preconditions"). Background: `tools/README.md`,
`docs/validation/backup-recovery-validation.md`.

## The plan series

The design is split into five plans, written one at a time. Each plan
starts from what the last one learned on the unit.

| plan | delivers |
|---|---|
| **P1 (this)** | backup guide, backup marker, loader script, on-unit walkthrough |
| P2 | the Freestar image boots on the unit (hand-flashed, from a stock world copied by a dev script) and images through `seestar_alp` |
| P3 | release packages, the gate, updates and rollback, on a Freestar scope |
| P4 | the bootstrap package and first install from stock |
| P5 | the ZWO-package override (modes 1 and 2) |

## Global constraints

- **Never write OTP/efuse. Never write `uboot` (p1).** No task in P1 writes
  any partition. The Maskrom rehearsal only **reads**.
- **Physical scope actions need the owner present and approving:** taking the
  battery out, the reset button, USB-C. The owner was asked before Task 4.
- No home paths or serial numbers in committed docs.
  Use `~/freestar-backup`-style placeholders.
- Commit and push directly to `main`. Commit trailer, exactly:
  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF
  ```
- Tests: `cd tools && uv run --python 3.13 --with pytest python -m pytest -q`
  (424 pass before P1). It must stay green.
- The project is being renamed to Freestar.
  - **New** names in P1 use `freestar`: the marker path
    `/home/pi/freestar/backup-marker.json`, `docs/guides/`.
  - **Existing** tool names stay as they are (`seestar-backup`,
    `seestar-restore`, `seestar_recovery`). Renaming them is a separate
    step.
- Evidence labels in `docs/validation/`: READ / OBSERVED (date) / INFERRED /
  DOC / unresolved.

## Review focus

1. **A backup that fails partway must never leave a marker.** The marker is
   written only after the manifest is written and every image is verified.
   *Test:* `test_marker_not_written_when_backup_fails`.
2. **`--write-marker` on a corrupt or partial bundle** must refuse, with the
   reason. *Test:* `test_write_marker_refuses_corrupt_bundle`.
3. **The guide drifting from the CLI.** A flag renamed in the code leaves the
   guide telling agents to run a command that fails.
   *Test:* `test_guide_flags_exist`.
4. **A reader who stops halfway.** Every guide step must say what success
   looks like and what to do if it isn't there. Checked by the walkthrough
   (Task 4), not by a unit test.
5. **The loader script picking up a different `rkbin`.** It must pin a commit
   and refuse an output whose sha256 differs.
   *Test:* `test_loader_script_pins_commit_and_hash`.

---

### Task 1: The backup marker

**Files:**
- Create: `tools/seestar_recovery/marker.py`
- Modify: `tools/seestar_recovery/cli.py` (`backup_main`)
- Test: `tools/tests/test_marker.py`

**Interfaces:**
- Produces (P4 reads the marker on the scope):
  - `MARKER_PATH = "/home/pi/freestar/backup-marker.json"`
  - `build_marker(manifest: BackupManifest, manifest_bytes: bytes) -> dict`
    returns:
    ```
    {"format": 1, "tool_version": str, "created_at": str (from the manifest),
     "acquisition": "ssh" | "usb-loader",
     "manifest_sha256": hex of manifest_bytes,
     "partitions": {name: raw sha256, for every partition image}}
    ```
  - `marker_json(marker: dict) -> str`: sorted keys, 2-space indent,
    trailing newline.
  - `write_marker(runner: CommandRunner, text: str) -> None`:
    - creates `/home/pi/freestar` and writes the file atomically on the
      scope (write `…tmp`, then `mv`), mode 644, owned by the SSH user;
    - takes the text through `stdin_file`;
    - raises `MarkerError` on a non-zero exit.
  - CLI:
    - an SSH backup writes the marker after the manifest. `--no-marker`
      skips it;
    - `seestar-backup --write-marker BUNDLE_DIR --user U [--host H]` checks
      the bundle (deep), then writes its marker over SSH, for bundles made
      over USB.

- [ ] **Step 1: Write the failing tests** in `tools/tests/test_marker.py`.
  Reuse `BackupFake`/`_profile` from `test_backup.py`, extended to record
  `stdin_file` contents.
  - `test_build_marker_fields`: from a two-partition manifest, assert
    `format == 1`, `manifest_sha256 == sha256(manifest_bytes)`, and
    `partitions == {"boot": <sha>, "rootfs": <sha>}`.
  - `test_marker_json_is_stable`: the same input gives the same text twice,
    and the keys are sorted.
  - `test_write_marker_is_atomic`: the fake runner sees one command that
    writes `…/backup-marker.json.tmp`, then `mv`s it to `MARKER_PATH`. The
    payload received equals the text.
  - `test_ssh_backup_writes_marker`: run `backup_main` with a patched
    `SSHRunner` (a `BackupFake`). The marker's `manifest_sha256` equals the
    sha256 of the written `manifest.json`.
  - `test_no_marker_flag`: with `--no-marker`, nothing is written to
    `MARKER_PATH`.
  - `test_marker_not_written_when_backup_fails`: the fake returns a bad
    sha256 for one `dd`. Exit 1, and no marker write is seen.
  - `test_write_marker_refuses_corrupt_bundle`: a bundle from `_bundle()` in
    `test_cli.py` with one image corrupted. Exit 1, the image is named, and
    no SSH call is made.
  - `test_write_marker_requires_user`: `--write-marker DIR` without
    `--user`. Exit 2, and `--user` is in stderr.

- [ ] **Step 2: Run them and watch them fail**
  Run: `cd tools && uv run --python 3.13 --with pytest python -m pytest -q tests/test_marker.py`
  Expected: FAIL (`ModuleNotFoundError: seestar_recovery.marker`).

- [ ] **Step 3: Implement** `marker.py`, the `--no-marker` and
  `--write-marker` options, and the call after
  `(out / MANIFEST_NAME).write_text(...)` in `backup_main`.
  - The marker is built from the bytes actually written to `manifest.json`,
    read back from disk.
  - A marker failure after a good backup exits 1, with a message saying the
    backup itself is fine and how to rerun with `--write-marker`.
  - `--write-marker` checks the bundle with the existing
    `verify_images(..., deep=True)` before connecting.

- [ ] **Step 4: Run the tests and watch them pass**, then the whole suite.
  Run: `cd tools && uv run --python 3.13 --with pytest python -m pytest -q`
  Expected: all pass (424 + 8).

- [ ] **Step 5: Document it** in `tools/README.md`, Backup section: a short
  "Backup marker" subsection giving the path, the fields, when it's written,
  `--no-marker` and `--write-marker`. State that Freestar's first install
  will require it.

- [ ] **Step 6: Commit**
  ```bash
  git add tools/seestar_recovery/marker.py tools/seestar_recovery/cli.py tools/tests/test_marker.py tools/README.md
  git commit -m "feat(backup): write a backup marker to the scope after a verified backup"
  ```

### Task 2: Rebuild the RV1126 loader from public sources

**Files:**
- Create: `tools/loader/build-rv1126-loader.sh`, `tools/loader/README.md`
- Test: `tools/tests/test_loader_script.py`

**Interfaces:**
- Produces: `tools/loader/build-rv1126-loader.sh OUT_DIR`, which writes
  `OUT_DIR/rv1126_loader_v1.16.111.bin` and exits 0 only if its sha256 is the
  pinned one. The guide (Task 3) calls it.

The known-good loader (OBSERVED, used for every Maskrom operation since
2026-12-02):
- `rv1126_loader_v1.16.111.bin`, 313,678 bytes, sha256
  `69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2`;
- packed with `rkdeveloptool pack` from `rockchip-linux/rkbin`'s
  `RKBOOT/RV1126MINIALL.ini`, with `LOADER1=`/`LOADER2=` renumbered to
  `LOADER0=`/`LOADER1=`;
- components: `rv1126_ddr_924MHz_v1.16.bin`, `rv1126_usbplug_v1.24.bin`,
  `rv1126_spl_v1.11.bin` (the recipe is in
  `docs/validation/backup-recovery-validation.md`).

- [ ] **Step 1: Find the `rkbin` commit.** Find the newest `rkbin` commit
  that has exactly those three component versions, and record its hash.
  Reproduce the build by hand with that commit.
  - **If the sha256 matches:** pin the commit.
  - **If it doesn't** (for example, `pack` stamps a date): record a ruling
    in the ledger. Pin the reproduced file's sha256 only after Task 4 reads
    a partition with it on the unit. Until then, the guide says so.

- [ ] **Step 2: Write the failing test**
  `test_loader_script_pins_commit_and_hash` (static checks of the script
  text):
  - it contains a 40-hex `RKBIN_COMMIT=` and the 64-hex `LOADER_SHA256=`;
  - it fetches with `git` at that commit (sparse: `RKBOOT/`, `bin/rv11/`);
  - it compares with `shasum -a 256` or `sha256sum`, and exits non-zero on a
    mismatch.
  Plus `test_loader_script_refuses_wrong_hash`, which runs the script's
  verify function on a fake file (the script sources cleanly with
  `LOADER_VERIFY_ONLY=1 FILE=…`). Expected: exit 1.
  Run: `cd tools && uv run --python 3.13 --with pytest python -m pytest -q tests/test_loader_script.py`
  Expected: FAIL, because the script doesn't exist.

- [ ] **Step 3: Write the script.**
  - It runs on macOS and Linux and needs `git` and `rkdeveloptool`.
  - It works in a temporary directory and never writes outside `OUT_DIR`.
  - It prints the sha256 and the word `OK` or `MISMATCH`.
  - `tools/loader/README.md` says what the loader is, that `db` loads it
    into RAM only and writes nothing to flash, and how to run the script.

- [ ] **Step 4: Run the tests and watch them pass**, then the whole suite.
  Then run the script for real into a scratch directory and compare its
  output with `~/seestar-loader/rv1126_loader_v1.16.111.bin` (`cmp`).
  Expected: `OK`, and `cmp` silent (or the Step 1 ruling).

- [ ] **Step 5: Commit**
  ```bash
  git add tools/loader tools/tests/test_loader_script.py
  git commit -m "feat(tools): rebuild the RV1126 USB loader from rkbin, pinned by sha256"
  ```

### Task 3: The guide

**Files:**
- Create: `docs/guides/backup.md`
- Modify: `README.md` (repo root: one line linking the guide),
  `docs/superpowers/specs/2026-11-13-seestar-os-design.md` (§3.6, the OTA
  bullet)
- Test: `tools/tests/test_guide_backup.py`

**Interfaces:**
- Consumes:
  - from Task 1, the marker path and `--write-marker`;
  - from Task 2, `tools/loader/build-rv1126-loader.sh` and its pinned sha256.

**The guide's required content** (design U7), in this order. Every step
has three parts: **Do** (copy-paste commands, placeholders in `<ANGLE>`
form), **You should see** (literal output or a description of it), and
**If not** (what to check, and when to stop and ask).

1. **Before you start:**
   - what this protects;
   - what you need: macOS or Linux; Windows only if the tools are checked
     there, otherwise say "not supported yet"; a USB-C *data* cable; about
     8 GB free, more with `--include-data`; 30–60 minutes;
   - the battery-out step's physical requirements.
2. **SSH access to a stock scope.** Stock's `pi` account has password
   `zwoasi2018`. Covered: `ssh-keygen` if needed, `ssh-copy-id pi@<HOST>`,
   then `ssh pi@<HOST> true` with no prompt. Finding `<HOST>`:
   `seestar.local`, or the IP the app shows. Plus what to do if mDNS fails.
3. **Install the tools:**
   - Python ≥ 3.11, `python3 -m pip install -e tools/` from a clone of this
     repo, and `zstd`;
   - `rkdeveloptool`: Homebrew on macOS, the distro package or a source
     build on Linux;
   - checks: `seestar-backup --help` and `rkdeveloptool -v`.
4. **Get the loader:** run `tools/loader/build-rv1126-loader.sh
   ~/freestar-loader`, and expect `OK`.
5. **Take the backup:**
   `seestar-backup --user pi --host <HOST> --out ~/freestar-backup --compress`.
   What a good run prints, about how long it takes, and that it ends by
   writing the backup marker.
6. **Check it:** `seestar-backup --verify-only ~/freestar-backup --deep`.
   Exit 0 and no problems listed.
7. **Keep a second copy:** a `tar`+`zstd` archive and a `.sha256` file on
   another disk or machine, then check the hash there. Warn against copying
   over SMB without checking the hash (reason: a silent corruption, OBSERVED
   2026-11-14).
8. **Rehearse USB recovery mode (read-only):**
   - battery out; hold the reset button; plug in USB-C; keep holding about
     5 s;
   - `rkdeveloptool ld` must say `Loader` or `Maskrom`;
   - then `seestar-backup --via usb --out ~/freestar-usb-check --loader
     ~/freestar-loader/rv1126_loader_v1.16.111.bin`;
   - compare its `boot` and `uboot` sha256 with the SSH bundle's manifest
     (equal is success);
   - then `rkdeveloptool rd`, battery in, power on.
   - **If `ld` shows nothing:** cable and port checks, then stop.
   - **Never** use `seestar-restore` in this rehearsal.
9. **The backup marker:**
   - check `ssh pi@<HOST> cat /home/pi/freestar/backup-marker.json`;
   - what it's for (Freestar's first install refuses to run without a
     marker that matches the unit);
   - `--write-marker` if the backup was made over USB.
10. **For AI agents following this guide:**
    - run steps in order;
    - stop at any **If not** that doesn't resolve;
    - never run `seestar-restore`, `rkdeveloptool wl`, `wlx`, `ef` or
      `db` with any file other than the pinned loader;
    - never write to the scope's partitions;
    - ask the human for every physical step.

- [ ] **Step 1: Write the failing test** `test_guide_flags_exist`:
  - parse every fenced `seestar-backup …` and `seestar-restore …` command in
    `docs/guides/backup.md`;
  - for each `--flag`, assert it's a known option of `backup_main`'s or
    `restore_main`'s parser (build the parser, or catch `SystemExit` from
    `--help`, and read the option strings).
  Also `test_guide_has_every_section`: headings 1–10 above, by keyword, in
  order. And `test_guide_has_no_home_paths`: no `/Users/` and no
  `/home/<name>` other than `/home/pi`.
  Run: `cd tools && uv run --python 3.13 --with pytest python -m pytest -q tests/test_guide_backup.py`
  Expected: FAIL, because the guide doesn't exist.

- [ ] **Step 2: Write the guide.** Plain language, short steps, no
  internal jargon. The audience is a technical tester who hasn't seen this
  repo, and their agent.

- [ ] **Step 3: Fix the main design §3.6.** The OTA bullet wrongly says
  unsigned firmware is accepted. Correct it from the userspace design §3:
  only a `.sign` upload that passes the RSA-1024/SHA-1 check is run. Cite
  `seestar-api-research/docs/firmware/v3.2.0_7.75/zwoair_updater.md`.

- [ ] **Step 4: Run the tests and watch them pass**, then the whole suite.

- [ ] **Step 5: Commit**
  ```bash
  git add docs/guides/backup.md README.md tools/tests/test_guide_backup.py docs/superpowers/specs/2026-11-13-seestar-os-design.md
  git commit -m "docs(guides): step-by-step backup guide for testers and their agents"
  ```

### Task 4: Walk the guide on the owner's unit

**Files:**
- Create: `docs/validation/backup-guide.md`
- Modify: `docs/guides/backup.md` (fixes found while walking it)

Needs the owner present for step 8 (battery, reset button, USB-C). Ask
before starting. The scope must be on stock, which it is (boot hooks
uninstalled 2026-12-04).

- [ ] **Step 1: Follow the guide literally**, from a fresh shell, into
  fresh output directories (`~/freestar-backup-walk`, …). Change nothing in
  the guide while running it. Note every place where output differed from
  **You should see**, where a step was unclear, or where a command failed.
- [ ] **Step 2: Fix the guide** for each note, then rerun the affected steps.
- [ ] **Step 3: Record the run** in `docs/validation/backup-guide.md`
  (OBSERVED, with the date):
  - each step's result;
  - timings;
  - bundle size;
  - the marker contents (hashes may be shown; no serial numbers);
  - the Maskrom rehearsal's `boot`/`uboot` sha256 comparison;
  - every guide fix made.
  If Task 2 needed a ruling, settle the loader's pinned hash here.
- [ ] **Step 4: Run the whole test suite.**
- [ ] **Step 5: Commit and push**
  ```bash
  git add docs/validation/backup-guide.md docs/guides/backup.md
  git commit -m "docs(validation): backup guide walked on the unit"
  git push
  ```

P1 is done when:
- all four tasks are committed;
- the suite is green;
- the walkthrough is recorded with no unresolved "If not";
- the owner's unit has a marker that matches a verified backup.
