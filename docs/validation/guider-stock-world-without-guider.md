# Running the stock world without the stock guider (static, 2026-12-08)

Plan: `docs/superpowers/plans/2026-12-08-guider-daemon-evidence-and-spec.md`, Task 3. Sources: firmware v3.5.0 armhf
`asiair.sh` and `zwoair_daemon.sh` (read for research, nothing copied), the per-function decompile of the 32-bit
`zwoair_imager` and `zwoair_guider`, `os/overlay/usr/lib/freestar/stock-world.sh`, `docs/research/stock-host-contract.md`,
and read-only observations of the unit on a stock boot, 2026-12-08.

## Question

`freestar-guider` must own `/dev/ttyS3` and ports 4400, 4500, 4040, 4030, so the stock `zwoair_guider` must never run.
But the stock world has a watchdog that starts it. How do we keep the watchdog quiet and the stock imager happy?

## How the stock world starts and restarts the guider

READ (`zwoair_daemon.sh`, run as `pi` by `asiair.sh`): a `while [ 1 ]` loop, every 2 s:

- `if ! pgrep $guider_exec` (`zwoair_guider`): print `start guider`, `killall -9 indiserver`, then start
  `$script_path$guider_exec ${arg_gohome_horiz} &` and `unset arg_gohome_horiz`. Otherwise print `guider is running`.
- The same for `zwoair_imager` (and `zwoair_imager -a` when `has_wide_cam` is 1).
- `asiair.sh` line 99 sets `arg_gohome_horiz='-H'` once per boot; the loop unsets it after the first start. So only
  the **first** guider start of a boot gets `-H`; a restart after a crash does not.
- The guider's `main` (0x22e10) runs `getopt(argc, argv, "H")`; `H` sets `g_gohome_horiz = 1`, anything else logs
  `CheckOpt: Unknown opt`. No function reads the flag by name in the decompile, so what `-H` does afterwards is not
  established here (the name suggests "go home to the horizon on first connect").
- `pgrep` matches the process name (`comm`, at most 15 characters); `zwoair_guider` is 13.

Freestar runs this world as a chroot of stock p6 (`stock-world.sh`: bind mounts made with `bind()`, which are slave
binds; the world shares the host's network namespace; it ends in `chroot $W ... sudo -u pi /home/pi/ASIAIR/asiair.sh`).
No ZWO file is edited; a file is replaced only by a bind mount.

## What the stock imager does when 4400 is unavailable or answers differently

READ (imager 32-bit decompile):

- It connects to `localhost:4400` with `createTcpConnection` and retries. OBSERVED, stock boot: the imager's log has
  `connect localhost:4400` eight times, seven with `errno 111 Connection refused`, at start-up before the guider listens.
- On every (re)connect, `CbConnectGuider` (0x112c50): `GuiderSetCam` sends `speed_move_ratio`
  `{"cam_id":%d,"pix_scale":%g,"sel_wide_cam":%d}` with id 1228 and looks for the substring `"result":0`; then sends
  `scope_get_mode` (id 273) with a 10 s wait and looks for the substring `"result":"eq"`, which sets
  `g_mount_is_eqmode`, calls `reconcileStackExposureForMountMode` and `WritePowerLed`.
- `CheckGuiderConnect` (0x112d90) sends `get_connected` (id 458), waits up to 10 s, and counts the guider as
  connected only if the reply contains `"mount_name"`.
- `InitGuiderClient` (0x1102c0) registers for the guider events `MoveByAngle`, `GuideStarLostTooMuch`,
  `MountConnection`, `AutoOpenCamera` (and unregisters them on stop).
- **Consequence for the daemon:** these checks are lexical substring tests on the reply text. Replies must be compact
  JSON with the members `"result":0`, `"result":"eq"` and `"mount_name"` written exactly so (no space after the colon).

## Options

- **A. Bind our binary over `$W/home/pi/ASIAIR/bin/zwoair_guider`.** The stock watchdog then starts and supervises
  our daemon. It would run inside the chroot, with the world's `/dev` copy and no systemd ordering against the imager.
- **B. A neutral stub at that path, and `freestar-guider` as a host systemd unit** like the other daemons
  (`Type=notify`, `Before=freestar-stock-world.service`). The stub is a tiny shell script that ignores `-H` and
  sleeps; `pgrep zwoair_guider` finds it, so the watchdog never starts the real guider. systemd restarts our daemon.
- **C. Edit `zwoair_daemon.sh`.** Rejected: it edits a ZWO file, which this project does not do.
- **D. Let the stock guider start and kill it.** Rejected: a race, and it would hold the serial line first.

## Recommendation

**B.** It matches how every other Freestar daemon runs (host unit, ordered before the stock world, journald logs,
`READY=1` once the ports are bound) and keeps the stock world untouched except for one bind-mounted stub. The stub
must not open `/dev/ttyS3` and must keep running. The `-H` behaviour belongs to our daemon: the unit starts it with
a go-home flag on the first start of a boot only, using a marker in `/run` (tmpfs) so a restart in the same boot
does not repeat it, as the stock loop does. What the flag does is Task 7's first thing to find out.

What would disprove it: a stub whose `comm` is not `zwoair_guider` (the watchdog would start a second, real guider
every 2 s), or an imager that needs more of the guider than 4400 answers.

## Proof on the unit

Plan 4, Freestar boot, owner present: (1) exactly one process named `zwoair_guider`, and `/proc/<pid>/exe` of the
listener on 4400 is `freestar-guider`, not the stub; (2) the watchdog output shows `guider is running` and never
`start guider` after the first; (3) the imager's log shows `CbConnectGuider` succeeding (`eqmode=` line); (4) kill
`freestar-guider`: systemd restarts it and the imager reconnects; measure the gap; (5) no real `zwoair_guider` binary
ever runs (`pgrep -a` and `ps` over a full boot).

## Evidence

READ: `asiair.sh:99-100`; `zwoair_daemon.sh` lines 110-125 (guider), 127-133 (slave imager), 138-146 (imager), 154
(`sleep 2`); guider `main` 0x22e10 and `CheckOpt` 0x26b80; imager `CbConnectGuider` 0x112c50, `CheckGuiderConnect`
0x112d90, `InitGuiderClient` 0x1102c0, and `GuiderSetCam` (address not recorded). OBSERVED 2026-12-08, stock boot, read-only: `createTcpConnection`
log lines (hosts, errno and counts only), `ss -tlnp` (guider on 4030, 4040, 4400, 4500) and `ss -tnp` (one live
connection, the imager to 4400).

## Still unknown

- What `-H` does (when it is read, and whether it moves the mount at connect).
- Whether a shell-script stub gets `comm` equal to its file name (expected on Linux; INFERRED, proven in plan 4).
- How long the stock imager tolerates a missing or restarting guider, and what it shows the app meanwhile.
- Whether anything else in the stock world reaches the guider (the app does not dial 4400; the updater and file
  server were not checked).
