# Setter capture (capture B), stock boot, owner present

Closes the setters gap of `docs/superpowers/plans/2026-12-08-guider-daemon-server-and-mount.md` before plan 3. It extends
`2026-12-08-guider-reference-capture.md`: same tools (`strace` on the stock guider, plus the root `AF_PACKET` sniffer),
same redaction rules. This time **we send motion commands**, so it has gates.

## Gates (all must hold; the owner is watching the scope)

- **Daytime means no goto.** The Sun can be anywhere near a goto target and the sensor must never see it. No `scope_goto`,
  no mosaic, no solve. Only moves that cannot aim at a chosen sky position.
- Commands go to the guider on loopback 4400 from the unit (the guider serves `scope_*`; no app, no imager flows needed).
  The Seestar app is never opened.
- Owner present at the scope and has said go for this exact list. One command at a time, 10 s apart, stopping at once on any
  stall, unexpected motion, noise or reply that is not a normal result. `scope_abort_slew` (`:Q#`) is sent first as the
  stop, and the owner can cut power.
- Small, reversible motions only: the speed move at the lowest rate for under a second; `scope_park` once, ending at the
  mount's home position, which is where the mount already sits after startup.
- No location or time writes (private data, and the imager already sets them at connect). No setters that persist
  settings (beep volume, guide rate, track mode).

## Commands (ordered)

1. Baseline: `strace -f -tt -s 4096 -e trace=read,write -p <guider>` plus the sniffer running; `scope_is_moving` (getter).
2. `scope_speed_move` at the smallest speed for about 0.5 s, then the abort. Records `:Rv...#`, the timed move, the abort.
3. `scope_move` with duration 1 (spec R8: integer 1 to 9 seconds): records `:R2#`..., `:MTn01#`. Stop early with the abort if the
   owner sees anything wrong.
4. `scope_set_track_state` false then true (`:Td#`, `:Te#`, and `:GAT#` after); the mount is below the horizon so the second
   may answer `e5#`, which we want to see.
5. `scope_park` once: `:hC#`, the watcher's `:GU#` polling, the events (`ScopeHome`).
6. Stop: the abort, then `scope_is_moving` until `none`.

## Records

Serial writes/reads, event lines and reply lines (coordinates replaced by `<coord>`), timing between steps. Raw output stays in
the scratchpad and is deleted after the reference document gets the redacted excerpts (`docs/validation/guider-reference.md`,
section "Setters (capture B)").

## Stop conditions

Anything but a normal reply; any motion the owner did not expect; the app or imager disconnecting; the mount not reaching
`none` after the park within 2 minutes (then the abort and stop).
