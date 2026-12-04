# M0 — Backup / Restore Toolkit Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A host-side toolkit (`freestar-backup` / `freestar-restore`) that images a Seestar's system partitions to the owner's machine and restores them — the personal "factory image" and the foundation of the never-brick guarantee (design §7, G4/G5).

**Architecture:** A small Python package, `freestar_recovery`, run from the owner's Mac/Linux box. It is **discovery-driven** (reads the live partition layout rather than hard-coding one, so it generalizes across models per G7), images system partitions and the pre-partition/GPT regions over SSH while root is mounted read-only (a consistent snapshot), writes a JSON manifest with SHA-256 per image, and restores either over SSH (`dd`, live device) or over the proven USB-C Rockchip download channel (`rkdeveloptool` in loader mode, for a non-booting device). A hard safety rule — never write the `uboot` partition by default — keeps the USB-C recovery lifeline intact.

**Tech Stack:** Python ≥3.11 (stdlib `subprocess`, `dataclasses`, `json`, `hashlib`, `argparse`); `pytest` for tests; external CLIs invoked as subprocesses: `ssh`, `dd`, `sha256sum` (on device), and `rkdeveloptool` (on host, loader-mode restore). No third-party Python runtime deps.

**Spec:** `docs/superpowers/specs/2026-11-13-freestar-design.md` (esp. §3.2, §3.5, §7; constraints C5; decisions A5/A6; risks R7/R8).

## Global Constraints

- **Language/floor:** Python ≥ 3.11; no third-party runtime dependencies (stdlib only); `pytest` is a dev dependency.
- **C5 — never write `uboot` (p1) by default.** Restore of the `uboot` partition is refused unless an explicit `--i-understand-bootloader-risk` flag is passed; the USB-C lifeline depends on stock U-Boot staying intact.
- **Consistency:** backup images the root filesystem only while it is mounted `ro` (design §3.5); the tool verifies `/ (ro)` before imaging and aborts otherwise.
- **Integrity:** every imaged region carries a SHA-256 in the manifest; restore verifies the source image's SHA-256 against the manifest before writing.
- **Model-awareness (A6):** the tool discovers layout at runtime and records the model; it must not assume the S50 map. On-device paths are validated on the S50 only; other models are "implemented, unvalidated" until run on real hardware.
- **Default exclusion:** the 51 GB exFAT data partition (`Seestar`/p8) is excluded from a system backup unless `--include-data` is given.
- **No secrets in the repo:** backups and manifests are written to a host path outside the repo; `.gitignore` excludes `*.img`, `*.backup`, and backup bundle dirs.

## Review Focus

Inputs/failure modes the spec implies but that no single task's happy-path test exercises; each has a test added to the owning task.

1. **Restore of a wrong-sized image to a partition** (image larger than target partition) must be refused before any write — a wrong guess here corrupts adjacent partitions. *(Task 6)*
2. **SSH reachable but root not `ro`** (device mid-update, or already modified) — backup must abort, not capture an inconsistent rootfs. *(Task 4)*
3. **`rkdeveloptool` not installed / device not in loader mode** — restore must fail with an actionable message, not a stack trace or a partial write. *(Task 7)*
4. **A truncated/corrupted backup image** (interrupted `dd`) — SHA-256 mismatch must block restore and be detectable by a verify command without a device attached. *(Task 5)*
5. **`uboot` (p1) targeted by restore** without the explicit risk flag — must be refused (C5). *(Task 6)*

---

## File Structure

