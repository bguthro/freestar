# Back up your Seestar S50 before installing Freestar

This guide takes you from a stock ZWO Seestar S50 to:

- **two** full, checked backups of its system, made two different ways:
  one over the network (SSH) and one over USB-C;
- proof that your scope's USB recovery mode works (the second backup is
  that proof);
- a second copy of both backups somewhere else;
- a **backup marker** on the scope, which Freestar's installer checks for.

Follow the steps in order. Every step says what to **Do**, what **You should
see**, and what to do **If not**. Commands are meant to be copied and pasted.
Replace anything in `<ANGLE BRACKETS>` with your own value.

Nothing in this guide changes your scope's software. The only writes to the
scope are the SSH key you add in step 2 and the small marker file in step 5.

## 1. Before you start

**Why:** if a Freestar install, or anything else, ever goes wrong, this backup
lets you put your scope back exactly as it is today, over USB-C, even if it
won't boot.

**You need:**

- A computer running **macOS or Linux**. (Windows isn't supported yet.)
- A **USB-C data cable**. Many charging cables carry no data. If step 7
  shows no device, the cable is the first suspect.
- **About 10 GB free**: about 2.2 GB for each backup, and as much again
  for the archive in step 8.
- **About an hour.** Most of it is waiting.
- Access to the Freestar repository on GitHub
  (`https://github.com/bguthro/freestar`).
- The scope **on and connected** to the same network as your computer
  (station mode, through the app), or your computer joined to the scope's
  own Wi-Fi.
- For step 7, you'll **take the battery out** and press the **reset
  button** on the bottom of the scope. Read step 7 before starting, so you
  know where they are.

Don't start an imaging session or a firmware update while you work through
this guide.

## 2. Get SSH access to the scope

**Do:**

1. Find the scope's address. Try `seestar.local` first. If that doesn't
   work, use the IP address the Seestar app shows for the scope. Below,
   `<HOST>` means whichever works.
2. If you don't have an SSH key yet, make one (press Enter at every
   question):
   ```sh
   ssh-keygen -t ed25519
   ```
3. Copy your key to the scope. When asked for a password, type the stock
   password `zwoasi2018`:
   ```sh
   ssh-copy-id pi@<HOST>
   ```
4. Check that it now logs in without asking for a password:
   ```sh
   ssh pi@<HOST> 'cat /etc/version; uname -r'
   ```

**You should see:** the last command prints two lines and asks for nothing.
The first line is something like `Seestar_v1.6 20230920`; the second is
`4.19.111`.

**If not:**
- `Could not resolve hostname`: `seestar.local` doesn't resolve on your
  network. Use the IP address from the app instead.
- `Connection refused` or a timeout: check that the scope is on and on your
  network, and try again in a minute.
- It still asks for a password: rerun `ssh-copy-id`.
- `Host key verification failed`: someone else's scope used this address
  before. Remove the old entry with `ssh-keygen -R <HOST>` and retry.
- `Permission denied` with the stock password: stop. Your scope's password
  differs from stock, and this guide can't help with that.

## 3. Install the tools

**Do:**

1. Check that you have Python 3.11 or newer:
   ```sh
   python3 --version
   ```
2. Install `zstd`, `git` and `rkdeveloptool`.
   - macOS, with [Homebrew](https://brew.sh). Homebrew has no
     `rkdeveloptool`, so it's built from Rockchip's source:
     ```sh
     brew install zstd git libusb pkgconf automake autoconf
     git clone https://github.com/rockchip-linux/rkdeveloptool.git ~/rkdeveloptool-src
     cd ~/rkdeveloptool-src && autoreconf -i && ./configure
     make CXXFLAGS="-g -O2 -Wno-vla-cxx-extension"
     sudo install -m 755 rkdeveloptool /usr/local/bin/
     cd ~
     ```
     (The extra `CXXFLAGS` are needed because current macOS compilers treat
     one construct in its source as an error.)
   - Debian or Ubuntu:
     ```sh
     sudo apt install zstd git rkdeveloptool python3-venv
     ```
     If your release has no `rkdeveloptool` package, build it from
     <https://github.com/rockchip-linux/rkdeveloptool> (its README has the
     steps).
3. Get Freestar and install its backup tools into their own Python
   environment:
   ```sh
   git clone https://github.com/bguthro/freestar.git ~/freestar
   python3 -m venv ~/freestar-venv
   ~/freestar-venv/bin/pip install -e ~/freestar/tools
   source ~/freestar-venv/bin/activate
   ```
   In any new terminal window later, run
   `source ~/freestar-venv/bin/activate` again first.
4. Check:
   ```sh
   freestar-backup --help | head -1
   rkdeveloptool -v
   zstd --version
   ```

**You should see:** `usage: freestar-backup …`, then `rkdeveloptool ver 1.32`
(or another version number), then a `zstd` version line.

**If not:**
- The `rkdeveloptool` build stops with `error:`: check that every Homebrew
  package above installed, then run the `make` line again. Report the first
  `error:` line if it still fails.
