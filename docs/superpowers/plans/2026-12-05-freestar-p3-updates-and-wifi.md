# Freestar P3: updates, rollback, and Wi-Fi from source, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a Freestar scope installs a signed Freestar release over ZWO's own
OTA channel, boots it, confirms it, and rolls back on its own if the release
doesn't confirm. There is also a rollback command. A genuine ZWO package is
refused. The Wi-Fi driver (`bcmdhd`) is built from public source, and the
Wi-Fi/BT firmware is fetched from a pinned public manifest. Both are tried
one boot at a time against the unit's own copies.

**Architecture (still P2's development layout; owner's decisions
2026-12-05):**
- **Stock p6 stays intact.** Freestar lives in `p6:/freestar/`. The final
  layout (a reformatted p6, `stock-world.sqfs`) remains P4's job.
- **Freestar boots by default once enabled.** A persistent flag on p5,
  `/home/pi/freestar/enabled`, makes every boot try Freestar. A **boot
  counter** in `p6:/freestar/tries` guards it:
  - every Freestar attempt adds 1 before anything else;
  - `freestar-confirm.service` clears it once the stock world and the
    network are up;
  - **N = 2:** after two unconfirmed boots of a *new* release, the
    initramfs rolls back to the previous release. After two unconfirmed
    boots of a confirmed release, it boots stock and leaves a log line.
  P2's one-shot `boot-freestar` flag still works, for development.
- **Rollback command:** `freestar rollback` switches to the previous
  release (root, overlay and kernel). `freestar stock` turns the flag off
  and reboots to stock.
- **Releases carry our kernel (a zImage with the initramfs embedded) and
  the root, never a `boot.img`.** The scope builds its own boot image: the
  unit's current p3 with only the kernel payload replaced
  (`bootimage.replace`). So a published release holds no ZWO DTB or
  resource, which settles the anti-goal (spec §2) and P2's note. This
  deviates from spec §7.1, whose `boot.img` payload this replaces.
- **The update path is spec §7.2, with host stand-ins in the stock world's
  RAM layer, as in P2:**
  1. an `openssl` shim accepts a Freestar trailer and passes everything
     else to the real `openssl`;
  2. a `run_update_pack.sh` forwarder hands the package to the host;
  3. the host **gate** verifies the Ed25519 signature and every payload
     hash, and classifies the package;
  4. the host **installer** installs a Freestar release; a ZWO package is
     refused.
  The shim and forwarder are never written to a ZWO file. Where the path
  is on stock p6, they go in the world's RAM layer. `run_update_pack.sh`
  is on p5 (`/home/pi/ASIAIR/bin/`, stock-host-contract §2), so there it's
  a **per-file bind mount inside the world**. The world's `/home/pi` is a
  slave bind, so the mount never reaches the host or p5. Stock never sees
  either. No bootstrap package is needed on a Freestar scope;
  that's P4.
- **Host-side update code is Python 3**, from Debian 13 (`python3`,
  `python3-cryptography`). It lives in `os/update/freestar_update/`, is
  installed into the image, and is tested on the Mac like the rest.

**Tech stack:** POSIX sh + BusyBox (initramfs); Python 3.13 (host tools,
`cryptography` for Ed25519); Debian 13 armhf via `mmdebstrap`; systemd; the
existing kernel containers; pytest.

**Spec:** `docs/superpowers/specs/2026-12-04-userspace-os-design.md`, §5.1
(modules, firmware), §5.2, §7.1, §7.2, §8 and §9. The milestone is
"updates and rollback" (§10), in the development layout above.

## The plan series

| plan | delivers |
|---|---|
| P1 | backup guide, backup marker, loader script (done) |
| P2 | a Freestar root boots from a folder on stock p6; ZWO's daemons in a stock world; `seestar_alp` parity (done) |
| **P3 (this)** | signed releases over ZWO's OTA channel; the gate; boot counter, automatic and manual rollback; `bcmdhd` from source; the Wi-Fi firmware manifest; P2's leftovers |
| P4 | the bootstrap package and first install from stock (final p6 layout, `stock-world.sqfs`) |
| P5 | the ZWO-package override (modes 1 and 2) |

## Global constraints

- **Never write OTP/efuse. Never write `uboot` (p1).** P3 writes only:
  - **p3**, with a boot image built on the scope from its own current p3,
    always read back by sha256. Writers: the installer, `freestar
    rollback`, and the initramfs's automatic rollback. The device is always
    checked by `PARTNAME=boot`. The stock restore is unchanged:
    `b61262ba5b910857889b9081378fca3209e330289b815a76213f84489e11dc8c`.
  - **`p6:/freestar/`**, and nothing else on p6.
  - **`/home/pi/freestar/`** on p5. Also `/home/pi/wpa_supplicant.conf`,
    but only through Task 9's write-back, only in a form stock's
    `wpa_supplicant` reads, and with the previous file kept.
- **Owner present and approving** for every on-unit step: every flash,
  enable, install, power cycle and induced failure.
