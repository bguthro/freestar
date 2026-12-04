# Open `zwo-beeper` driver: implementation plan

> For agentic workers: one task, implemented by one subagent, reviewed by a
> second. Plan written overnight under the owner's standing instruction; **not
> reviewed by the owner** before implementation.

**Goal:** an open GPL-2.0 `zwo-beeper` module (`zwo-beeper.ko`, module name
`zwo_beeper`), written from `docs/specs/drivers/zwo-beeper.md`, built by
`tools/kernel/build-zwo-drivers.sh` and host-tested.

**Spec:** `docs/specs/drivers/zwo-beeper.md` (the behavioural authority).
Existing patterns: `drivers/zwo/{eaf,pwm_gpio,pwrled_gpio}`, their
`*_logic.h` headers, `drivers/zwo/tests/`, `drivers/zwo/include/zwo_compat.h`
and `drivers/zwo/Kbuild`.

## Global constraints

- **Clean room (D4).** Never read `~/dev/firmware/**`,
  `~/Development/firmware/**`, any `drivers_decompiled` directory, or any ZWO
  `.ko`. Work from the spec, this repository, and public kernel source (the
  4.19 tree in the Docker volume `seestar-kernel-src`, at `/src/v2.2.5e`).
  Read the public `drivers/input/misc/pwm-beeper.c` there for the PWM API in
  4.19.
- GPL-2.0, with an SPDX header. Vermagic `4.19.111 SMP preempt mod_unload
  ARMv7 p2v8`. The build stays byte-reproducible (two builds, same sha256).
- The 7.75 unit has **no beeper DT node**. The module must load and unload
  cleanly with no device to bind to.
- No device access by the implementer.

## Task 1: the driver

Files:
- `drivers/zwo/zwo-beeper/zwo-beeper.c`;
- `drivers/zwo/zwo-beeper/beeper_logic.h` (pure logic, host-testable);
- `drivers/zwo/tests/test_beeper_logic.c` and its Makefile entry;
- `drivers/zwo/Kbuild` and the build script, so `out/zwo/zwo-beeper.ko` is
  produced.

Behaviour, all from the spec:
- **Interfaces:** the ioctl numbers and their validation; the sysfs
  attributes and their texts; the probe defaults (including the `beeper-hz`
  property); `/dev/zwo-beeper`.
- **The ring sequence:** wait `intervals` before every tone except the first;
  Ringing or Awaiting status; stop interrupts at once; start while busy gives
  `-EINVAL` from the ioctl and `-EBUSY` from sysfs; a count of 0 rings
  nothing.
- **Teardown:** remove stops the ring and only then removes the sysfs group and
  the device.

Logic header: the period and duty computation (rounded to the nearest ns;
duty above 100 keeps the existing duty), frequency validation, and status
names and parsing. The ring state machine should be a pure step function the
host test can drive.

Rulings (record them in `docs/validation/open-drivers.md` Differences, in a
new `zwo-beeper` section):
- A fault while copying in returns `-EFAULT`; stock takes the value as 0.
- `beeper-hz` of 0, or outside 20–20000, falls back to 1000 Hz; stock would
  divide by zero.
- Duration or interval 0 means no wait: the spec leaves this open.
- The OF match table has `compatible = "zwo-beeper"`, plus the platform name
  `zwo-beeper`.

Host tests, failing first:
- period and duty for 1000 Hz at 50 %, 20 Hz, 20000 Hz, duty 0, 100 and 101;
- the frequency bounds;
- the ring sequence for counts 0, 1 and 3, with the intervals in between;
- stop during a tone and during an interval;
- the status text round trip.

Done when:
- `make -C drivers/zwo/tests` reports 0 failures;
- the tools suite is still green;
- two builds give identical hashes;
- `docs/validation/open-drivers.md` records the provenance, the hash and the
  Differences;
- it is committed on main, unpushed.
