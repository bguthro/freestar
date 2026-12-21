# Secure-Boot Confirmation Test Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove on hardware that the S50's U-Boot boots a *modified, unsigned*
`boot.img`. This settles design question C1/R1 (secure boot not enforced), then
returns the unit to stock.

**Architecture:** A small Python module patches the stock `boot.img` FIT
in place with a same-length edit to the DTB's `/chosen/bootargs` (in both DTB
copies), then recomputes the RSCE SHA-1 and FIT sha256 hashes, so no layout or
offset changes. The image is flashed to `boot` (p3) over SSH and booted. The
marker is checked in `/proc/cmdline`, then stock `boot` is restored. A failed
boot is undone with the proven USB Maskrom restore.

**Tech Stack:** Python ≥3.11, standard library only (existing `tools/` package
`freestar_recovery`), pytest; `rkdeveloptool` + RV1126 loader for the fallback.

**Spec:** `docs/validation/secure-boot.md` (findings, `boot.img` layout) and
`docs/superpowers/specs/2026-11-13-freestar-design.md` §3.3, M2, R1.

## Global Constraints

- Write **only** the `boot` partition: p3, PARTUUID `43784a32-a03d-4ade-92c6-ede64ff9b794`, start sector 32768, 67,108,864 bytes. Never write `uboot` (p1) or any other partition.
- Never run any command that writes OTP/efuse (U-Boot `fuse`, `rockchip_otp` writes, `rk_sign`/secure-boot enabling). That would be irreversible.
- Never read or write in plain rockusb (`ld` says `Loader`); USB work goes through `--via usb`, which enforces Maskrom + loader.
- Stock source of truth: `boot.img` from the 2026-11-14 SSH bundle, sha256 `b61262ba5b910857889b9081378fca3209e330289b815a76213f84489e11dc8c`.
- Marker edit: `earlycon=uart8250,mmio32,0xff570000` → `earlycon=uart8250,mmio32,0xFF570000` (same length, same address).
- Loader: `~/seestar-loader/rv1126_loader_v1.16.111.bin`. Work directory: `~/seestar-secureboot-test/`.
- Commit and push directly to `main`.
- `freestar-restore` / `freestar-backup` are not installed on the host: run them from `tools/` as `python3 -c "import sys; from freestar_recovery.cli import restore_main; sys.exit(restore_main(sys.argv[1:]))" <args>` (or `pip install -e tools` first). `python -m freestar_recovery.bootimage` also runs from `tools/`.

## Review Focus

- The old string also appears elsewhere in `boot.img` (e.g. inside the kernel): the patch must refuse unless it occurs exactly once in the FIT `fdt` image and once in the RSCE `rk-kernel.dtb`, and nowhere else.
- An input image that already fails verification (hand-edited, truncated, wrong file): refuse to patch; never "fix up" hashes over unknown content.
- Old and new strings of different lengths: refuse (offsets would shift).
- A FIT hash node whose `algo` is not `sha256`, or an RSCE entry whose SHA-1 doesn't match: report it, don't silently skip it.
- The scope boots but **without** the marker (U-Boot fell back to `recovery` or ignored the edit): that's a distinct outcome, not a pass.

---

### Task 1: `bootimage` module — verify and same-length patch of a FIT boot image

**Files:**
- Create: `tools/freestar_recovery/bootimage.py`
- Create: `tools/tests/fitbuilder.py` (test utility: builds a minimal external-data FIT plus RSCE resource)
- Test: `tools/tests/test_bootimage.py`

**Interfaces:**
- Produces:
  - `@dataclass FitImage(name: str, data_position: int, data_size: int, hash_algo: str, hash_value_offset: int)`: offsets absolute in the file
  - `fit_images(img: bytes) -> dict[str, FitImage]`: parses the FIT header FDT (magic `0xd00dfeed` at 0); raises `ValueError` if not a FIT
  - `@dataclass RsceEntry(name: str, data_offset: int, size: int, sha1_offset: int)`: offsets relative to the resource blob; entries are 512-byte `ENTR` records after the `RSCE` header; name NUL-terminated from byte 4; block (`<I`) at +260, size (`<I`) at +264; SHA-1 (20 bytes) at +224
  - `rsce_entries(res: bytes) -> list[RsceEntry]`
  - `verify_boot_image(img: bytes) -> list[str]`: problems (empty = OK): each FIT image's sha256 vs its `hash/value`; each RSCE entry's SHA-1; any non-sha256 hash algo is a problem
  - `patch_bootargs(img: bytes, old: bytes, new: bytes) -> bytes`: same-length replace in `fdt` and `rk-kernel.dtb`, updating the RSCE SHA-1 and the FIT `fdt` and `resource` sha256 values
  - CLI: `python -m freestar_recovery.bootimage verify IMG` (exit 0/1) and `python -m freestar_recovery.bootimage patch IN OUT --old S --new S`

