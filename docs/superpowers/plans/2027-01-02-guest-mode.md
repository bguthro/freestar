# Guest mode: plan

Spec: `../specs/2027-01-02-guest-mode-design.md`. Inline execution, tests first.

1. `daemons/front/src/guest.rs` (+ `guest_tests.rs`): `Roster` (join, leave, request filter, reply additions, `Client` events).
2. Wire it in `net.rs` (cap, filter before `plan`/`goto` interrupts and dispatch, reply additions in `to_client`), `config.rs` (`guest_flag`);
   black-box tests with `ServeOptions.loopback_is_external`.
3. READMEs, deferred list; a read-only review; release; check on the unit with two clients (different `cli_uuid`).