```
tools/
  pyproject.toml                      # package metadata + console_scripts
  freestar_recovery/
    __init__.py
    ssh.py          # CommandRunner protocol + SSHRunner (host→device cmd exec)
    discover.py     # discover_device() -> DeviceProfile  (parse partitions/blkid/mount/model)
    manifest.py     # BackupManifest + PartitionImage dataclasses, JSON (de)serialize, verify
    backup.py       # run_backup() -> writes images + manifest
    rkdeveloptool.py# RockusbTool wrapper: enter_loader/list/write_partition/reset
    restore.py      # restore_via_ssh(), restore_via_rockusb(), guards
    cli.py          # freestar-backup / freestar-restore entry points
  tests/
    fixtures/       # captured real S50 command outputs (proc_partitions.txt, blkid.txt, ...)
    test_discover.py
    test_manifest.py
    test_backup.py
    test_restore.py
    test_rkdeveloptool.py
    test_cli.py
  README.md         # install (incl. building rkdeveloptool), usage, safety notes
```

Partition/device knowledge lives in `discover.py`; everything else consumes a `DeviceProfile`. Command execution is funneled through the `CommandRunner` protocol (`ssh.py`) so logic is unit-tested with a fake runner and no real device.

---

### Task 1: Command runner abstraction

**Files:**
- Create: `tools/freestar_recovery/ssh.py`
- Create: `tools/pyproject.toml`
- Test: `tools/tests/test_discover.py` (fake runner lives here, reused across tests)

**Interfaces:**
- Produces: `class CommandRunner(Protocol)` with `run(self, argv: list[str], *, capture: bool = True, binary_out: Path | None = None) -> RunResult`; `@dataclass RunResult(returncode: int, stdout: bytes, stderr: bytes)`; `class SSHRunner(CommandRunner)` constructed `SSHRunner(host: str, user: str, opts: list[str] = DEFAULT_SSH_OPTS)` whose `run` prefixes `ssh <opts> user@host --` to the argv; `DEFAULT_SSH_OPTS = ["-o","BatchMode=yes","-o","ConnectTimeout=8"]`.
- A `FakeRunner` (test helper) that maps a command substring → canned `RunResult`.

- [ ] **Step 1: Write the failing test** — `test_sshrunner_builds_argv()`: construct `SSHRunner("seestar.local","bguthro")`, call `.run(["cat","/proc/cmdline"])` with a monkeypatched `subprocess.run` capturing argv; assert argv starts with `["ssh","-o","BatchMode=yes","-o","ConnectTimeout=8","bguthro@seestar.local","--","cat","/proc/cmdline"]`.
- [ ] **Step 2: Run test to verify it fails** — `cd tools && pytest tests/test_discover.py::test_sshrunner_builds_argv -v` → FAIL (module/class not defined).
- [ ] **Step 3: Implement** `RunResult`, `CommandRunner`, `SSHRunner`, `DEFAULT_SSH_OPTS` in `ssh.py`; add minimal `pyproject.toml` (name `freestar-recovery`, py≥3.11, `pytest` dev extra, console_scripts `freestar-backup`/`freestar-restore` → `freestar_recovery.cli`). `SSHRunner.run` shells `subprocess.run`; when `binary_out` is set, stream stdout to that file instead of capturing.
- [ ] **Step 4: Run test to verify it passes** — same command → PASS.
- [ ] **Step 5: Commit** — `git add tools/freestar_recovery/ssh.py tools/pyproject.toml tools/tests/test_discover.py && git commit -m "feat(recovery): command runner + SSH transport"`

---

### Task 2: Device discovery

**Files:**
- Create: `tools/freestar_recovery/discover.py`
- Create: `tools/tests/fixtures/{proc_partitions.txt,blkid.txt,mount_root.txt,model.txt,cmdline.txt}` (verbatim captures from the validated S50)
- Test: `tools/tests/test_discover.py`

**Interfaces:**
- Consumes: `CommandRunner` (Task 1).
- Produces: `@dataclass Partition(index:int, dev:str, label:str, partlabel:str, partuuid:str, fstype:str, size_bytes:int, start_sector:int)`; `@dataclass DeviceProfile(model:str, arch:str, emmc_dev:str, root_dev:str, root_is_ro:bool, first_part_start_sector:int, sector_size:int, partitions:list[Partition])`; `def discover_device(runner: CommandRunner) -> DeviceProfile`.

