# App session recorder and replayer (design)

Status: short design, 2026-12-15. Approved by the owner in conversation (approach B, unscrubbed, debug only).

## Why
Getting the app to work against the hand-over took many install-and-ask rounds (releases 407 to 414): each failure (the 106 on
`{"tracking":true}`, the leaked `View cancel`, the missing `Exposure` events, the live view not resuming after a continuous capture)
was found only after the owner ran the app. We want to record what the app and the imager say to each other, with the hand-over off
(stock imager with its camera behind the front) and on (our daemons), and diff the two. Replaying the app side from a recording
then validates a release without the owner at the app.

## Goals
- Record every message through the front, both directions, decrypted: time, direction, client id, the full JSON line.
- Replay a recording's app side against a front (a Freestar boot, hand-over on) and diff replies and events against the recording
  by shape (methods, result codes, event names and states, order), ignoring values that differ every run (times, counts, ids).
- Debug only, so it can capture exactly what the app does without guessing which fields matter.

## Non-goals and anti-goals
- Not a general packet sniffer. It does not record a pure stock boot (there is no front there): that stays the stock imager log, or
  a later passive sniffer (approach A, not built).
- Never on by default. A recording left running unattended is a failure.
- The replayer never sends `popen`, `format_emmc`, a slew toward the Sun, or anything on 4350; it refuses a recording that has them.

## Constraints (this is a carve-out from "don't log request or reply bodies")
- Bodies contain the owner's site (`set_user_location`, `pi_set_time`). So: the recording is written only while the flag file
  `/run/freestar/record-session` exists (a tmpfs: a reboot clears it, so recording never outlives a boot; owner's decision 2026-12-15), to one file per front run under `/home/pi/freestar/recordings/`, mode 0600. Never to
  journald or the front's log. Copies to the Mac go in the session scratchpad or a private folder outside the repo, and are deleted after.
- Nothing recorded is committed. A fixture for a repo test is scrubbed first (site fields and long decimals masked), a separate step.
- The front's log still carries no bodies; the recorder is a separate file sink.

## Approaches considered
- A: passive sniffer on the unit, decode on the Mac. Works on a pure stock boot, but needs a Python AF_PACKET sniffer (no tcpdump) and
  the key on the Mac for decryption. Kept for later.
- B (chosen): recording mode in the front. The front already decrypts the app session and relays to the imager, so it sees both
  directions with no extra machinery. Weakness: the baseline is stock imager plus our guider and front, not pure stock.
- C: a proxy on the unit. Needs a port redirect (no iptables). Rejected.

## Design
1. **Recorder** (`daemons/front`, new module): `Recorder::open_if_enabled(dir, flag)`; `record(client, dir, line)` appends
   `{"t":<ms since start>,"c":<client>,"d":"app"|"imager","m":<decoded JSON line>}` per line. Tap points: the decoded client request
   (before forwarding) and the decoded upstream line (reply or event) before it is sealed for the client. Handshake lines are not recorded.
   A write failure disables the recorder; it never breaks relaying.
2. **Replayer** (`tools/validation/app_replay.py`, reusing `Rpc` from `app_session.py`): reads a recording, sends each `d:"app"` line in order
   with its original gap (capped, `--speed`), collects replies and events, and prints a shape diff against the `d:"imager"` lines.
3. **Handover helper**: `handover.sh record on|off|status` creates or removes the flag; `freestar-front` restarts to pick it up.

## Left to the builder
File rotation, the exact shape-normalization rules (decide with the first real pair of recordings), whether the replayer waits for events
the recording shows before the next request.