- **No ZWO binary is committed, built into an image, or published.**
  Releases carry no `boot.img`. Wi-Fi firmware comes only from the public,
  pinned manifest (Task 11). `galcore` and the stock world still come from
  the unit at run time.
- **Clean room (D4):** implementers never read `~/dev/firmware/**`,
  `~/Development/firmware/**`, `drivers_decompiled`, ZWO `.ko` files or REA
  output.
  - ZWO-written scripts on the unit, and the updater research docs in the
    owner's `seestar-api-research` repo, are read **only in Task 1**, by a
    researcher. Later tasks cite `docs/research/update-path-contract.md`.
  - Runtime observation is allowed for anyone: `/sys/module/*/parameters`,
    `dmesg`, file hashes.
- **Never patch ZWO's files.** The stand-ins live only in the stock world's
  tmpfs upper layer, which is gone at every stop.
- **Ed25519 release key:** the private key never enters the repo or an
  image. It's generated once by `freestar-release keygen` into
  `~/.config/freestar/release-key.pem` (mode 0600; the owner backs it up).
  The public key is committed at `os/overlay/usr/share/freestar/release-key.pub`.
- **Size:** `root.sqfs` ≤ 400 MiB (`size_gate`), and a package ≤ 416 MiB
  (the root, plus at most 16 MiB of zImage and metadata). The upload sits
  in the 876 MB `/tmp`, and the gate extracts to p6, never `/tmp`. So
  `/tmp` holds one package at most, about 436 MB with ZWO's own use.
  The gate refuses a package over 416 MiB.
- No home paths or serial numbers in committed docs. Evidence labels:
  READ / OBSERVED (date) / INFERRED / DOC / unresolved.
- Commit and push directly to `main`. Commit trailer, exactly:
  ```
  Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_01VrJF2bf1Rxr9UmxmVEEKmF
  ```
- Tests: `cd tools && uv run --python 3.13 --with pytest --with cryptography
  python -m pytest -q` (508 pass before P3). New tests live in
  `tools/tests/`.

## Shared names (every task uses these)

**`p6:/freestar/`** (the host sees it at `/run/freestar/system`):

| path | meaning |
|---|---|
| `roots/<v>.sqfs` | root image of release `<v>` |
| `roots/<v>.boot.img` | the p3 image that boots `<v>` (kept for rollback) |
| `current`, `previous` | one line each: a version. Replaced by atomic rename only |
| `pending` | exists while `current` is unconfirmed (a new release) |
| `tries` | integer, unconfirmed Freestar attempts of `current` |
| `overlays/<v>/{upper,work}` | release `<v>`'s writable layer. A new release starts empty; P2's `overlay/` migrates to `overlays/<current>/` |
| `log` | the last 200 lines from the gate, installer, rollback and initramfs |

**p5, `/home/pi/freestar/`:**
- `enabled`: boot Freestar by default.
- `boot-freestar`: one shot, as in P2.
- `try-open`: one shot; one module name per line, from `bcmdhd`,
  `wifi-firmware`, `ak09915`.
- `boot.log`: as in P2.

**Version strings:** `<YYYYMMDD>-<sha7>`, taken from the commit's date
(`git show -s --format=%cd --date=format:%Y%m%d`) and not the build date.
So rebuilding a commit gives the same bytes (Task 4). A dirty tree adds
`-dirty`, and `build.sh` refuses to package a dirty tree as a release.

**Package:** `freestar-<v>.iscope.sign`, in ZWO's format (Task 1 confirms
the details):
- a bzip2 tar holding `manifest.json`, `manifest.sig`, `zImage`,
  `root.sqfs`, and `update_package.sh` (a stub that refuses to run on
  stock);
- then a 128-byte trailer: `FREESTAR-RELEASE-1`, padded with NUL bytes.

`manifest.json` holds `{"format":1, "version", "model":"Seestar S50",
"arch":"armhf", "kernel_release":"4.19.111", "files":{name: sha256}}`.

## Review focus

1. **Power loss at any point in an install leaves a bootable scope.** The
   order is: root copied and verified; old p3 saved; new p3 written and
   read back; then `previous` and `current` renamed; then `pending` set.
   The one gap, a torn p3 write, is the Maskrom floor (spec §7.2.5). *Test:*
   `test_install_is_ordered_and_resumable`, which interrupts after each step
   and asserts the state the initramfs would boot.
2. **A release that never confirms can't trap the scope.** That covers a
   hang, no network, or a stock world that won't start.
   - A new release rolls back after 2 boots.
   - A confirmed release that starts failing falls back to stock after 2.
   - A rollback whose saved p3 is missing or bad boots stock instead of
     writing it.
   *Test:* `test_init_boot_counter_paths`, parametrised over these.
3. **A tampered, truncated, wrong-model or oversized package is refused
   before p3 or p6 changes.** *Test:* `test_gate_refuses_before_any_write`,
   over: a bad signature, a payload hash mismatch, a missing file, model
   "Seestar S30", arch arm64, over 400 MiB, an unknown key, and a trailer
   with no tar.
