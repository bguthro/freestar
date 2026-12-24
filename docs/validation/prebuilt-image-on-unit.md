# A prebuilt image from GitHub Actions on the unit

2026-12-24, indoors, arm closed. Build: `0.3.1-919-g4a0e663`, from the image workflow on pull request 10 (label `build`), downloaded with
`gh run download`. Installed as README "Try a prebuilt build" says, on a scope that already ran Freestar:

- `shasum -a 256 -c SHA256SUMS` OK; the boot image made from the scope's own stock `boot.img` and the downloaded `zImage`.
- `sudo freestar stock`, then `os/dev/install-dev.sh HOST root --flash-boot boot-freestar.img` (p3 read back OK), one armed boot.
- Booted and confirmed (`tries: 0`); no failed unit; `/`, `/etc` and the sudoers file owned by root, `sudo` works.
- Enabled, hand-over on: camerad, stackd and viewd active; `spec_shapes.py control` 25 checked, 0 problems, with a short star view; viewd used
  the hardware H.264 encoder.

The hand-over refuses until `/home/pi/freestar/enabled` exists, so it comes after README step 8.

**Not covered:** a first install on a scope that never ran Freestar; imaging under the sky.
