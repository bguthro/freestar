# Back up your Seestar S50 before installing Freestar

This guide takes you from a stock ZWO Seestar S50 to:

- a full, checked backup of its system on your computer;
- a second copy of that backup somewhere else;
- proof that your scope's USB recovery mode works;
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
- A **USB-C data cable**. Many charging cables carry no data. If step 8
  shows no device, the cable is the first suspect.
- **About 8 GB free** for the backup, plus as much again for the step 8
  check, which you can delete afterwards.
- **About an hour.** Most of it is waiting.
- Access to the Freestar repository on GitHub
  (`https://github.com/bguthro/freestar`).
- The scope **on and connected** to the same network as your computer
  (station mode, through the app), or your computer joined to the scope's
  own Wi-Fi.
- For step 8, you'll **take the battery out** and press the **reset
  button** on the bottom of the scope. Read step 8 before starting, so you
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

## 5. Take the backup

This copies the scope's system partitions to `~/freestar-backup`,
compressed, and checks every image on the scope and again on your
computer. It leaves out the large partition that holds your astrophotos
(add `--include-data` if you want those too; it needs about 50 GB more).

**Do:**

```sh
freestar-backup --user pi --host <HOST> --out ~/freestar-backup --compress
```

It takes roughly 15–40 minutes over Wi-Fi. Leave the scope alone while it
runs.

**You should see:** it ends with these two lines:

```
backup complete: …/freestar-backup/manifest.json
backup marker written: /home/pi/freestar/backup-marker.json
```

`~/freestar-backup` holds a `manifest.json` and a set of `.img.zst` files,
about 2.5 GB in all.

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

## 7. Keep a second copy

One copy on one computer isn't a backup you can count on. Make an archive,
store it on a different disk or machine, and check it there.

**Do:**

1. Make the archive and its checksum:
   ```sh
   tar -C ~ -cf - freestar-backup | zstd -T0 -o ~/freestar-backup.tar.zst
   shasum -a 256 ~/freestar-backup.tar.zst > ~/freestar-backup.tar.zst.sha256
   ```
   (On Linux, `sha256sum` works the same as `shasum -a 256`.)
2. Copy both files to the other disk or machine, by whatever means you
   like (an external drive, `rsync` over SSH, …).
3. **On that other disk or machine**, in the folder holding both files:
   ```sh
   shasum -a 256 -c freestar-backup.tar.zst.sha256
   ```

**You should see:** `freestar-backup.tar.zst: OK`.

**If not:** copy it again. If it still fails, copy it a different way.
Copies over SMB (Windows file sharing) have silently corrupted large files
before, which is why this check exists.

## 8. Rehearse USB recovery mode (read-only)

If your scope ever stops booting, recovery happens over USB-C in the
scope's **Maskrom** mode. This step proves now, while everything works,
that your scope, cable and computer can reach that mode. It **only
reads** from the scope: it takes a second backup over USB and compares it
with the first.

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
   freestar-backup --via usb --out ~/freestar-usb-check --loader ~/freestar-loader/rv1126_loader_v1.16.111.bin --compress
   ```
5. Compare it with your SSH backup:
   ```sh
   python3 -c 'import json,sys; a,b=(json.load(open(p)) for p in sys.argv[1:]); s=lambda m:{p["name"]:p["sha256"] for p in m["partitions"]}; [print(n, "MATCH" if s(a)[n]==s(b).get(n) else "DIFFER") for n in ("uboot","boot","rootfs")]' ~/freestar-backup/manifest.json ~/freestar-usb-check/manifest.json
   ```
6. Leave Maskrom, put the battery back, and start the scope:
   ```sh
   rkdeveloptool rd
   ```
   Unplug USB-C, reinstall the battery, and press the power button. The
   scope should start normally.
7. Once you've seen `MATCH` three times, delete the check copy:
   `rm -rf ~/freestar-usb-check`.

**You should see:**
- after item 3, a line ending in `Loader` or `Maskrom`, for example
  `DevNo=1	Vid=0x2207,Pid=0x110b,LocationID=…	Loader`;
- item 4 ends with `backup complete: …/freestar-usb-check/manifest.json`. It
  takes about 6 minutes;
- item 5 prints `uboot MATCH`, `boot MATCH`, `rootfs MATCH`.

**If not:**
- Item 3 prints `not found any devices!`: unplug, check that the battery is
  out, and repeat item 2, holding the button the whole time you plug in.
  Try another USB-C cable (a data cable) and another port on your
  computer, without a hub. If nothing shows after three tries, stop,
  reinstall the battery and start the scope normally, and report it. Don't
  go on to install Freestar.
- Item 4 fails: run `rkdeveloptool rd`, unplug, and start again from
  item 1. If it fails again, stop and report the output.
- Item 5 shows `DIFFER`: stop and report it. Keep both backups.
- **Never** run `freestar-restore` or any `rkdeveloptool` command other than
  the ones above during this rehearsal. Nothing here should write to the
  scope.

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
`"manifest_sha256"`, and a `"partitions"` list including `"boot"` and
`"rootfs"`.

**If not:**
- `No such file or directory`: the marker was never written (for example,
  if you made your backup over USB only). Write it from your checked
  backup:
  ```sh
  freestar-backup --write-marker ~/freestar-backup --user pi --host <HOST>
  ```
  It checks the whole backup again first, then prints
  `backup marker written: /home/pi/freestar/backup-marker.json`.
- SSH fails: see step 2.

You're done. Keep both copies of the backup for as long as you run
Freestar.

## 10. For AI agents following this guide

If you're an AI agent helping someone through this guide:

- Run the steps in order. Don't skip the checks.
- Compare each result with **You should see**. If it doesn't match, and the
  **If not** advice doesn't fix it, **stop** and tell the person what you
  saw. Don't improvise a fix.
- **Never** run `freestar-restore`, `rkdeveloptool wl`, `wlx`, `ef`, `ul`, or
  `db` with any file other than the loader that step 4 built and checked.
  Never write to the scope's partitions, and never use `dd` on the scope.
- Every physical action is the person's: the battery, the reset button, the
  cable, the power button. Tell them exactly what to do, then wait for them
  to say it's done.
- Don't delete `~/freestar-backup` or the second copy, except where step 5 or
  6 says to after a failed backup.
- Don't put the scope's password, SSH keys, or the backup files anywhere
  except where this guide says.
