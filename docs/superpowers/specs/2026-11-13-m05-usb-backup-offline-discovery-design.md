# M0.5 — USB-C (loader-mode) Backup & Offline Discovery — Design

- **Status:** Approved (2026-11-13) — ready for the plan stage
- **Parent:** `docs/superpowers/specs/2026-11-13-freestar-design.md` (refines §7 recovery model; closes final-review finding I2 from the M0 branch review)
- **Builds on:** the M0 `freestar_recovery` toolkit (now on `main`).

## 1. Intent and why

M0's `freestar-backup` images the device over SSH while it is booted. That path cannot serve two real cases:

1. **Backing up a device whose OS will not boot** — the very situation a recovery backup exists for.
2. **Restoring to a non-booting device** — M0's `--via usb` restore still builds its plan from an SSH *discovery*, so it needs a booting device (final-review finding I2).

Reading the eMMC in Rockchip **loader mode** over USB-C solves both, and is *safer* than the live SSH backup: in loader mode the OS is not running, so every partition is static (M0's SSH backup images `/home/pi` while mounted rw and `swap` while active — possibly inconsistent). Block reads (`rl`) are purely non-destructive — unlike writes, a wrong sector range yields a bad image, never a brick.

## 2. What the tool gives us (verified from `rkdeveloptool` source)

- **`ppt`** — prints the device's partition table (GPT), read from the device in loader mode. Enables discovery *without SSH*.
- **`rl <BeginSec> <SectorLen> <File>`** — reads a sector range to a host file. Enables per-partition imaging over USB-C.
- (Already used in M0 restore: `wl`, `ld`, `rd`.)

## 3. Goals

- **G1 — `freestar-backup --via usb`:** image the system partitions over USB-C loader mode to a bundle byte-for-byte compatible with the existing `BackupManifest` / bundle format, so any bundle restores through the existing (hardened) restore paths unchanged.
- **G2 — Offline discovery:** a loader-mode `DeviceProfile` built from `rkdeveloptool ppt` (partition name/start/size), usable by *both* the USB backup and the USB restore planner — so `freestar-restore --via usb` no longer requires SSH (closes I2).
- **G3 — Reuse, not fork:** the manifest, `system_partition_names`, `verify_images`, and all restore guards are shared with M0; only the *acquisition* layer differs (loader-mode `rl`/`ppt` vs SSH `dd`/`blkid`).

## 4. Non-goals

- **NG1 — Automating loader-mode entry.** The operator triggers loader mode (`ssh … sudo reboot loader` while booting, or hardware maskrom), exactly as the M0 restore flow does. The tool waits for the `0x2207` device; it does not reboot the scope.
- **NG2 — On-device hashing for the USB path.** Loader mode has no OS to run `sha256sum`. Integrity is host-side: hash what `rl` returns; optionally re-read and compare. (SSH backup keeps its stronger on-device cross-check.)
- **NG3 — Non-S50 on-device validation.** Same A6 rule as the parent: implemented against the one S50, other models "implemented, unvalidated".

## 5. Design decisions

- **Acquisition abstraction.** Introduce a small seam so backup/restore work against either an *SSH acquirer* (M0: `dd`/`blkid`/`/proc`) or a *loader-mode acquirer* (`rkdeveloptool ppt`/`rl`/`wl`). Keep it minimal — a function/protocol that yields a `DeviceProfile` and reads/writes a partition — not a heavy framework.
- **`ppt` → `DeviceProfile`.** Parse `ppt` output into the *same* `Partition`/`DeviceProfile` dataclasses M0 defines, so downstream code is unchanged. Fields `ppt` cannot supply (fstype, label, root_dev, root_is_ro) are left empty/None; `system_partition_names` already keys on partlabel + a data-partition rule, so it must tolerate a loader-mode profile (verify/adjust the data-partition exclusion when fstype is unknown — e.g. exclude by the known data partlabel).
- **USB backup = `ppt` discover → per-partition `rl` → manifest.** Default set via `system_partition_names`; include preamble (sectors `0..first_part_start`) and the backup GPT, matching the SSH backup's bundle shape. Host-side SHA-256 per image; record real `start_sector`/size in the manifest (so a later `wl` restore is exact).
- **Manifest provenance.** Add a field recording acquisition method (`ssh` | `usb-loader`) and that hashing was host-side only, so a reader knows the integrity basis. (Additive, backward-compatible; `from_json` must default it for old bundles.)
- **Offline restore.** `freestar-restore --via usb --offline` (or auto when SSH is unreachable) builds the plan from `ppt` instead of SSH discovery. **Guard caveat (from the M0 review):** the oversize guard must compare against the *live* partition size from `ppt`, not the manifest's recorded size (which would be tautological). Keep all other restore guards intact.
- **Safety stays centralized.** No new write path: USB restore still goes through the existing hardened `restore_via_rockusb` + `plan_restore` guards. This milestone only adds *reads* (`rl`, `ppt`) and an offline planning source.

## 6. Constraints

- `rkdeveloptool` on the host `PATH` (M0.5 assumes the M0 build instructions).
- Stdlib-only Python ≥3.11; reuse M0 modules; no new runtime deps.
- Clean-room / provenance rules unchanged (parent D4).
- Reads are non-destructive; the only brick surface (writes) is unchanged from M0 and already guarded.

## 7. Validation (A6)

- Unit tests stub `rkdeveloptool` (parse real `ppt` output captured from the S50; assert `rl`/`ppt` command shapes and the `DeviceProfile` built from `ppt`).
- On-device (gated, user-run, non-destructive): enter loader mode, `freestar-backup --via usb`, then verify the USB bundle restores-readback-equal to an SSH bundle of the same device (cross-check the two acquisition paths agree). Destructive restore validation remains the parent's Task-9-style user-gated step.

## 8. Risks

- **R1 — `ppt` output format variance** across `rkdeveloptool`/firmware versions; parser must be defensive and tested against real S50 output.
- **R2 — `rl` sector-length semantics** (count in 512-byte sectors); off-by-unit errors give bad images (not bricks) but must be pinned by tests and the on-device cross-check.
- **R3 — loader-mode `ppt` may not expose fstype/labels**; `system_partition_names`' data-partition exclusion must not silently include/exclude the wrong partition — verify on real `ppt`.

## 9. Left to the plan/builder

- The exact shape of the acquisition seam (protocol vs callables) and how much of M0's `backup.py`/`discover.py` is refactored vs wrapped.
- `ppt` output parsing specifics (pin against a captured real sample).
- Whether `--offline` is explicit or auto-fallback when SSH fails.