Fixture values are the real S50: model `ZWO SeeStar Board V0.1 (Rockchip-RV1126-Linux)`; partitions p1 `uboot` 4 MiB start 16384, p2 `misc` 4 MiB, p3 `boot` 64 MiB, p4 `recovery` 32 MiB, p5 `pi`/ext4 512 MiB, p6 `rootfs`/ext4 5 GiB start 1277952, p7 `swap` 2 GiB, p8 `Seestar`/exfat ~50.7 GiB; root `/dev/mmcblk0p6` `ro`; sector size 512.

- [ ] **Step 1: Write the failing test** — `test_discover_parses_s50_layout()`: build `FakeRunner` returning the fixtures for the discovery commands; call `discover_device`; assert `profile.model` contains `RV1126`, `profile.arch == "armv7l"`, `profile.root_dev == "/dev/mmcblk0p6"`, `profile.root_is_ro is True`, `profile.first_part_start_sector == 16384`, `len(profile.partitions) == 8`, and that the partition named `uboot` has `index == 1` and `size_bytes == 4*1024*1024`, and `rootfs` has `fstype == "ext4"` and `partuuid` starting `614e0000`.
- [ ] **Step 2: Run test to verify it fails** — `pytest tests/test_discover.py::test_discover_parses_s50_layout -v` → FAIL.
- [ ] **Step 3: Implement** `discover_device` and the dataclasses in `discover.py`. Approach: run `cat /proc/device-tree/model`, `uname -m`, `cat /proc/cmdline`, `cat /proc/partitions`, `sudo blkid`, `mount`; join `/proc/partitions` (sizes, names) with `blkid` (labels/partuuid/fstype) and `fdisk`/`partition start` via `cat /sys/class/block/<p>/start` for `start_sector`; set `root_is_ro` from the `mount` line for `/`.
- [ ] **Step 4: Run test to verify it passes** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): discovery-driven DeviceProfile from live layout"`

---

### Task 3: Backup manifest model

**Files:**
- Create: `tools/freestar_recovery/manifest.py`
- Test: `tools/tests/test_manifest.py`

**Interfaces:**
- Produces: `@dataclass PartitionImage(name:str, source_dev:str, filename:str, size_bytes:int, sha256:str, partuuid:str, start_sector:int)`; `@dataclass BackupManifest(tool_version:str, created_at:str, model:str, arch:str, sector_size:int, preamble:PartitionImage|None, backup_gpt:PartitionImage|None, partitions:list[PartitionImage], device_files:list[str])`; `to_json()/from_json()`; `def system_partition_names(profile) -> list[str]` returning the default backup set (all partitions **except** the exFAT data partition); `def verify_images(manifest, bundle_dir) -> list[str]` returning a list of mismatch descriptions (empty = ok).

- [ ] **Step 1: Write the failing tests** — `test_manifest_roundtrip()`: build a manifest, `from_json(to_json(m))` equals `m`. `test_system_set_excludes_data()`: given the S50 `DeviceProfile`, `system_partition_names` returns `uboot,misc,boot,recovery,pi,rootfs,swap` and **not** `Seestar`. `test_verify_detects_corruption(tmp_path)`: write a file, record its real sha256 in a manifest, then truncate the file; `verify_images` returns one mismatch naming that file.
- [ ] **Step 2: Run tests to verify they fail** — `pytest tests/test_manifest.py -v` → FAIL.
- [ ] **Step 3: Implement** the dataclasses, JSON (de)serialization (via `dataclasses.asdict` + nested reconstruction), `system_partition_names` (exclude fstype `exfat` / the data partition), and `verify_images` (hash each file, compare).
- [ ] **Step 4: Run tests to verify they pass** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): backup manifest + integrity verification"`

---