4. **A genuine ZWO package is never run on a Freestar scope (A3)**,
   neither in part nor by `update_package.sh`. The client gets a failure;
   the log says why. *Test:* `test_zwo_package_is_refused`, using a
   fixture laid out as Task 1 records ZWO's packages, with no ZWO code in
   it.
5. **The Wi-Fi write-back never yields a file stock can't parse, and never
   drops a network.** Inputs: several networks; hex `psk`; quoted values
   containing `=`, `#` or `}`; comments; `mesh_fwding=1`; an unknown
   global; **and p5 edited by ZWO's script after the boot-time copy.**
   *Test:* `test_wpa_writeback_cases`, including
   `test_writeback_never_drops_a_p5_network`.

---

### Task 1: Research note, the update path and Wi-Fi (researcher, read-only on the unit)

**Files:** Create `docs/research/update-path-contract.md`. Append
`docs/superpowers/specs/2026-12-04-userspace-os-design.md` §7.5 note (below).

**Interfaces:** Produces the facts Tasks 5–7 and 10–11 cite. Every fact is
labelled.

- [ ] **Step 1: The OTA path.** Record:
  - how `zwoair_updater` receives a file: ports, upload path, required
    file name, size limits;
  - how it splits the tar from the trailer;
  - the exact `openssl` command line and `PATH` it uses, and what output
    or exit status it treats as success;
  - how it runs `run_update_pack.sh`: path, arguments, user, working
    directory;
  - what the client sees on success and on failure;
  - the layout of a ZWO package's tar, by file names only;
  - **for every file the stand-ins replace or the updater `exec`s (its
    `openssl` lookup and `run_update_pack.sh`): its full path, the
    partition it lives on (p5 or p6), and the user it runs as.**

  Sources: ZWO's scripts on the unit; seestar-api-research's
  `docs/creating-signed-iscope.md` and
  `docs/firmware/v3.2.0_7.75/zwoair_updater.md` (DOC); the reference
  packages `openssl-alwaysverify` and `my-update`; and how to deliver a
  package with `scripts/install_firmware.py` (exact command).
- [ ] **Step 2: Wi-Fi facts, by runtime observation on stock.**
  - `bcmdhd`'s version banner (`dmesg`) and `/sys/module/bcmdhd/parameters/*`;
  - the firmware and nvram file names it loads, and their sha256;
  - the BT `.hcd` name and its sha256, and which process loads it;
  - stock's `wpa_supplicant -v`;
  - **who writes Wi-Fi changes**: when a network is added, does ZWO's
    script edit `/home/pi/wpa_supplicant.conf` directly, call `wpa_cli`
    (`save_config`), or both? Which services does it restart afterwards?
- [ ] **Step 3: Public sources.**
  - the `bcmdhd` 101.10.361.x tree: repository URL, commit, licence, and
    the build options for RV1126 + AP6256 (SDIO, OOB interrupt, the
    firmware-path parameters);
  - for each firmware file, a public URL, its licence, and whether its
    sha256 matches the unit's.

  A mismatch is a fact to record, not a blocker.
