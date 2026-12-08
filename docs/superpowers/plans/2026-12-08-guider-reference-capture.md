# Guider reference capture plan (read-only, stock boot)

Plan 1, Task 6. This is the checklist Task 7 runs. It records what the stock `zwoair_guider` does on the wire so the
`freestar-guider` spec and its host tests have a real reference. Nothing here changes the unit. It answers the open
questions of `docs/validation/guider-frame-source.md`, `docs/validation/guider-stock-world-without-guider.md` and
`docs/validation/guider-gaps-for-seestar-spec.md`.

## Preconditions (owner present)

- **Owner present** at the unit and at the keyboard, and has said "go" for this session. Nothing runs unattended.
- The unit is on a **stock boot** (root p6; `/boot/Image` mounted; the stock guider and imager running). Check:
  `cat /proc/cmdline` and `pgrep -a zwoair`. If the unit is on a Freestar boot, stop: the stock guider is not running.
- Do **not** open the Seestar app (it forces a firmware upgrade on a stock S50). The owner's chosen action in capture B
  uses the mount's own controls, or an app session they start and accept the risk of themselves; we never start it.
- No reboot, no kill of any process, no write to the unit's disk. Output goes to the host (stdout over ssh) or to
  `/tmp` on the unit, which is deleted at the end.
- The mount is parked or idle and the sky and surroundings are safe to move in, if capture B moves it.

## Tools on the unit

Checked read-only on 2026-12-08 (stock boot, armv7l): `strace` `/bin/strace`, `ss`, `nc`, `python3`, `busybox`, `gdb`,
`perf` exist; `tcpdump`, `socat`, `ltrace` do not.

- Capture uses `strace` (attach with `sudo strace -f -p <pid>`) filtered to `read`, `write`, `sendto`, `recvfrom`,
  `openat`, `ioctl` and `-s 4096 -tt`. No `tcpdump`: loopback traffic is seen as the guider's socket reads and writes.
- If `strace` were missing, **stop and ask** before installing anything. (Today it is present.)
- Attaching `strace` slows the target and could delay serial reads. A short trial (10 s idle) comes first; see the stop
  conditions.

## Captures

All three are READ-ONLY with respect to the mount: **no write to /dev/ttyS3** by us (the guider's own writes are
observed, never injected).

**A. Idle (about 3 minutes).** Attach `strace -f -tt -s 4096 -e trace=read,write,sendto,recvfrom,openat -p <guider pid>`
and record: the `/dev/ttyS3` open flags, the bytes it reads and writes on the serial line when nobody asks anything
(polling commands and their period), its 4400 and 4500 socket traffic (the `Version` greeting, event lines such as
`Temperature`, the imager's `speed_move_ratio`), and whether it ever opens a camera device or file. Also record
`ls -l /proc/<pid>/fd` once (names and types only). Answers: which camera choice runs (the `CameraFactory(%s)` debug line
if it appears), and the idle serial period.

**B. One owner-chosen action (park, goto, or a mount-control move), performed by the owner.** We attach the same
`strace` before the owner acts, and stop it after. Record the serial commands the guider writes and the replies it reads,
and the events it sends. Nothing is started by us. If the owner can also run a dither (needs a star and guiding), record
that instead; otherwise the dither path stays "still unknown".

**C. Read-only getters sent by us to 4400**, from a connection made on the unit (`nc 127.0.0.1 4400`, or python), one
line at a time, each a getter with no side effect, to record the exact reply text: `test_connection`, `get_connected`,
`scope_get_equ_coord`, `scope_get_state`, `scope_is_moving`, `get_app_state`, `get_setting`, `get_device_state`
(params `{"keys":["camera"]}`), `speed_move_ratio` is **not** sent (it writes a global). Record each reply byte for byte,
and the order of any event lines. One request per second; stop after the list.

**D. The stock imager across a guider restart.** Only if the owner agrees: it requires killing the guider, so it is
excluded by default. If agreed, the owner kills it; we record the imager's log lines and its `createTcpConnection`
attempts. Default: skip.

## What is never recorded

- Location (latitude, longitude, altitude, any coordinates the mount reports), the unit serial, the ZWO licence, Wi-Fi
  names and passwords, MAC addresses, and the owner's name or account.
- In captured text, replace each with a placeholder before saving: coordinates become `<coord>`, serials `<serial>`,
  the licence `<licence>`. Keep shapes, lengths, field names and enumerated words.
- Raw `strace` output stays in `/tmp` on the unit (or a scratch file on the host) and is deleted after the redacted
  excerpts are written to the reference document.

## Stop conditions

Stop at the first of these, tell the owner, and do not retry on our own:

- the mount stalls, moves unexpectedly, or the owner says stop;
- the app or the imager reports a disconnect from the guider;
- the guider's CPU or the serial read cadence visibly changes after attaching `strace` (compare the first 10 s with a
  later window);
- any command we send gets an error other than a normal reply, or any event we did not expect arrives;
- `strace` fails to attach, or detaching is not clean (check `pgrep -a strace` is empty afterwards).

## Reference document outline

`docs/validation/guider-reference.md`, written in Task 7 from the redacted excerpts, with every fact labelled OBSERVED:

1. `## Setup` (date, firmware, boot, the tools used, what the owner did).
2. `## Idle serial traffic` (commands, period, replies).
3. `## 4400 and 4500 traffic at rest` (greeting, events, the imager's requests).
4. `## Owner action` (the serial and event sequence for the chosen action).
5. `## Getter replies` (the exact texts from capture C).
6. `## Camera and frames` (which camera choice, any frame file or device seen).
7. `## What this changes in the design` (corrections to the design doc and the spec).
8. `## Not captured` (and why).