### Task 4: Backup orchestration

**Files:**
- Create: `tools/freestar_recovery/backup.py`
- Test: `tools/tests/test_backup.py`

**Interfaces:**
- Consumes: `CommandRunner`, `DeviceProfile` (Tasks 1–2), manifest types (Task 3).
- Produces: `def run_backup(runner:CommandRunner, profile:DeviceProfile, out_dir:Path, *, include_data:bool=False) -> BackupManifest`. It raises `BackupError("root not read-only; refusing inconsistent backup")` if `profile.root_is_ro` is False.

Backup set = `system_partition_names` (+ data if `include_data`) **plus**: `preamble` = sectors `0 .. first_part_start_sector` (protective MBR + primary GPT + idbloader/loader gap), and `backup_gpt` = last 33 sectors of the eMMC. Device-unique files captured separately: `/boot/zwoair_license`, `/boot/ASIAIR_Config.txt`, and a tarball of `/home/pi` config. Each image is produced by `dd if=<dev> bs=1M` streamed over SSH to `out_dir/<name>.img`, with SHA-256 computed on device (`sha256sum`) and re-verified on host after transfer.

- [ ] **Step 1: Write the failing tests** — `test_backup_refuses_when_root_rw()`: profile with `root_is_ro=False` → `run_backup` raises `BackupError`. `test_backup_plan_commands(tmp_path)`: with a `FakeRunner` and the S50 profile, `run_backup` issues a `dd if=/dev/mmcblk0p6 ...` for `rootfs`, a preamble read of `count=16384` sectors, excludes `Seestar` by default, and the returned manifest lists exactly the 7 system partitions + preamble + backup_gpt + 3 device-file entries, each with a non-empty `sha256`.
- [ ] **Step 2: Run tests to verify they fail** — `pytest tests/test_backup.py -v` → FAIL.
- [ ] **Step 3: Implement** `run_backup` + `BackupError`. The ro-guard and command construction are determined by the tests; the implementer wires `dd`/`sha256sum`/tar streaming through the runner's `binary_out`.
- [ ] **Step 4: Run tests to verify they pass** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): freestar-backup orchestration with ro-consistency guard"`

---

### Task 5: `freestar-backup` CLI + offline verify

**Files:**
- Create: `tools/freestar_recovery/cli.py` (backup entry; restore entry stubbed, filled in Task 8)
- Test: `tools/tests/test_cli.py`

**Interfaces:**
- Produces: `def backup_main(argv:list[str]|None=None) -> int`. Args: `--host` (default `seestar.local`), `--user` (required), `--out` (dir), `--include-data`, `--verify-only <bundle_dir>` (run `verify_images` against an existing bundle, no device needed, exit non-zero on mismatch).

- [ ] **Step 1: Write the failing tests** — `test_cli_verify_only_detects_corruption(tmp_path)`: create a bundle + manifest, corrupt an image, run `backup_main(["--verify-only", str(bundle)])`; assert return code `1` and the bad filename printed (Review Focus #4, offline — no device needed). `test_cli_requires_user()`: `backup_main(["--out","x"])` returns non-zero with a message naming `--user`.
- [ ] **Step 2: Run tests to verify they fail** — `pytest tests/test_cli.py -v` → FAIL.
- [ ] **Step 3: Implement** `backup_main` (argparse; on normal run build `SSHRunner`→`discover_device`→`run_backup`→write manifest; `--verify-only` loads manifest and calls `verify_images`).
- [ ] **Step 4: Run tests to verify they pass** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): freestar-backup CLI with offline --verify-only"`

---

### Task 6: Restore guards + SSH restore path

**Files:**
- Create: `tools/freestar_recovery/restore.py`
- Test: `tools/tests/test_restore.py`