- [ ] **Step 4: Spec note.** Under §7.5 mode 1, add: "Since P2 (owner,
  2026-12-05) the stock world sees p8's block node, for the USB-C export.
  A ZWO package in mode 1 can therefore write p8 (the owner's images), but
  no other partition."
- [ ] **Step 5: Commit** `docs(research): the update path and Wi-Fi contract`.

### Task 2: The boot state machine in the initramfs

**Files:** Modify `os/initramfs/init`. Test: `tools/tests/test_initramfs.py`
(extend its fakes: `dd`, `reboot`, a fake p3 file).

**Interfaces:** Consumes the shared names. Produces the boot behaviour
that Tasks 6 and 8 rely on:
- the initramfs reads `current`, `pending` and `tries`, and writes only
  `tries`, `current`/`previous` (on rollback), `pending`, `log` and p3;
- it boots `overlays/<current>/`;
- automatic rollback writes `roots/<previous>.boot.img` to p3, reads it
  back, swaps `current` and `previous`, removes `pending` and `tries`,
  logs `ROLLBACK <from> -> <to>`, then runs `reboot -f`.

- [ ] **Step 1: Write the failing tests.**
  - `test_init_enabled_boots_freestar_without_consuming`: with
    `enabled`, the flag is still there afterwards; `tries` goes 0→1 and is
    synced before the squashfs mount.
  - `test_init_boot_counter_paths` (Review focus 2), parametrised:
    - `pending` and `tries=2` with a good previous: p3 is written from
      `roots/<prev>.boot.img`, the log says `ROLLBACK`, `reboot -f` is
      called, and there's no `switch_root`;
    - `pending` and `tries=2` with no previous, or a saved boot image
      that's missing or fails read-back: stock boots, logged `FALLBACK
      unconfirmed`, and p3 is either untouched or left byte-identical;
    - no `pending` and `tries=2`: stock boots, logged `FALLBACK confirmed
      release failing`;
    - `tries=1`: Freestar boots and `tries` becomes 2;
    - the sticky case: no `pending` and `tries=2` boots stock every time
      until `tries` is removed. So `test_init_stock_fallback_recovery`
      checks that an absent or empty `tries` file counts as 0.
  - `test_init_uses_overlays_by_version`, plus a migration test: a P2
    `overlay/` with no `overlays/` becomes `overlays/<current>/`.
  - `test_init_unarmed_boots_stock` still passes: no `enabled` and no
    `boot-freestar` means stock, and p5 is never written.
- [ ] **Step 2: Run them.** Expected: the new tests FAIL; the P2 tests
  still pass.
- [ ] **Step 3: Implement.**
  - `enabled` sets `armed` without consuming anything. With `enabled`,
    p5 is still mounted read-only and remounted read-write only to append
    the log.
  - Read the counter after the p6 rw mount and before anything else. The
    read-back reuses P2 `install-remote.sh`'s `boot` logic, ported to sh.
- [ ] **Step 4: Run all initramfs tests.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(initramfs): boot counter, automatic rollback, per-release overlays`.

### Task 3: Unmount p6 cleanly at shutdown (P2 leftover)

**Files:** Modify `os/initramfs/init` and `os/initramfs/build.sh`. Create
`os/initramfs/shutdown`. Test: `tools/tests/test_initramfs.py`.

**Interfaces:** The initramfs copies BusyBox and `shutdown` into the new
root's `/run/initramfs/` before `switch_root`. systemd pivots there at
the end of shutdown and runs `/shutdown <verb>`.

- [ ] **Step 1: Write the failing tests.**
  - `test_init_installs_shutdown_pivot`: `/run/initramfs/shutdown` and
    `/run/initramfs/bin/busybox` exist in newroot before `switch_root`.
  - `test_shutdown_unmounts_p6_then_acts`, run with fakes and an
    `/oldroot` tree:
    1. unmount `/oldroot`'s mounts, deepest first;
    2. detach the loop device;
    3. remount `mnt/p6` read-only (and unmount it);
    4. `sync`;
    5. then `reboot -f`, `poweroff -f` or `halt -f`, from `$1`.

    Every umount failure is tolerated.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement** `os/initramfs/shutdown` (BusyBox sh), and add
  it to the initramfs file list.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(initramfs): shutdown pivot unmounts p6 cleanly`.

### Task 4: Release packages, the release key, reproducible builds

**Files:**
- Create: `os/update/freestar_update/{__init__,manifest,package}.py`,
  `os/update/freestar-release` (CLI), and
  `os/overlay/usr/share/freestar/release-key.pub` (once the owner runs
  keygen).
- Modify: `os/build.sh`: the version line, and whatever the
  double-build shows is nondeterministic. `os/build.conf`'s `SNAPSHOT` and
  `SOURCE_DATE_EPOCH` are already pinned.
- Create: `os/check-reproducible.sh`, which builds twice into separate
  output directories and compares sha256 of `root.sqfs` and the package.
- Test: `tools/tests/test_release_package.py`.

**Interfaces (Produces):**
- `manifest.Manifest(version: str, files: dict[str, str], model="Seestar
  S50", arch="armhf", kernel_release="4.19.111", format=1)`, with
  `.to_bytes()` (canonical JSON: sorted keys, no spaces, `\n`) and
  `Manifest.from_bytes(b)`.
- `manifest.sign(data: bytes, key_pem: bytes) -> bytes` and
  `manifest.verify(data, sig, pub_pem) -> bool`, both Ed25519.
- `package.TRAILER_MAGIC = b"FREESTAR-RELEASE-1"` and
  `package.TRAILER_LEN = 128`.
- `package.build(out_dir: Path, version, zimage: Path, root: Path,
  key_pem: bytes) -> Path`, which writes `freestar-<version>.iscope.sign`.
  The tar members are in a fixed order, with `mtime` = commit time,
  uid/gid 0, and mode 0644 (0755 for the stub).
- `package.split(path: Path) -> tuple[int, bytes]`: the tar's length in
  bytes (everything before the trailer) and the 128-byte trailer. Raises
  `ValueError` if the file is shorter than the trailer.
- CLI: `freestar-release keygen`, `freestar-release build --zimage …
  --root … --out …`, and `freestar-release verify PKG`.

- [ ] **Step 1: Write the failing tests.**
  - `test_manifest_roundtrip_and_canonical`;
  - `test_sign_verify_and_tamper`: one changed byte fails verification,
    and so does a different key;
  - `test_package_layout`: the trailer is exactly 128 bytes and starts
    with the magic; the tar holds the five members, in order; the
    manifest's hashes match the payloads;
  - `test_package_is_reproducible`: two builds give identical bytes;
  - `test_version_from_commit_date`: `os/build.sh` takes the date from
    `git show -s --format=%cd`, not `date -u`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** `update_package.sh` in the package:
  `echo "This is a Freestar release; it installs only on a Freestar scope."
  >&2; exit 1`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 4b: Root images, byte for byte (spec U1; P2 leftover).**
  1. Add `test_build_strips_nondeterministic_files`: the customize hook
     empties `/etc/machine-id` and removes:
     - `/var/lib/dbus/machine-id`;
     - the SSH host keys (they're made at first boot, as P2 already
       does);
     - `/var/cache/ldconfig/aux-cache`;
     - `/var/log/*`;
     - `/var/cache/apt/*.bin`;
     - `*.pyc`.

     `mksquashfs` gets `-all-time $SOURCE_DATE_EPOCH -mkfs-time
     $SOURCE_DATE_EPOCH -no-xattrs`, unless xattrs are needed; check that
     `getcap` finds none in the root first.
  2. Run it, and see it FAIL.
  3. Implement it, and see it PASS.
  4. Run `os/check-reproducible.sh`. Expected: identical sha256 twice. Any
     remaining difference is found with `diffoscope` on the two squashfs
     images, fixed, and given a line in the test. If something can't be
     fixed (for example, a package's postinst embeds a random value), it
     goes in `os/README.md` as a known gap, and the owner decides.
- [ ] **Step 5: Owner step.** Ask the owner to run `os/update/freestar-release
  keygen` and back up the key. Commit only the `.pub`.
- [ ] **Step 6: Commit** `feat(update): Freestar release packages, Ed25519 manifest`.

### Task 5: The gate (host): verify and classify

**Files:** Create `os/update/freestar_update/gate.py`. Test:
`tools/tests/test_gate.py`.

**Interfaces:**
- Consumes: Task 4's `split`, `Manifest` and `verify`.
- Produces:
  - `gate.check(pkg: Path, pub_pem: bytes, workdir: Path) -> Verdict`.
    `Verdict(kind: Literal["freestar","zwo","invalid"], reason: str,
    manifest: Manifest|None, extracted: dict[str, Path])`.
  - Extraction streams into `workdir` (on p6, see Task 6).
  - `kind="freestar"` only if every check passes.
  - A package with ZWO's layout (Task 1) and no `manifest.sig` is
    `"zwo"`. Anything else is `"invalid"`.

- [ ] **Step 1: Write the failing tests.**
  - `test_gate_accepts_a_good_release`;
  - `test_gate_refuses_before_any_write` (Review focus 3): for every bad
    input listed there, `kind != "freestar"`, and nothing outside
    `workdir` changed;
  - `test_zwo_package_is_refused` (Review focus 4): `kind == "zwo"`, and
    the package's `update_package.sh` is never executed (it's a fixture
    script that would create a marker file).
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** Use `tarfile` in streaming mode. Reject
  absolute paths, `..`, links and device members. Hash while extracting.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(update): the gate verifies and classifies packages`.

### Task 6: The installer (host)

**Files:** Create `os/update/freestar_update/{install,state,bootimage}.py`.
`bootimage.py` is a build-time copy of `tools/freestar_recovery/bootimage.py`.
Don't fork it: `os/build.sh` copies it in, and a test asserts the two are
the same. Test: `tools/tests/test_install.py`.

**Interfaces:**
- Consumes: a Task 5 `Verdict`.
- Produces:
  - `state.read(sysdir) -> State(current, previous, pending: bool,
    tries: int)`.
  - `state.write_current(sysdir, v)` and `state.write_previous(sysdir,
    v)`, each by a temp file, fsync, rename, then a directory fsync.
  - `install.install(verdict, sysdir: Path, p3: Path, sysfs: Path,
    reboot: Callable[[], None]) -> str`. The steps, in order (Review
    focus 1):
    1. space check: release size plus 50 MiB;
    2. `roots/.<v>.sqfs.tmp`, verified, then renamed to `roots/<v>.sqfs`;
    3. p3 read to `roots/<cur>.boot.img`, unless it's already there and
       verified;
    4. new image = `bootimage.replace(p3 bytes, kernel=zImage)`, saved as
       `roots/<v>.boot.img` and verified;
    5. that image written to p3 and read back (refuse unless the sysfs
       `PARTNAME` is `boot`);
    6. `previous` = cur, `current` = v, create `pending`, `tries` = 0;
    7. prune roots and overlays other than current and previous;
    8. schedule `reboot` in 10 s.
  - It writes `log` lines.
  - `install.rollback(sysdir, p3, sysfs, reboot)` is the same p3 logic,
    swapping current and previous. It's used by Task 8's CLI.

- [ ] **Step 1: Write the failing tests.**
  - `test_install_is_ordered_and_resumable` (Review focus 1): interrupt
    after each step (inject a failure), then assert the state would boot
    (the old release, or the new one, never half) and that a retry
    completes;
  - `test_install_builds_boot_image_from_unit_p3`: the result has the
    unit's fdt and resource unchanged, and our kernel;
  - `test_install_refuses_wrong_p3`, `test_install_refuses_no_space`;
  - `test_install_refuses_current_version`: `v == current` is refused
    before anything is written, because step 2 would replace the
    loop-mounted root. `v == previous` is allowed. It reuses the root
    file, but the overlay is always fresh and empty: the old one moves to
    `overlays/<v>.old/`, and prune removes it;
  - `test_prune_keeps_current_and_previous`;
  - `test_rollback_swaps_and_restores_p3`;
  - `test_bootimage_copy_is_identical`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(update): the installer, from the unit's own p3`.

### Task 7: The stock world's stand-ins and the update service

**Files:**
- Modify: `os/overlay/usr/lib/freestar/stock-world.sh`, and `os/build.sh`
  (install `freestar_update` to `/usr/lib/freestar/python/`, add
  `python3` and `python3-cryptography` to `packages.txt`).
- Create:
  - `os/overlay/usr/lib/freestar/world/openssl` (the shim);
  - `os/overlay/usr/lib/freestar/world/run_update_pack.sh` (the
    forwarder);
  - `os/overlay/usr/lib/freestar/update-request.sh`;
  - `os/overlay/etc/systemd/system/freestar-update.service`.
- Test: `tools/tests/test_update_path.py`.

**Interfaces:**
- **Consumes:** Task 1's paths and arguments, and `gate.check` plus
  `install.install`.
- **The shim:** if the signature file Task 1 names starts with
  `TRAILER_MAGIC`, it prints exactly what the updater treats as success
  and exits 0. Otherwise it `exec`s the real `openssl` with the same
  arguments.
- **The forwarder** writes the package path to
  `/run/freestar-update/request` (not under `/run/freestar`, which the
  world masks). It runs `systemctl start --wait freestar-update.service`,
  prints `/run/freestar-update/result`, and exits with its status.
- **The service** runs `python3 -m freestar_update.gate_main`: check, then
  install or refuse, writing `result` as its first line `0|1`, then a
  message. Its working directory is `/run/freestar/system/staging/`, never
  `/tmp`.
- `stock-world.sh mount` puts the shim and forwarder at the paths Task 1
  names:
  - a path on stock p6 is copied into the RAM upper;
  - a path under `/home/pi` (p5) gets a read-only `mount --bind` of our
    file onto that path **inside `$W`**. That happens after `/home/pi` is
    bound and made a slave.
  `stop` unmounts those binds first.
- The forwarder runs as the user Task 1 records (`pi`). It needs only
  `/run/freestar-update/` (group `netdev`, mode 2770) and a sudoers rule in
  the world for `systemctl start --wait freestar-update.service`, nothing
  else.

- [ ] **Step 1: Write the failing tests.**
  - `test_shim_accepts_freestar_trailer_only`: a real ZWO-style trailer is
    passed to a fake real `openssl` with the arguments unchanged;
  - `test_forwarder_round_trip`: with a fake `systemctl` that writes
    `result`, the exit status and message come back;
  - `test_world_mount_installs_stand_ins`: they land in `$W`. Nothing
    under `$STOCK` or the p5 bind source (`/home/pi`) changes: compare the
    sha256 of every file before and after `mount`/`stop`. After `stop`, no
    bind remains;
  - `test_update_service_unit`: `Type=oneshot`, the working directory on
    p6, and `TimeoutStartSec` ≥ 600.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(update): stand-ins route uploads to the host gate`.

### Task 8: Confirmation and the `freestar` command

**Files:** Create `os/update/freestar_update/cli.py`,
`os/overlay/usr/bin/freestar` (a wrapper), and
`os/overlay/etc/systemd/system/freestar-confirm.service`. Test:
`tools/tests/test_cli.py`.

**Interfaces:**
- `freestar status` prints current, previous, pending, tries, the mode
  (`enabled` / one-shot / stock), and the last 10 `log` lines.
- `freestar confirm` removes `pending`, sets `tries` = 0, and logs
  `CONFIRMED <v>`. It runs from the unit.
- `freestar rollback [--no-reboot]` calls `install.rollback`. It refuses
  if there's no previous, or if its boot image fails verification.
- `freestar stock` removes `/home/pi/freestar/enabled`, then reboots.
- `freestar-confirm.service` comes `After=` and `Requires=`
  `freestar-stock-world.service network-online.target`. `ExecStartPre`
  checks that `wlan0` or `uap0` has an IPv4 address.
- **Unconfirmed-boot watchdog (owner may veto at review):**
  `freestar-confirm-timeout.timer`, `OnBootSec=10min`, active only while
  `pending` exists. If `pending` is still there when it fires, it logs
  `UNCONFIRMED timeout` and runs `systemctl reboot`. That way a release
  that boots but never confirms rolls back without a power cycle: two
  reboots, about 20 minutes. A confirmed release that degrades is not
  rebooted; it falls to stock only across power cycles.
- **Getting out of the sticky stock fallback**, documented in
  `os/README.md`. Under stock, over SSH, run `sudo mount -o remount,rw /`,
  then `sudo rm /freestar/tries`, then `sudo mount -o remount,ro /`, then
  reboot. That's within `p6:/freestar/` only.

- [ ] **Step 1: Write the failing tests.**
  - `test_confirm_clears_counter`;
  - `test_rollback_refuses_without_previous`;
  - `test_stock_removes_flag`;
  - `test_status_output`;
  - `test_confirm_unit_requires_world_and_network`;
  - `test_confirm_timeout_reboots_only_when_pending`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(update): confirmation and the freestar command`.

### Task 9: Write Wi-Fi changes back to p5, in stock's form (P2 leftover)

**Files:** Create `os/update/freestar_update/wpa.py` and
`os/overlay/etc/systemd/system/freestar-wpa-writeback.{path,service}`.
Test: `tools/tests/test_wpa.py`.

**Interfaces:**
- `wpa.stock_form(text: str) -> str` keeps only the global keys
  `ctrl_interface`, `update_config`, `country` and `ap_scan`, and inside
  `network={}` only:
  - `ssid`, `scan_ssid`, `bssid`, `priority`, `psk`;
  - `key_mgmt`, `proto`, `pairwise`, `group`, `auth_alg`;
  - `id_str`, `disabled`, `ieee80211w`.

  Comments are dropped. Values are copied byte for byte.
  - Task 1's `wpa_supplicant -v` may narrow this list.
- `wpa.write_back(run_copy: Path, p5_file: Path, base: Path)` writes the
  stock form atomically. It keeps `/home/pi/freestar/wpa_supplicant.conf.prev`
  and does nothing if the content is unchanged. `base` is the p5 content
  at the time of the last copy, `/run/freestar/wpa_supplicant.conf.base`.
  - **If p5 changed since `base`** (ZWO's script edited it directly), the
    write-back merges by network block: the union, keyed by `ssid`, with
    p5's version winning on conflict. It never drops a p5 network.
- Two writers, one rule: P2's `wpa-conf.sh` becomes the `ExecStartPre` of
  `wpa_supplicant`, run on **every** start, not once per boot. It first
  writes back any pending `/run` change, then copies p5 to `/run` and to
  `base`. So `systemctl restart wpa_supplicant` from ZWO's script always
  sees its own edit.
- The path unit watches `/run/freestar/wpa_supplicant.conf`.

- [ ] **Step 1: Write the failing tests.**
  - `test_wpa_writeback_cases` (Review focus 5);
  - `test_writeback_is_atomic_and_keeps_prev`;
  - `test_no_write_when_unchanged`;
  - `test_writeback_never_drops_a_p5_network`: p5 gains network X after
    the copy, and `/run` gains network Y. Afterwards p5 has both;
  - `test_restart_recopies_p5`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** Parse by line. A value runs to the end of the
  line; a quoted value can contain `}`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5:** Update the P2 test `test_no_host_daemon_runs_on_a_p5_file`
  so the write-back service is the one allowed writer, named explicitly.
  Commit `feat(os): Wi-Fi changes are written back in stock's form`.

### Task 10: `bcmdhd` from source

**Files:**
- Create: `tools/kernel/build-bcmdhd.sh` (same shape as
  `build-zwo-drivers.sh`: a fixed build directory and a vermagic check),
  and `tools/kernel/bcmdhd.lock` (URL, commit, sha256 of the fetched
  tree).
- Modify: `os/build.sh`. Ours installs to
  `/usr/lib/freestar/modules/bcmdhd.ko`, **outside `/lib/modules`**, so
  depmod, `modprobe` and SDIO modalias matching can never pick it; only
  `insmod` by path loads it. Also modify
  `os/overlay/usr/lib/freestar/early-modules.sh`.
- Test: `tools/tests/test_bcmdhd.py`.

**Interfaces:** `early-modules.sh` reads `try-open` on p5. It removes the
file and syncs, then copies the list to `/run/freestar/try-open`. Then:
- with `bcmdhd` in the list, it `insmod`s `/usr/lib/freestar/modules/bcmdhd.ko`, with Task 1's
  parameters;
- otherwise, it loads stock's, as in P2.

- [ ] **Step 1: Write the failing tests.**
  - `test_try_open_is_one_shot`: consumed and synced before any `insmod`;
  - `test_early_modules_loads_open_bcmdhd_when_listed` and
    `test_early_modules_loads_stock_bcmdhd_otherwise`;
  - `test_bcmdhd_lock_pins_commit_and_hash`;
  - `test_bcmdhd_open_never_autoloads`: the built image's
    `modules.dep` and `modules.alias` don't mention our file. Nothing
    under `/lib/modules` has `modinfo -F name` = `bcmdhd`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** Build in the gcc6 container. The build fails
  unless the vermagic is `4.19.111 SMP preempt mod_unload ARMv7 p2v8`.
- [ ] **Step 4: Run** the tests and the build. Expected: PASS, and
  `out/p3/bcmdhd/bcmdhd.ko` exists.
- [ ] **Step 5: Commit** `feat(kernel): bcmdhd built from public source`.

### Task 11: The Wi-Fi/BT firmware manifest

**Files:** Create `os/firmware/manifest.txt` (one line per file: `name
sha256 licence url`) and `os/firmware/fetch.sh`. Modify `os/build.sh`
(fetch, verify, install to `/usr/lib/firmware/freestar-wifi/`) and
`early-modules.sh`. Change `/vendor/etc/firmware` to a symlink to
`/run/freestar/wifi-firmware`. Test: `tools/tests/test_firmware.py`.

**Interfaces:** `early-modules.sh` points `/run/freestar/wifi-firmware` at:
- `/usr/lib/firmware/freestar-wifi`, if `wifi-firmware` is in `try-open`;
- otherwise at stock p6's `lib/firmware`, as in P2.

- [ ] **Step 1: Write the failing tests.**
  - `test_manifest_lines_are_pinned`: every line has a 64-hex sha256, an
    https URL and a licence;
  - `test_fetch_refuses_hash_mismatch`, with a local file URL;
  - `test_firmware_link_follows_try_open`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** The build fails on any mismatch. Files whose
  sha256 matched the unit's (Task 1) are noted in the manifest as
  `# matches stock`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(os): Wi-Fi/BT firmware from a pinned public manifest`.

### Task 12: P2 review leftovers

**Files:** As named per item. Test: the matching test files.

- [ ] **Step 1: Write a failing test for each:**
  - `test_stock_world_needs_p8_mounted`: `freestar-stock-world.service`
    has `Requires=boot-Image.mount`, and `stock-world.sh` refuses unless
    `/boot/Image` is a mountpoint. That stops images landing on p6.
  - `test_stock_dev_skips_every_block_device_but_p8`: `copy_dev` filters
    by file type (`-b`), not only by name.
  - `test_init_honours_root_partuuid`: `root=PARTUUID=` on the cmdline is
    matched first, with `PARTNAME=rootfs` as the fallback; the wait gives
    up after 60 s and logs `FATAL`.
  - Fallback tests for a failing `/run` tmpfs mount and failing binds
    (`test_init_every_failure_falls_back_to_stock` cases).
  - `test_ak09915_try_open`: `camera-modules.sh` loads our `ak09915` only
    when it's in `/run/freestar/try-open`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the full suite. Expected: PASS.
- [ ] **Step 5: Commit** `fix(os): P2 review leftovers`.

### Task 13: On the unit (owner present)

- [ ] **Step 1: Baseline.** On stock, check the Wi-Fi file's hash and
  `get_device_state`. Then, over SSH:
  1. install release A's root and our boot image with the P2 dev tools;
  2. `touch /home/pi/freestar/enabled`;
  3. reboot.

  Expected: Freestar boots, `freestar status` shows A confirmed, and a
  second reboot is Freestar again with nothing armed.
- [ ] **Step 2: An OTA update.** Build release B, from a later commit than A, and deliver it with
  `install_firmware.py` (Task 1's command). Expected:
  - the client reports success;
  - the scope reboots into B, which confirms;
  - p3 holds the unit's own fdt and resource;
  - `previous` = A.
- [ ] **Step 3: Refusals.** Expected: each fails, logged, with p3 and p6
  unchanged:
  - a tampered B (one payload byte flipped, re-trailered);
  - a ZWO-layout fixture (no ZWO code).
- [ ] **Step 4: Automatic rollback.** Install release C (its own commit, on a scratch branch that is never pushed to main), built to fail
  confirmation: its confirm unit's `ExecStartPre` always fails. That's the
  only difference from B. With the owner's approval, power-cycle twice.
  Expected:
  - the log shows `ROLLBACK C -> B`;
  - the scope boots B;
  - stock was never needed.
- [ ] **Step 5: Manual rollback.** From B, run `freestar rollback`.
  Expected: A, confirmed. Then roll forward with an OTA of B.
- [ ] **Step 6: Wi-Fi.**
  1. Add a network under Freestar through `seestar_alp`'s Wi-Fi call, or
     `wpa_cli`. Expected: p5's file gains it in stock form.
  2. `freestar stock`. Expected: stock joins the home network.
  3. Back on Freestar, `try-open` `bcmdhd`, then `wifi-firmware`, each
     for one boot. Expected: the station and the AP up, `get_device_state`
     identical to stock, and the next boot back on the stock driver.
  4. `try-open` `ak09915`. Expected: the compass reads close to stock.
- [ ] **Step 7: Shutdown.** After a Freestar reboot, stock's next boot
  shows no `recovery required` for p6.
- [ ] **Step 8: End state, the owner's choice.** Either:
  - stay on Freestar (enabled); or
  - `freestar stock`, then restore stock p3 (`b61262ba…`, read back).
- [ ] **Step 9: Record** in `docs/validation/updates.md`. Update
  `os/README.md` (enable, `freestar` commands, delivering a release).
  Commit `docs(validation): Freestar updates and rollback on the S50`.

## Not in P3

- The bootstrap package for stock, first install, the final p6 layout and
  `stock-world.sqfs`: P4.
- Installing ZWO packages, modes 1 and 2: P5. P3 refuses them.
- Making the app report "up to date": that waits for the open updater.
- Containment hardening beyond Task 12 (`unshare -m`, dropping mknod and
  mount from the world): it's recorded, and P4 decides it with the final
  stock world.
