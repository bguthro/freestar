# Port-carving probe: do the stock guider and imager survive losing a port?

> Not an implementation plan: an experiment for the owner and Claude to run together on the
> scope. Throwaway tooling only (`os/dev/port-holder.py`); no product code. Results go in
> `docs/validation/updates.md` (OBSERVED, dated). The answer chooses the next daemon's design.

**Question.** The guider (TCP 4400, 4500, 4040, 4030) and the imager (TCP 4700, 4701, 4800, 4801,
UDP 4720) are each one process holding several ports. The updater and file server were whole
processes, so taking their ports first was harmless. If Freestar holds *one* port of a stock
process first, does that process carry on, exit, or restart in a loop?

- **Carry on:** small daemons are possible for single ports: a discovery responder (UDP 4720,
  about 30 spec rules, no hardware) and later the serial bridge (4040/4030).
- **Exit or loop:** only whole-process replacement works, so the guider comes first and is a
  large design from a spec that was read from firmware and never observed on a unit.

**Spec:** `seestar-spec` `spec/transport/lan-discovery.md` and `spec/guider/` (READ, not observed).

## Constraints (all standing rules apply)

- Owner present; every reboot announced and approved first. One reboot (into Freestar) is planned;
  none are needed between experiments.
- No Seestar app, no imaging, no slews, nothing sent to ZWO's ports. We only *hold* ports and observe
  processes, sockets, CPU and exit status. Never read ZWO scripts or logs' contents: names and
  exit status only.
- p1, p3, p6 untouched; p3 must read back `9752a118…` at the end. `enabled` stays unset.
- If anything wedges, a plain reboot returns to stock (the default); do not rmmod camera modules.

## Setup (host, then the unit)

- [ ] `scp os/dev/port-holder.py` to `/tmp` on the unit. Arm one boot (`touch ~/freestar/boot-freestar`),
  announce, reboot into Freestar. State check: `findmnt` / `freestar status`, both ports sets owned by
  ZWO processes (`ss -ltnup`).

## Experiments (one at a time; each restores the world before the next)

For each: `sudo systemctl stop freestar-stock-world`; confirm the ZWO ports are free; start the holder
with `sudo systemd-run --unit=probe-hold python3 -I /tmp/port-holder.py /tmp/probe.log <ports>`; then
`sudo systemctl start freestar-stock-world`. Observe at 15 s, 60 s and 180 s: `ps -eo pid,lstart,pcpu,args`
for the ZWO processes (did the PIDs change? a restart loop shows new PIDs), `ss -ltnup` (who holds what,
and is TCP 4400 established between imager and guider), `/tmp/probe.log` (who tried the held port),
`uptime`. Then `systemctl stop probe-hold`, restart the world, and confirm every port is back with ZWO.

1. **A. UDP 4720 held** (the imager's discovery socket).
2. **B. TCP 4030 and 4040 held** (the guider's serial bridge).
3. **C. TCP 4801 held** (the imager's file-method port; a bigger imager port, only if A is clean).
4. **D (control).** No holder: stop and start the world the same way, to see what a normal restart
   looks like, so a difference in A to C is not an artifact of stopping the world.

Each result is one of: **carries on** (PIDs unchanged, no loop, other ports up), **exits** (process
gone and not back), **loops** (new PIDs repeatedly; record the rate and CPU), or **degraded** (alive but
a port or the 4400 link is missing).

## End

- [ ] World restarted normally, every port ZWO's again, `/tmp` probe files removed, `probe-hold` gone,
  p3 `9752a118…`, stock default. Leave the unit in Freestar for this boot or reboot to stock (ask).
- [ ] Record in `docs/validation/updates.md` ("Port-carving probe"), with the verdict for A to D and the
  design it implies; then brainstorm the daemon that follows.