**Interfaces:**
- Consumes: `CommandRunner`, `DeviceProfile`, `BackupManifest`.
- Produces: `def plan_restore(manifest, profile, targets:list[str], *, allow_bootloader:bool=False) -> list[RestoreAction]` and `@dataclass RestoreAction(name, image_path, target_dev, size_bytes)`; `def restore_via_ssh(runner, actions, bundle_dir) -> None`. `plan_restore` raises `RestoreError` when: a target image's size exceeds the target partition size; a target is `uboot` and `allow_bootloader` is False (C5); or an image's SHA-256 does not match the manifest.

- [ ] **Step 1: Write the failing tests** — `test_restore_refuses_oversize_image()` (image size > partition size → `RestoreError`, Review Focus #1). `test_restore_refuses_uboot_without_flag()` (target `uboot`, `allow_bootloader=False` → `RestoreError`; with flag → allowed, Review Focus #5). `test_restore_refuses_on_sha_mismatch(tmp_path)` (corrupted image → `RestoreError`, Review Focus #4). `test_restore_via_ssh_builds_dd()` (FakeRunner: asserts a `dd of=/dev/mmcblk0p5 bs=1M` write for a `pi` restore).
- [ ] **Step 2: Run tests to verify they fail** — `pytest tests/test_restore.py -v` → FAIL.
- [ ] **Step 3: Implement** `plan_restore` (all three guards), `RestoreAction`, `RestoreError`, and `restore_via_ssh` (stream host image to device `dd` via the runner; remount `/` rw only if a mounted target requires it, then back to ro).
- [ ] **Step 4: Run tests to verify they pass** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): restore planning guards + SSH restore path"`

---

### Task 7: `rkdeveloptool` loader-mode restore path

**Files:**
- Create: `tools/freestar_recovery/rkdeveloptool.py`
- Test: `tools/tests/test_rkdeveloptool.py`
- Modify: `tools/README.md` (document building/installing `rkdeveloptool`)

**Interfaces:**
- Produces: `class RockusbTool(tool_path:str="rkdeveloptool")` with `is_available()->bool`, `list_devices()->list[str]` (parses `ld`), `enter_loader(runner:CommandRunner)->None` (issues `sudo reboot loader` on device), `wait_for_device(timeout_s:int=60)->bool` (polls `ld` for a `0x2207` device), `write_partition(start_sector:int, image_path:Path)->None` (`wl <start_sector> <image>`), `reset()->None` (`rd`). `def restore_via_rockusb(tool:RockusbTool, actions:list[RestoreAction], profile:DeviceProfile, bundle_dir:Path) -> None` raises `RestoreError("rkdeveloptool not found ...")` when unavailable and `RestoreError("no device in loader mode ...")` when `wait_for_device` fails (Review Focus #3).

Writes use `wl <start_sector>` from each partition's `start_sector` in the profile/manifest (loader mode accepts direct partition writes; no DRAM-init loader blob needed — the S50 enters U-Boot rockusb via `reboot loader`, proven in the design).

- [ ] **Step 1: Write the failing tests** — `test_rockusb_write_builds_wl()` (FakeRunner/stub: `write_partition(1277952, img)` issues `rkdeveloptool wl 1277952 <img>`). `test_rockusb_restore_errors_when_unavailable()` (`is_available()` False → `RestoreError` naming rkdeveloptool). `test_rockusb_restore_errors_when_no_device()` (`wait_for_device` False → `RestoreError`).
- [ ] **Step 2: Run tests to verify they fail** — `pytest tests/test_rkdeveloptool.py -v` → FAIL.
- [ ] **Step 3: Implement** `RockusbTool` + `restore_via_rockusb` (subprocess to `rkdeveloptool`; parse `ld` output for the `0x2207` vendor device). Add README section on obtaining `rkdeveloptool` (build-from-source steps; note no Homebrew formula).
- [ ] **Step 4: Run tests to verify they pass** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): USB-C rkdeveloptool loader-mode restore path"`

---

### Task 8: `freestar-restore` CLI

