# Do not disturb lamps: plan

**Goal:** the lamps are off while observing when `dark_mode` is set. **Spec:** `specs/2026-12-23-dark-mode-lamps-design.md`.

1. `daemons/front/src/lamps.rs`, tests first: `tick(lamps, dark, state_file)` saves, darkens (again on every call) and restores, and restores
   what a dead front left; a view counts as running from the daemons' state or the front's goto, initialize and restart flags.
2. The device half (`Devices`: `pwrled-misc` and the three `pwm_gpio` ioctls) and the 2 s thread, started in `net::serve_with`.
3. `cargo test`, clippy, front README; install; on the unit: read the lines before, during and after a view, and the owner looks once.