- [ ] **Step 1: Write `tests/fitbuilder.py`.** `make_boot_image(dtb: bytes, kernel: bytes, logo: bytes, *, header_size: int = 0x600) -> bytes` emits an FDT header with `/images/{fdt,kernel,resource}` (each `data-position`, `data-size`, `hash { algo = "sha256"; value = <sha256> }`) and `/configurations/conf/signature` with no `value`, followed by the payloads at 512-aligned positions. The `resource` payload is `RSCE` + `ENTR` records for `rk-kernel.dtb` (= `dtb`) and `logo.bmp`, with SHA-1 at +224. It mirrors the real layout described in `docs/validation/secure-boot.md`.

- [ ] **Step 2: Write the failing tests** in `tests/test_bootimage.py`:
  - `test_fit_images_reads_positions_and_hashes`: on a built image, `fit_images()` has keys `{"fdt","kernel","resource"}`, positions/sizes match the builder, `hash_algo == "sha256"`.
  - `test_verify_clean_image`: `verify_boot_image(built) == []`.
  - `test_verify_detects_payload_change`: flip one kernel byte → one problem naming `kernel`.
  - `test_verify_detects_rsce_sha1_mismatch`: flip one byte inside the resource's dtb copy only → problems name `rk-kernel.dtb` and `resource`.
  - `test_patch_bootargs_roundtrip`: dtb containing `b"...0xff570000..."`; patch → `verify_boot_image(out) == []`; `b"0xFF570000"` appears twice and `b"0xff570000"` zero times; `len(out) == len(img)`; all differing bytes fall inside the two replaced spans, the RSCE SHA-1 field, and the `fdt` and `resource` hash values.
  - `test_patch_refuses_length_change`: `ValueError` matching `"same length"`.
  - `test_patch_refuses_extra_occurrence`: old string also present in `kernel` → `ValueError` matching `"exactly"`.
  - `test_patch_refuses_unverified_input`: corrupt kernel byte first → `ValueError` matching `"does not verify"`.
  - `test_cli_verify_exit_codes`: `main(["verify", path])` returns 0 on a clean image, 1 on a corrupt one.

- [ ] **Step 3: Run the tests; they fail** (module missing).
  Run: `cd tools && pytest -q tests/test_bootimage.py` → `ModuleNotFoundError` / failures.

- [ ] **Step 4: Implement `freestar_recovery/bootimage.py`** with the interfaces above. Read-only FDT walking only: hash values are fixed-size, so patching overwrites bytes in place and never re-serializes the FDT. `patch_bootargs` order: verify input (else `"does not verify"`) → length check → count occurrences in the whole file and per region (must be exactly 1 in `fdt` and 1 in `rk-kernel.dtb`, 2 total) → replace both → rewrite the RSCE SHA-1 → rewrite the `fdt` and `resource` sha256 values → assert `verify_boot_image(out) == []`.

- [ ] **Step 5: Run the tests; they pass. Run the full suite.**
  Run: `cd tools && pytest -q` → all pass (108 + new).

- [ ] **Step 6: Commit**
  ```bash
  git add tools/freestar_recovery/bootimage.py tools/tests/fitbuilder.py tools/tests/test_bootimage.py
  git commit -m "feat(boot): verify and same-length patch of FIT boot images"
  ```

### Task 2: Build the test image from stock and stage the restore bundle

**Files:** none in the repo; produces `~/seestar-secureboot-test/` (not committed: contains ZWO binaries).

**Interfaces:**
- Consumes: Task 1 CLI.
- Produces: `~/seestar-secureboot-test/boot-test.img` (+ `.sha256`), and `~/seestar-secureboot-test/stock-bundle/` (`manifest.json` + `boot.img` from the 2026-11-14 bundle).

- [ ] **Step 1: Fetch the stock bundle images.** Stream the NAS archive over SSH (the NAS has no zstd) and extract only `manifest.json` and `boot.img` into `stock-bundle/`:
  `ssh bguthro@nas 'cat /volume1/bguthro/Seestar/backup-2026-11-14/seestar-bk-ssh-20261114.tar.zst' | zstd -dc | tar -x -C ~/seestar-secureboot-test --strip-components=1 seestar-bk-ssh-20261114/manifest.json seestar-bk-ssh-20261114/boot.img`, then move both into `stock-bundle/`.
  Check: `shasum -a 256 stock-bundle/boot.img` = `b61262ba…dc8c`.