**Files:**
- Modify: `tools/freestar_recovery/cli.py`
- Test: `tools/tests/test_cli.py`

**Interfaces:**
- Produces: `def restore_main(argv:list[str]|None=None) -> int`. Args: `--bundle <dir>` (required), `--targets name[,name...]|all`, `--via {ssh,usb}` (default `ssh`), `--host`, `--user`, `--i-understand-bootloader-risk`, `--dry-run` (print the `RestoreAction` plan and exit 0 without writing). Requires an interactive confirmation (typed `yes`) before any real write unless `--yes` is passed.

- [ ] **Step 1: Write the failing tests** — `test_restore_cli_dry_run_lists_actions(tmp_path)` (valid bundle, `--dry-run --targets rootfs` prints a plan line for `rootfs`→`/dev/mmcblk0p6`, exit 0, no runner writes). `test_restore_cli_requires_confirmation(tmp_path, monkeypatch)` (no `--yes`, confirmation declined → exit non-zero, no write).
- [ ] **Step 2: Run tests to verify they fail** — `pytest tests/test_cli.py -v` → FAIL (new tests).
- [ ] **Step 3: Implement** `restore_main` (load manifest, `plan_restore`, confirmation gate, dispatch to `restore_via_ssh` or `restore_via_rockusb`).
- [ ] **Step 4: Run tests to verify they pass** — → PASS.
- [ ] **Step 5: Commit** — `git commit -m "feat(recovery): freestar-restore CLI (ssh/usb, dry-run, confirmation)"`

---

### Task 9: On-device round-trip validation (S50) + README

**Files:**
- Modify: `tools/README.md` (usage + the validation procedure and results)
- No new unit tests — this task is the empirical proof the toolkit works on real hardware (design M0 acceptance).

**Interfaces:** consumes the finished CLIs.

- [ ] **Step 1: Full backup.** Run `freestar-backup --user bguthro --out <host_dir>` against the live S50; confirm a manifest + one `.img` per system partition + `preamble.img` + `backup_gpt.img` + device files, and that the run aborts cleanly if root is not `ro`.
- [ ] **Step 2: Offline integrity.** Run `freestar-backup --verify-only <host_dir>`; expected: all images verify, exit 0. Corrupt one byte of a copy and re-run; expected: exit 1 naming the file.
- [ ] **Step 3: Non-destructive restore readback.** For each system partition, read it back over SSH and compare its live SHA-256 to the manifest (a read-only "would restore match?" check). Expected: all match.
- [ ] **Step 4: Selective restore — SSH path (low-risk target).** Restore the `pi` partition (`p5`) from the backup via `freestar-restore --via ssh --targets pi` (p5 is the config partition stock itself rebuilds from `/etc/zwo/pi.tgz`, so it is the safe choice). Expected: device boots, config intact.
- [ ] **Step 5: Selective restore — USB-C path.** Power the scope into loader mode and restore `pi` (`p5`) via `freestar-restore --via usb --targets pi`. Expected: `rkdeveloptool` writes the partition; power-cycle; device boots normally. This exercises the full USB-C lifeline end to end.
- [ ] **Step 6: Document the full-restore procedure** (all partitions) in the README, marked **to be exercised when a second S50 is available (design A5/R7)** — do not perform a full wipe-and-restore on the only unit.
- [ ] **Step 7: Commit** — `git add tools/README.md && git commit -m "docs(recovery): S50 round-trip validation results + full-restore procedure"`

---

## Notes carried to later plans (not M0)

- Non-S50 models use `updateEngine` full-image OTA and differ in partition layout; their backup/restore profiles are added when hardware is available (A6/R8). The discovery-driven design already generalizes; only on-device validation is gated.
- `preamble`/`backup_gpt`/`uboot` images let a future (gated, second-device) full restore rebuild a device from bare metal; M0 captures them but does not exercise writing `uboot` (C5).