- `python3 --version` is older than 3.11: install a newer Python
  (Homebrew `python@3.13`, or your distribution's), then repeat item 3.
- `freestar-backup: command not found`: you skipped the `source …`
  line in this terminal.
- `git clone` asks for a password or says "not found": your GitHub account
  doesn't have access to the repository yet. Ask for access.

## 4. Get the USB loader

The scope's USB recovery mode needs a small Rockchip program, the
**loader**, which is downloaded into the scope's memory when used. It never
writes to the scope's storage. This step rebuilds it from Rockchip's public
files and checks it byte for byte.

**Do:**

```sh
~/freestar/tools/loader/build-rv1126-loader.sh ~/freestar-loader
```

**You should see:**

```
sha256 69fd1c0954705d65c9586596ea8d42624c5efb810757c924557773b036577fe2
OK: rv1126_loader_v1.16.111.bin
wrote …/freestar-loader/rv1126_loader_v1.16.111.bin
```

**If not:**
- `MISMATCH`: don't use the file. Run it once more. If it still says
  `MISMATCH`, stop and report the printed sha256.
- `git not found`, `rkdeveloptool not found` or `python3 not found`: go back
  to step 3.
- A `git clone` network error: check your internet connection and retry.

## 5. Take the SSH backup

This copies the scope's system partitions to `~/freestar-backup`,
compressed, and checks every image on the scope and again on your
computer. It leaves out the large partition that holds your astrophotos
(add `--include-data` if you want those too; it needs about 50 GB more).

**Do:**

```sh
freestar-backup --user pi --host <HOST> --out ~/freestar-backup --compress
```

It takes roughly 15 minutes over Wi-Fi (13 minutes on the reference unit).
Leave the scope alone while it runs, and don't use it between this step
and step 7, so the two backups capture the same system.

**You should see:** a few progress lines, possibly including
`WARNING: device file /boot/ASIAIR_Config.txt not present on this unit;
skipping`, which is normal on an S50. It ends with these two lines:

```
backup complete: …/freestar-backup/manifest.json
backup marker written: /home/pi/freestar/backup-marker.json
```

`~/freestar-backup` holds a `manifest.json` and a set of `.img.zst` files,
about 2.2 GB in all.

**If not:**
- `root not read-only; refusing inconsistent backup`: the scope's system is
  in an unusual state. Restart the scope and run the command again.
- `error: --compress needs the zstd command on PATH`: go back to step 3.
- `backup failed: …` or an SSH error part-way through (for example, Wi-Fi
  dropped): delete `~/freestar-backup` and run the command again. A failed
  backup never writes the marker.
- The backup completed, but writing the marker failed: the backup is still
  good. Run the command it printed (`freestar-backup --write-marker …`).

## 6. Check the backup

**Do:**

```sh
freestar-backup --verify-only ~/freestar-backup --deep
```

**You should see:** `OK: all images verified`.

**If not:** it lists each image that's wrong. Delete `~/freestar-backup`
and go back to step 5. If the second backup fails the check too, stop and
report the output: something is wrong with the disk you're saving to.

## 7. Take the USB backup (and prove recovery mode works)

This step makes your **second, independent backup**, over USB-C in the
scope's **Maskrom** mode, and keeps it.

- **Why a second one:** the SSH backup copies the `pi` partition (your
  settings and calibration) while the scope is running. Over USB nothing is
  running, so every partition is copied in a fully consistent state.
- **It also proves recovery works.** If your scope ever stops booting,
  recovery happens exactly this way. Doing it now, while everything works,
  proves that your scope, cable and computer can reach that mode.

It **only reads** from the scope.

**Do:**

1. Turn the scope off, and **take the battery out**.
2. Press and **hold the reset button** on the bottom of the scope. While
   holding it, plug the USB-C cable into the scope and your computer. Keep
   holding for about 5 seconds, then release. (USB powers the board. With
   the battery in, USB alone only charges it.)
3. Check that your computer sees it:
   ```sh
   rkdeveloptool ld
   ```
4. Take the USB backup. The tool switches the scope into Maskrom and loads
   the loader itself:
   ```sh
   freestar-backup --via usb --out ~/freestar-usb-backup --loader ~/freestar-loader/rv1126_loader_v1.16.111.bin --compress
   ```
5. Compare it with your SSH backup:
   ```sh
   python3 -c 'import json,sys; a,b=(json.load(open(p)) for p in sys.argv[1:]); s=lambda m:{p["name"]:p["sha256"] for p in m["partitions"]}; [print(n, "MATCH" if s(a)[n]==s(b).get(n) else "DIFFER") for n in ("uboot","boot","rootfs")]' ~/freestar-backup/manifest.json ~/freestar-usb-backup/manifest.json
   ```
6. Leave Maskrom, put the battery back, and start the scope:
   ```sh
   rkdeveloptool rd
   ```
   Unplug USB-C, reinstall the battery, and press the power button. The
   scope should start normally.
7. Check the USB backup the same way as step 6:
   ```sh
   freestar-backup --verify-only ~/freestar-usb-backup --deep
   ```

**You should see:**
- after item 3, a line ending in `Loader` or `Maskrom`, for example
  `DevNo=1	Vid=0x2207,Pid=0x110b,LocationID=…	Loader`;
- item 4 ends with `backup complete: …/freestar-usb-backup/manifest.json`. It
  takes about 6 minutes;
- item 5 prints `uboot MATCH`, `boot MATCH`, `rootfs MATCH`. (The `pi`
  partition isn't compared: it changes whenever the scope runs, which is
  why the USB copy of it is worth having);
- item 7 prints `OK: all images verified`.

**If not:**
- Item 3 prints `not found any devices!`: unplug, check that the battery is
  out, and repeat item 2, holding the button the whole time you plug in.
  Try another USB-C cable (a data cable) and another port on your
  computer, without a hub. If nothing shows after three tries, stop,
  reinstall the battery and start the scope normally, and report it. Don't
  go on to install Freestar.
- Item 4 fails: run `rkdeveloptool rd`, unplug, and start again from
  item 1. If it fails again, stop and report the output.
- Item 5 shows `DIFFER`: if you used the scope between step 5 and now,
  `rootfs` can differ. Otherwise stop and report it. Keep both backups.
- Item 7 lists a problem: delete `~/freestar-usb-backup` and repeat this
  step from item 1.
- **Never** run `freestar-restore` or any `rkdeveloptool` command other than
  the ones above during this step. Nothing here should write to the
  scope.

## 8. Keep a second copy of both backups

Two backups on one computer still aren't backups you can count on: one
disk failure loses both. Archive them together, store the archive on a
different disk or machine, and check it there.

**Do:**

1. Make the archive and its checksum, from your home folder (the checksum
   file must name the archive without a folder, or the check on the other
   machine fails):
   ```sh
   cd ~
   tar -cf - freestar-backup freestar-usb-backup | zstd -T0 -o freestar-backup.tar.zst
   shasum -a 256 freestar-backup.tar.zst > freestar-backup.tar.zst.sha256
   ```
   (On Linux, `sha256sum` works the same as `shasum -a 256`.)
2. Copy both files to the other disk or machine, by whatever means you
   like (an external drive, `rsync` over SSH, …).
3. **On that other disk or machine**, in the folder holding both files:
   ```sh
   shasum -a 256 -c freestar-backup.tar.zst.sha256
   ```

**You should see:** `freestar-backup.tar.zst: OK`.

**If not:**
- `FAILED open or read`: the checksum file names a folder. Make it again
  exactly as in item 1, from `~`.
- `FAILED`: the copy is damaged. Copy it again. If it still fails, copy it
  a different way.
Copies over SMB (Windows file sharing) have silently corrupted large files
before, which is why this check exists.

## 9. Check the backup marker

The marker is a small file the backup tool left on the scope in step 5. It
records your backup's checksums. Freestar's installer refuses to run unless
the marker matches your scope, so nobody installs without a backup of that
exact scope.

**Do:**

```sh
ssh pi@<HOST> cat /home/pi/freestar/backup-marker.json
```

**You should see:** a short JSON file with `"format": 1`, a
`"manifest_sha256"`, a `"unit_id"` (a hash identifying your scope's storage
chip), and a `"partitions"` list including `"boot"` and `"rootfs"`.

**If not:**
- `No such file or directory`: the marker was never written (for example,
  if you made your backup over USB only). Write it from your checked
  backup:
  ```sh
  freestar-backup --write-marker ~/freestar-backup --user pi --host <HOST>
  ```
  It checks the whole backup again first, and refuses if the backup came
  from a different scope. Then it prints
  `backup marker written: /home/pi/freestar/backup-marker.json`.
- SSH fails: see step 2.

You're done. Keep both backups, and the second copy, for as long as you run
Freestar.

## 10. For AI agents following this guide

If you're an AI agent helping someone through this guide:

- Run the steps in order. Don't skip the checks.
- Compare each result with **You should see**. If it doesn't match, and the
  **If not** advice doesn't fix it, **stop** and tell the person what you
  saw. Don't improvise a fix.
- **Never** run `freestar-restore`. The only `rkdeveloptool` commands you
  may type are `ld`, `rd` and `-v`, exactly as the steps show them. Never
  type `rkdeveloptool` `wl`, `wlx`, `ul`, `ef`, `db` or `rd 3` yourself, with
  any file, including the loader: `freestar-backup --via usb` does the only
  `db` needed, and `ul`/`wl` write the scope's storage. Never write to the
  scope's partitions, and never use `dd` on the scope.
- Every physical action is the person's: the battery, the reset button, the
  cable, the power button. Tell them exactly what to do, then wait for them
  to say it's done.
- Don't delete `~/freestar-backup`, `~/freestar-usb-backup` or the second
  copy, except where steps 5–7 say to after a failed backup.
- Don't put the scope's password, SSH keys, or the backup files anywhere
  except where this guide says.
