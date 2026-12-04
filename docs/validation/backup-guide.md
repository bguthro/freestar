# Backup guide walkthrough (2026-12-04)

The backup guide ([`docs/guides/backup.md`](../guides/backup.md)) was
followed literally on the owner's S50, from a fresh shell, into fresh
directories, using a fresh clone of the repository. This was plan P1,
Task 4 (`docs/superpowers/plans/2026-12-04-freestar-p1-backup-guide.md`).

Labels follow [the driver-spec convention](../specs/drivers/README.md).

## Unit

Stock firmware `Seestar_v1.6 20230920` (app 7.75), kernel `4.19.111`,
reached as `seestar.local` (OBSERVED). The boot hooks from the camera tests
had been uninstalled earlier the same day.

## Results, step by step

The guide's numbering at the time of the walk is given first; the guide was
then restructured (see "Changes made to the guide").

| step | result | notes |
|---|---|---|
| 1 Before you start | n/a | |
| 2 SSH access | **pass** | `cat /etc/version; uname -r` printed both lines with no prompt. The key was already installed, so `ssh-copy-id` wasn't exercised. |
| 3 Install the tools | **fail, then fixed** | `brew install rkdeveloptool`: Homebrew has no such formula. The guide now builds it from source (below), and that build was tested. Clone, venv, `pip install -e`, and the three checks passed (Python 3.15.2, `rkdeveloptool ver 1.32`, zstd 1.6.0). |
| 4 Loader | **pass** | Output exactly as in the guide, `OK`, in 2.3 s. Identical (`cmp`) to the loader used since 2026-12-02. |
| 5 SSH backup | **pass** | 804 s (13.4 min) over Wi-Fi; bundle 2.2 GB with `--compress`. Ended with `backup complete: …` and `backup marker written: /home/pi/freestar/backup-marker.json`. One line not in the guide: `WARNING: device file /boot/ASIAIR_Config.txt not present on this unit; skipping` (harmless on an S50; now in the guide). |
| 6 Check | **pass** | `OK: all images verified`, `--deep`, 21 s. |
| 7 Second copy | **pass, but not as written** | The walk made the `.sha256` from inside the archive's folder (a bare file name), copied both files to the NAS with `rsync` over SSH, and `-c` on the NAS printed `freestar-backup.tar.zst: OK`. The guide's own line (`shasum -a 256 ~/freestar-backup.tar.zst > …`) stores an absolute path and would have failed on the NAS with `FAILED open or read`. That was found in the final review and fixed (below). |
| 8 USB rehearsal | **not walked on the unit** (owner's decision) | See below. |
| 9 Marker | **pass** | Present on the scope; contents below. |

### Step 8 (USB): what was checked instead

The owner chose not to repeat the physical sequence (battery out, reset
button, USB-C).

**Already proven on this unit, 2026-12-02**
(`docs/validation/backup-recovery-validation.md`):
- that exact sequence;
- Maskrom entry, and the same loader;
- a full `--via usb` backup with this tool (since renamed, with no code
  change), whose images matched the SSH backup;
- a real restore of a broken `rootfs` from it.

**What was new in step 8** was the comparison command. It was run
byte-for-byte as written in the guide, against the manifests of the owner's
NAS backups: SSH 2026-11-14 and USB 2026-12-02 (OBSERVED):

```
uboot MATCH
boot MATCH
rootfs MATCH
```

With the `boot` hash deliberately corrupted, it printed `boot DIFFER`.

**Not covered here:** the exact wording of step 8 (now step 7), and
`--compress` with `--via usb`. The first tester who follows the guide is
the live test of both.

### The marker (step 9)

Read back from the scope with `ssh pi@seestar.local cat
/home/pi/freestar/backup-marker.json` (OBSERVED):

```json
{
  "acquisition": "ssh",
  "created_at": "2026-12-04T21:30:38+00:00",
  "format": 1,
  "manifest_sha256": "191137b64398b5721dfad4568df75bd825905bb4f0e82499811db3ac52bef507",
  "partitions": {
    "boot": "b61262ba5b910857889b9081378fca3209e330289b815a76213f84489e11dc8c",
    "misc": "0558d40dd3a4416856d6798a693e36bb580a056691dd550cb1f9e08fceb04820",
    "pi": "a9e8d3c7be9995b73cdcf0a3392189c99bc8d2f48c0af593154a53e6c8ffae54",
    "recovery": "00e46300780764dd0fe2ec0bf25952a66a0b0acead434bdf5b5eb5288d8aafa4",
    "rootfs": "9716ba0562838d371c6aa812e2b784213b9745a29abd03b093560bafb40399be",
    "uboot": "2c7664151d8788cc4413617f379a6792dc0a469e3172a2c161b379d1fbf70fb0"
  },
  "tool_version": "0.1.0"
}
```

- `manifest_sha256` equals the sha256 of the bundle's `manifest.json`.
- `boot` and `uboot` equal the 2026-11-14 reference backup (`b61262ba…`,
  `2c766415…`): still stock.
- **`rootfs` differs from 2026-11-14** (`32219027…` then). That's expected:
  the boot-hook install and uninstall (2026-12-04) remounted the root
  read-write and rewrote `/etc/rc.local`. The original contents came back
  (sha256 checked at the time), but the filesystem's metadata didn't. This
  backup, not 2026-11-14's, is the one that matches the unit today. It's
  the second copy on the NAS: `backup-2026-12-04-walk/` (SSH bundle only;
  it predates the two-backup structure).

## Changes made to the guide

1. **Step 3, macOS:** Homebrew has no `rkdeveloptool`. It's now built from
   `rockchip-linux/rkdeveloptool`:
   - `brew install libusb pkgconf automake autoconf`;
   - `autoreconf -i && ./configure`;
   - `make CXXFLAGS="-g -O2 -Wno-vla-cxx-extension"`, because current
     clang rejects two variable-length arrays under the project's
     `-Werror`.

   Tested at commit `304f073`: `rkdeveloptool ver 1.32`.
2. **Step 5:** names the harmless `ASIAIR_Config.txt` warning and gives the
   observed time (about 13 minutes).
3. **Two backups, both kept (owner, 2026-12-04).** The USB step is no longer
   a check that gets deleted: it's a second, independent backup.
   - **Why:** SSH copies `pi` (p5) while it's mounted read-write, so a write
     during the copy could make it inconsistent. Over USB nothing is
     mounted, while SSH adds an on-device hash.
   - **The new order:** SSH backup (5), check (6), USB backup (7), archive
     **both** to a second place (8), marker (9).
   - **No re-walk was needed:** the commands for steps 5, 6 and 9 are
     unchanged. Step 8's archive command differs only by naming the second
     directory.

4. **Final review fixes (2026-12-04):**
   - Step 8's checksum file now names the archive without a folder, from
     `~`.
   - The AI-agent rules now allow only `rkdeveloptool ld`, `rd` and `-v`.
     The earlier wording could be read as allowing `ul`/`wl` with the
     loader, which writes flash.
   - The marker now carries `unit_id`, a hash of the eMMC CID, so it
     identifies the scope. `--write-marker` refuses a bundle from another
     scope. The marker written during this walk predates `unit_id`;
     rewriting it is part of P4's set-up, or can be done now with
     `--write-marker`.

## Left on the owner's machine

Nothing: `~/freestar-walk/` (about 4.4 GB) was deleted at the owner's
request after the archive was confirmed on the NAS.