- [ ] **Step 2: Verify stock.** `python -m freestar_recovery.bootimage verify stock-bundle/boot.img` → exit 0, no problems. (If the stock image doesn't verify, stop: the layout assumptions are wrong.)
- [ ] **Step 3: Patch.** `python -m freestar_recovery.bootimage patch stock-bundle/boot.img boot-test.img --old 'earlycon=uart8250,mmio32,0xff570000' --new 'earlycon=uart8250,mmio32,0xFF570000'`, then `verify boot-test.img` → exit 0. Write `boot-test.img.sha256`.
- [ ] **Step 4: Inspect the diff.** `cmp -l stock-bundle/boot.img boot-test.img | wc -l` should be small: 4 marker bytes + 20 SHA-1 bytes + up to 64 sha256 bytes. List the differing offsets and confirm they fall in `fdt` (0x800…), the RSCE header/dtb (0x67a800…) and the FIT header (<0x600).
- [ ] **Step 5: Dry-run the restore path** while the scope is booted:
  `freestar-restore --bundle ~/seestar-secureboot-test/stock-bundle --targets boot --user pi --dry-run` → plan `boot` → `/dev/mmcblk0p3`, 67108864 bytes, no errors. (This confirms the partial bundle is accepted.)

### Task 3: Pre-flight on the device (read-only)

- [ ] **Step 1: Baseline.** `ssh pi@seestar.local 'cat /proc/cmdline'` contains `0xff570000` and not `0xFF570000`. Save it to `~/seestar-secureboot-test/cmdline-before.txt`.
- [ ] **Step 2: Live `boot` = stock.** `ssh pi@seestar.local 'sudo sha256sum /dev/disk/by-partuuid/43784a32-a03d-4ade-92c6-ede64ff9b794'` = `b61262ba…dc8c`, and `readlink -f` of that path = `/dev/mmcblk0p3`.
- [ ] **Step 3: Confirm the fallback tools.** `rkdeveloptool -v` works; the loader sha256 matches `~/seestar-loader/rv1126_loader_v1.16.111.bin.sha256`.

### Task 4: Flash the test image to `boot` (p3)

- [ ] **Step 1: Write** (the user approves this step explicitly before it runs):
  `ssh pi@seestar.local 'sudo dd of=/dev/disk/by-partuuid/43784a32-a03d-4ade-92c6-ede64ff9b794 bs=1M conv=fsync' < ~/seestar-secureboot-test/boot-test.img`
- [ ] **Step 2: Read back.** `ssh pi@seestar.local 'sudo sha256sum /dev/disk/by-partuuid/43784a32-…'` = sha256 of `boot-test.img`. On mismatch, restore stock (Task 6 Step 1) before anything else.

### Task 5: Boot and observe

- [ ] **Step 1: Reboot.** `ssh pi@seestar.local 'sudo reboot'` (USB-C left connected). Watch for up to 3 min for the `Seestar` volume or SSH.
- [ ] **Step 2: Classify the outcome:**
  - **A, boots with marker:** `/proc/cmdline` contains `0xFF570000`. → **Secure boot not enforced; U-Boot accepted a modified unsigned image.** Save `cmdline-after.txt`. Go to Task 6 (SSH restore).
  - **B, no boot** (nothing on USB or network after 3 min): U-Boot refused the image. → USB restore: battery out, hold reset, plug in USB-C, then `freestar-restore --bundle ~/seestar-secureboot-test/stock-bundle --targets boot --via usb --offline --i-understand-foreign-device --yes --loader ~/seestar-loader/rv1126_loader_v1.16.111.bin`; read back `rl 32768 131072` and compare the sha256 with stock; `rkdeveloptool rd`; battery in; power on. Then go to Task 6 Step 2.
  - **C, boots without marker:** the cmdline still shows `0xff570000`. U-Boot may have fallen back to `recovery` or rejected only the DTB. Record `/proc/cmdline`, `cat /proc/device-tree/chosen/bootargs`, and whether root is p6; do not conclude C1. Restore via Task 6 and investigate.

### Task 6: Return to stock

- [ ] **Step 1: Restore** (outcomes A and C): `freestar-restore --bundle ~/seestar-secureboot-test/stock-bundle --targets boot --user pi --yes`.
- [ ] **Step 2: Verify.** The on-device sha256 of p3 = `b61262ba…dc8c`. Reboot; the scope comes up and `/proc/cmdline` matches `cmdline-before.txt`.

### Task 7: Record the result

**Files:**
- Modify: `docs/validation/secure-boot.md`: rewrite "Current status" with the outcome (A/B/C), and add a dated section with the commands, hashes, and before/after cmdline.
- Modify: `docs/superpowers/specs/2026-11-13-freestar-design.md`: §3.3 heading/bullets, C1 row, R1 update, M2 (mark C1 resolved or not).

- [ ] **Step 1: Update both docs** with the observed outcome only; outcome C stays "unresolved".
- [ ] **Step 2: Commit and push**
  ```bash
  git add docs/validation/secure-boot.md docs/superpowers/specs/2026-11-13-freestar-design.md
  git commit -m "docs(secure-boot): on-device result of the modified boot.img test"
  git push origin main
  ```
- [ ] **Step 3: Clean up.** Delete `~/seestar-secureboot-test/boot-test.img` and the extracted stock bundle (the NAS keeps the source of truth).
