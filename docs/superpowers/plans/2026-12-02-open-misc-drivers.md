# Open ZWO misc drivers (`pwrled_gpio`, `eaf`, `pwm_gpio`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Open GPL-2.0 replacements for ZWO's binary `pwrled_gpio.ko`, `eaf.ko` and `pwm_gpio.ko`, which load into the stock 4.19.111 kernel on the S50 and behave identically for ZWO's unchanged app.

**Architecture:** Each driver is an out-of-tree module in `drivers/zwo/<name>/`. Its timing and state logic lives in a kernel-independent header (`<name>_logic.h`) that is unit-tested on the host with plain C. The module file wires that logic to the DT GPIOs, an hrtimer and a misc device. Each module is then checked on the unit in two ways. First, an ioctl/write **conformance test** runs on the scope; it must pass against the **stock** module first, which proves the test matches reality, and then against ours. Second, the **A/B harness** (`tools/validation/drivers/`) must print the same summary for stock and ours.

**Tech Stack:** C (Linux 4.19 kernel module API, also valid on 6.1), host C tests (`cc`, make), Python 3 on the scope (conformance), Docker toolchain `seestar-kernel-build:gcc6` (`tools/kernel/`).

**Spec:** `docs/specs/drivers/pwrled_gpio.md`, `docs/specs/drivers/eaf.md`, `docs/specs/drivers/pwm_gpio.md` (the behaviour), `docs/specs/drivers/observations-2026-12.md` (the S50's DT), `docs/specs/drivers/README.md` (clean-room rules), design doc `docs/superpowers/specs/2026-11-13-seestar-os-design.md` D4, A2 and §3.4. Validation harness and stock baselines: `tools/validation/drivers/README.md`.

## Global Constraints

- **Clean room (D4, A2).** Implement only from `docs/specs/drivers/`, public datasheets and public GPL kernel source (the Firefly `v2.2.5e` tree in the `seestar-kernel-src` volume, Rockchip `develop-6.1`). **Never open** `~/dev/firmware/unpacked/*/drivers_decompiled/`, ZWO's `.ko` files in a disassembler or decompiler, or any decompiler output. Running stock modules on the unit and observing them is allowed. Recommended: execute this plan in a **fresh session** that never loaded decompiler output, so the provenance record is simple.
- **Provenance.** Every source file starts with `// SPDX-License-Identifier: GPL-2.0` and a comment naming the spec file(s) and the seestar-os commit it was written from. Task 7 records the inputs in `docs/validation/open-drivers.md`.
- **Drop-in compatibility with stock.** The module name, the `compatible` string, the device-node name, mode `0666`, the ioctl magic, numbers and argument layouts, and the errno values must be identical to the spec's:
  - `pwrled_gpio`: `zwo,pwrkeyled`, `/dev/pwrled-misc`;
  - `eaf`: `zwo,eaf`, `/dev/eaf-misc`, magic `'E'`;
  - `pwm_gpio`: `pwm-gpio`, `/dev/pwm-gpio-misc`, magic `'C'`.

  Log text need not match (nothing parses it).
- **Raw GPIO levels.** The stock drivers ignore DT active-low flags. Use descriptors by DT index (`devm_gpiod_get_index`) with `gpiod_*_raw_*` calls only. On the S50 the DT index order is the channel order (`observations-2026-12.md`); for `pwrled_gpio` indices 0/1/2 are Linux GPIOs 85/86/87, the spec's groups A/B/C.
- **Portability to 6.1.** Use only APIs present in both 4.19 and 6.1: gpiod descriptors, `hrtimer` (`CLOCK_MONOTONIC`, `HRTIMER_MODE_REL`, re-armed with `hrtimer_forward`), `miscdevice`, `of_device_id`, `devm_*`, spinlocks. No integer-GPIO (`gpio_request`) API, no `setup_timer`/`init_timer`.
- **ABI.** Build against the gcc6 4.19.111 object tree (`tools/kernel/build.sh` with `seestar-s50.config`). `modinfo -F vermagic` must print exactly `4.19.111 SMP preempt mod_unload ARMv7 p2v8`.
- **pwm_gpio interface:** the **factory build** command set, 1–8 (the 7.75 unit runs it; `zwoair_imager` uses only 1–8). Commands 9–11 return `-EINVAL`, as in the factory build. Adopt the package build's 1 µs minimum timer interval (safe, invisible to consumers).
- **Physical actions need the owner's explicit approval for each run.** Every step marked **⚠ APPROVAL** is a stop: describe the action and wait for a yes. That covers swapping a module, running a conformance test and running a host harness script. Conformance tests never drive `pwm_gpio` channels 1–4 (the user's external power ports), and every `eaf` channel 3 train is paired with an equal train in the other DIR (net zero), except where Task 4 Step 1a has confirmed that ENABLE high blocks motion.
- **Stock is always one command away:** `swap.sh MODULE stock`, or a reboot (`/etc/rc.local` loads stock). Never write the eMMC, OTP, `uboot` or `boot` in this plan.
- Commit directly to `main` and push. Each commit message ends with the session's attribution trailers.

## Review Focus

1. **Module removal while a timer runs** (blink/breathe, a pulse train, a PWM): the stock behaviour is unresolved, and ours must cancel the timer and leave lines safe. Tests: `rmmod_during_*` conformance cases in Tasks 2, 4 and 6 (ours only), followed by a clean `dmesg`.
2. **STOP racing the timer callback**, with several openers at once (the imager, `air_ble`, samplers). Expected: no oops, the final mode is 0, and no flood of "not in PWM mode" logs. Test: `start_stop_storm` (1000 START/STOP cycles) in Tasks 4 and 6.
3. **Heater off state:** the spec says STOP returns the line to input, but the line was observed as a low output after the app's "off". Expected: our final line state equals stock's under the same app commands. Test: the `heater_duty.py` A/B in Task 6 compares the `final line` row; a mismatch is a spec finding, not a code fix.
4. **Bad ioctl arguments** (index out of range, wrong magic, number 0 or out of range, `eaf` duty > 100, period 0, `pwm_gpio` duty > period). Expected: the spec's errno and no state change. Test: the `errno_*` conformance cases in Tasks 4 and 6.
5. **`eaf` periods under 1 ms (speed modes 1 and 2) and the ramp,** which the app harness (speed 0 only) never exercises. Expected: train duration within 5 % of stock. Test: `ramp_500us_duration` in Task 4.

---

## File Structure

```
drivers/zwo/
  Kbuild                      obj-m for all three modules
  include/zwo_compat.h        u32/bool/... for host builds; <linux/types.h> in-kernel
  pwrled_gpio/pwrled_gpio.c   module: DT, misc device, hrtimer
  pwrled_gpio/pwrled_logic.h  command parse, group/pattern table, blink/breathe stepping
  eaf/eaf.c                   module
  eaf/eaf_logic.h             pulse train: phases, counting, backlash, ramp
  pwm_gpio/pwm_gpio.c         module
  pwm_gpio/pwm_logic.h        SET_PWM validation, phase stepping, 1 µs floor
  tests/Makefile              builds and runs the host tests with cc
  tests/test_pwrled_logic.c, test_eaf_logic.c, test_pwm_logic.c
tools/kernel/build-zwo-drivers.sh   out-of-tree build into OUT, vermagic check
tools/validation/drivers/device/
  imager.sh                   stop|start the imager (daemon paused/resumed)
  conformance/conf.py         tiny runner: case registry, PASS/FAIL lines, exit code
  conformance/pwrled_conf.py, eaf_conf.py, pwm_gpio_conf.py
docs/validation/open-drivers.md     provenance and on-unit results
```

---

### Task 1: Scaffolding and `pwrled_gpio` logic

**Files:**
- Create: `drivers/zwo/include/zwo_compat.h`, `drivers/zwo/pwrled_gpio/pwrled_logic.h`, `drivers/zwo/tests/Makefile`, `drivers/zwo/tests/test_pwrled_logic.c`

**Interfaces:**
- Produces:
  - `zwo_compat.h`: under `__KERNEL__` includes `<linux/types.h>` and `<linux/errno.h>`; otherwise `<stdint.h>`, `<stdbool.h>`, `<stddef.h>`, `<errno.h>` and `typedef uint32_t u32; typedef uint64_t u64;`.
  - `pwrled_logic.h`, all `static inline`:
    - `int pwrled_parse(const char *buf, size_t len, int *cmd)`: returns 0 for exactly `"0"`…`"12"`; `-EFAULT` for anything else, including a trailing newline or len > 20.
    - `enum pwrled_pattern { PWRLED_OFF, PWRLED_STEADY, PWRLED_BLINK, PWRLED_BREATHE };`
    - `void pwrled_decode(int cmd, u32 *line_mask, enum pwrled_pattern *pat)`: bit 0 = line 0 (A), bit 1 = B, bit 2 = C.
    - `struct pwrled_breathe { u32 on_ns; int dir; u32 periods; };`, `void pwrled_breathe_init(struct pwrled_breathe *b)` and `void pwrled_breathe_period(struct pwrled_breathe *b)`: call once per 1 ms period; the on-time moves 10,000 ns every 25 periods between 0 and 1,000,000.
    - Constants `PWRLED_BLINK_NS = 1000000000`, `PWRLED_FIRST_EDGE_NS = 1000000`, `PWRLED_BREATHE_PERIOD_NS = 1000000`.

- [ ] **Step 1: Write the failing tests** in `test_pwrled_logic.c`. Use a minimal `CHECK(cond)` macro that counts failures; `main` returns the failure count.

```c
static void test_parse(void) {
    int c;
    CHECK(pwrled_parse("0", 1, &c) == 0 && c == 0);
    CHECK(pwrled_parse("12", 2, &c) == 0 && c == 12);
    CHECK(pwrled_parse("13", 2, &c) == -EFAULT);
    CHECK(pwrled_parse("1\n", 2, &c) == -EFAULT);
    CHECK(pwrled_parse("", 0, &c) == -EFAULT);
    CHECK(pwrled_parse("012", 3, &c) == -EFAULT);           /* exact string compare */
    CHECK(pwrled_parse("123456789012345678901", 21, &c) == -EFAULT);
}
static void test_decode(void) {
    u32 m; enum pwrled_pattern p;
    pwrled_decode(0, &m, &p);  CHECK(m == 0 && p == PWRLED_OFF);
    pwrled_decode(3, &m, &p);  CHECK(m == 3 && p == PWRLED_STEADY);
    pwrled_decode(5, &m, &p);  CHECK(m == 2 && p == PWRLED_BLINK);
    pwrled_decode(7, &m, &p);  CHECK(m == 1 && p == PWRLED_BREATHE);
    pwrled_decode(10, &m, &p); CHECK(m == 4 && p == PWRLED_STEADY);
    pwrled_decode(12, &m, &p); CHECK(m == 4 && p == PWRLED_BREATHE);
}
static void test_breathe(void) {
    struct pwrled_breathe b; int i; u32 peak = 0;
    pwrled_breathe_init(&b);
    CHECK(b.on_ns == 0);
    for (i = 0; i < 25; i++) pwrled_breathe_period(&b);
    CHECK(b.on_ns == 10000);
    for (i = 25; i < 2500; i++) { pwrled_breathe_period(&b); if (b.on_ns > peak) peak = b.on_ns; }
    CHECK(peak == 1000000);
    for (i = 2500; i < 5000; i++) pwrled_breathe_period(&b);
    CHECK(b.on_ns == 0);          /* one full breath is about 5 s */
}
```

- [ ] **Step 2: Run them; expect a compile failure** (`pwrled_logic.h` doesn't exist).

Run: `make -C drivers/zwo/tests`
Expected: `fatal error: ../pwrled_gpio/pwrled_logic.h: No such file or directory`

The Makefile builds each `test_*.c` with `cc -std=c99 -Wall -Wextra -Werror -I../include` and runs it. Any non-zero exit fails `make`.

- [ ] **Step 3: Implement `zwo_compat.h` and `pwrled_logic.h`** to the Interfaces block. The ramp ends are inclusive: at 0 and at 1,000,000 the direction flips, and that period has a zero-length phase (spec, Behaviour).

- [ ] **Step 4: Run the tests.** `make -C drivers/zwo/tests` → `test_pwrled_logic: 0 failures`.

- [ ] **Step 5: Commit** (`feat(drivers): pwrled_gpio logic with host tests`).

### Task 2: `pwrled_gpio` module, build script, conformance, on-unit A/B

**Files:**
- Create: `drivers/zwo/Kbuild`, `drivers/zwo/pwrled_gpio/pwrled_gpio.c`, `tools/kernel/build-zwo-drivers.sh`, `tools/validation/drivers/device/imager.sh`, `tools/validation/drivers/device/conformance/conf.py`, `tools/validation/drivers/device/conformance/pwrled_conf.py`
- Modify: `tools/validation/drivers/README.md` (conformance section), `tools/kernel/README.md` (build-zwo-drivers)

**Interfaces:**
- Consumes: `pwrled_logic.h` (Task 1).
- Produces:
  - `build-zwo-drivers.sh SRC_DIR OUT`, run in the gcc6 container with `OBJ` set like `build-exfat.sh`: `make -C $OBJ ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- M=<copy of drivers/zwo> modules`, copies `*.ko` to OUT, and fails unless each module's vermagic is the constraint's value.
  - `imager.sh stop|start`, with the same pause/stop/resume logic as `swap.sh` (factor a shared `lib.sh` if convenient).
  - `conf.py`: `@case(name)` decorator, `run(cases, only=None)` prints `PASS name` / `FAIL name: why` and exits with the failure count. Each `*_conf.py` takes `--which stock|ours` (printed only) and `--case NAME`.

- [ ] **Step 1: Write the conformance cases** in `pwrled_conf.py`:
  - `write_valid_returns_len`: write `"7"` gives 1;
  - `write_newline_efault`: `"1\n"` gives `EFAULT`;
  - `write_13_efault`;
  - `write_21_bytes_efault`;
  - `read_reports_last_cmd`: after `"5"`, the buffer holds `"5"`; `read()` returns 0, as the spec says for stock;
  - `steady_levels`: for each steady command, the GPIO 85/86/87 levels in `/sys/kernel/debug/gpio` equal the group mask (raw high = on);
  - `invalid_keeps_lines`: after `"2"` then `"x"`, line 86 is still high;
  - `rmmod_during_breathe` (**ours only**, skipped for stock): write `"9"`, `rmmod pwrled_gpio`, then no oops in `dmesg`, and `insmod` works again.

  The runner restores the imager's style (from `led_style.py`) at exit.
- [ ] **Step 2 ⚠ APPROVAL: run the conformance test against stock.** The LED changes colour for about 30 s, with the imager stopped (`imager.sh stop` … `start`). Expected: all PASS except the skipped ours-only case. A FAIL here means the **spec or the test** is wrong: stop and resolve before writing the module.
- [ ] **Step 3: Implement `pwrled_gpio.c`:**
  - a platform driver with `of_match_table` `zwo,pwrkeyled`;
  - three `devm_gpiod_get_index(dev, NULL, i, GPIOD_OUT_LOW)`;
  - a misc device `pwrled-misc` with mode 0666 and read/write as specified;
  - one hrtimer for blink and breathe; every write cancels it first (`hrtimer_cancel`);
  - `remove` cancels the timer and drives all lines low.

  The misc device is registered before the DT checks, as the spec's Loading section describes.
- [ ] **Step 4: Build.** Run `build-zwo-drivers.sh` in the container (see `tools/kernel/README.md` for the volume mounts). Expected: `pwrled_gpio.ko` with the right vermagic. `make -C drivers/zwo/tests` still passes.
- [ ] **Step 5 ⚠ APPROVAL: swap in ours and run the conformance test** (`swap.sh pwrled_gpio ours`, conformance `--which ours`). Expected: all PASS, including `rmmod_during_breathe`.
- [ ] **Step 6 ⚠ APPROVAL: A/B with `host/led_cycle.py`** (the owner watches): stock, then ours. Expected: the same steady/toggling line per command, and the same colours (A red, B green, A+B yellow/orange, C blue). Then `swap.sh pwrled_gpio stock`.
- [ ] **Step 7: Commit** (`feat(drivers): open pwrled_gpio, conformance-tested against stock`) with the conformance outputs quoted in the message body.

### Task 3: `eaf` pulse-train logic

**Files:**
- Create: `drivers/zwo/eaf/eaf_logic.h`, `drivers/zwo/tests/test_eaf_logic.c`

**Interfaces:**
- Produces, all `static inline`:
  - `struct eaf_train { u32 period_ns, duty, backlash_left, remaining, working_ns, ramp_pulses; bool high; };`
  - `#define EAF_MIN_WORKING_NS 1000000` and `#define EAF_RAMP_STEP_NS 1000`.
  - `int eaf_check_set(u32 duty)`: 0 if duty ≤ 100, else `-EINVAL`.
  - `int eaf_check_start(u32 period_ns, u32 duty)`: `-EINVAL` if the period is 0 or duty is not 1–100.
  - `u32 eaf_stored_count(u32 cntr)`: 0 becomes `0xFFFFFFFF`.
  - `void eaf_train_start(struct eaf_train *t, u32 period_ns, u32 duty, u32 count, u32 backlash)`: high = true, working = max(period, 1 ms).
  - `u32 eaf_train_step(struct eaf_train *t, bool *done)`: call at each timer expiry. It toggles the phase and returns the next phase length in ns. At the end of a low phase it consumes backlash first, then the count; when the count reaches 0 it sets `*done` (the line stays low). At each rising edge it applies the ramp rule (spec, Pulse train item 6).

- [ ] **Step 1: Write the failing tests**:

```c
static int highs(struct eaf_train *t) {   /* run a train to the end, count rising edges */
    bool done = false; int n = 1;  /* START drives the line high */
    while (!done) { eaf_train_step(t, &done); if (!done && t->high) n++; }
    return n;
}
static void test_count_and_backlash(void) {
    struct eaf_train t;
    eaf_train_start(&t, 1500000, 50, 100, 0);  CHECK(highs(&t) == 100);
    eaf_train_start(&t, 1500000, 50, 10, 3);   CHECK(highs(&t) == 13);
    eaf_train_start(&t, 1500000, 50, 10, 3);   bool d = false;
    eaf_train_step(&t, &d); eaf_train_step(&t, &d);  /* first pulse ends: a backlash pulse */
    CHECK(t.remaining == 10 && t.backlash_left == 2);
}
static void test_phases_and_rounding(void) {
    struct eaf_train t; bool d = false;
    eaf_train_start(&t, 1500050, 50, 5, 0);
    u32 lo = eaf_train_step(&t, &d), hi = eaf_train_step(&t, &d);
    CHECK(lo == 750000 && hi == 750000);       /* 50 x floor(1500050/100) */
}
static void test_checks(void) {
    CHECK(eaf_check_set(101) == -EINVAL && eaf_check_set(100) == 0);
    CHECK(eaf_check_start(0, 50) == -EINVAL && eaf_check_start(1500000, 0) == -EINVAL);
    CHECK(eaf_stored_count(0) == 0xFFFFFFFFu && eaf_stored_count(7) == 7);
}
static void test_ramp_500us(void) {
    struct eaf_train t; bool d = false; u32 prev;
    eaf_train_start(&t, 500000, 50, 0, 0);     /* unlimited */
    CHECK(t.working_ns == 1000000);
    prev = t.working_ns;
    for (int i = 0; i < 200000 && t.working_ns > 500000; i++) {
        eaf_train_step(&t, &d);
        CHECK(prev - t.working_ns == 0 || prev - t.working_ns == EAF_RAMP_STEP_NS);
        prev = t.working_ns;
    }
    CHECK(t.working_ns == 500000 && !d);
}
static void test_no_ramp_above_1ms(void) {
    struct eaf_train t; bool d = false;
    eaf_train_start(&t, 1500000, 50, 50, 0);
    while (!d) eaf_train_step(&t, &d);
    CHECK(t.working_ns == 1500000);
}
```

- [ ] **Step 2:** `make -C drivers/zwo/tests` → compile error (no `eaf_logic.h`).
- [ ] **Step 3: Implement `eaf_logic.h`** to the Interfaces block and spec items 1–6.
- [ ] **Step 4:** `make -C drivers/zwo/tests` → 0 failures for both test programs.
- [ ] **Step 5: Commit** (`feat(drivers): eaf pulse-train logic with host tests`).

### Task 4: `eaf` module, conformance, on-unit A/B

**Files:**
- Create: `drivers/zwo/eaf/eaf.c`, `tools/validation/drivers/device/conformance/eaf_conf.py`
- Modify: `drivers/zwo/Kbuild`, `tools/validation/drivers/device/swap.sh` (`--stop-holders`), `tools/validation/drivers/README.md`

**Interfaces:**
- Consumes: `eaf_logic.h` (Task 3), `conf.py`, `imager.sh`, `build-zwo-drivers.sh`, `swap.sh` (Task 2).
- Produces: `swap.sh MODULE stock|ours [OURS_KO] --stop-holders`, also used by Task 6.

- [ ] **Step 0: Holder procedure.** Stopping the imager does not free `/dev/eaf-misc`. The `sudo` wrapper of `zwoair_file_server` holds it too; the imager launches the wrapper, which inherits its descriptors and survives an imager restart. `/dev/pwm-gpio-misc` additionally has `air_ble` (holder table in `tools/validation/drivers/README.md`, OBSERVED 2026-12-02).
  1. Read-only: read `/home/pi/ASIAIR/bin/*.sh` and the process tree to decide how to restart the file server once it is stopped (does a fresh imager relaunch it?). `air_ble` restarts with `bluetooth.sh start`.
  2. Add `--stop-holders` to `swap.sh`: after stopping the imager, stop the file server and its wrapper (and `air_ble` for `pwm_gpio`), swap, then restart them, and check each is running again.
  3. Record a Ruling for the restart method.
  4. **⚠ APPROVAL:** dry run `swap.sh eaf stock --stop-holders` (stock → stock). Expected: no abort, and the imager, the file server and their descriptors are back afterwards.
- [ ] **Step 1: Write the conformance cases** in `eaf_conf.py`. The imager is stopped throughout. Every motion is a **net-zero pair**: ENABLE (ch 10) low, DIR (ch 6) 0 for N pulses, then DIR 1 for N, then ENABLE high, so the imager's stored position stays valid.
  - `open_ioctl_numbers`: GET_MODE/GET_PWM on channels 0–12 succeed, and channel 13 gives `EINVAL`.
  - `errno_bad_magic`, `errno_number_0`, `errno_number_9`: `EINVAL`.
  - `errno_duty_101`: SET_PWM with duty 101 gives `EINVAL`, and GET_PWM is unchanged.
  - `errno_start_period_0`, `errno_start_twice`: the second START gives `EINVAL`.
  - `set_pwm_returns_to_input`: after SET_PWM, GET_MODE reports mode 0.
  - `count_and_remaining`: a train of 20 at 1.5 ms ends with mode 2 and remaining 0; STOP then returns 0.
  - `stop_returns_completed`: START with count 400, STOP after about 100 ms; the return value equals 400 minus the remaining count, and is greater than 0.
  - `backlash_excluded`: count 10, backlash 5; remaining never exceeds 10.
  - `ramp_500us_duration`: two 400-pulse trains at 500,000 ns (net-zero pair); record each duration (first remaining < count until remaining 0, sampled every 1 ms). Print both, so stock and ours can be compared within 5 % (Review Focus 5).
  - `start_stop_storm`: 1000 START/STOP cycles with count 1 on ch 3; then mode 0, and no `Oops`, `BUG` or `WARNING` in `dmesg` since the case started. Two variants:
    - if Step 1a confirmed that ENABLE high blocks motion: ENABLE high, STOP sent right after START (this exercises the STOP-versus-expiry race);
    - otherwise: ENABLE low, **DIR flipped every cycle**, and each cycle waits for remaining 0 before STOP, so exactly one pulse per cycle and net zero over the even count. The race is then not covered; record a Ruling.
  - `rmmod_during_train` (**ours only**): runs only if Step 1a confirmed that ENABLE high blocks motion. Start a **bounded** train (count 200, 1.5 ms) with ENABLE high, `rmmod eaf` after about 100 ms; then no oops, all lines inputs, and `insmod` works again. If gating was not confirmed, skip the case and record a Ruling (the removal path is then covered only by `remove` stopping every channel, checked by reading the code against the spec).
- [ ] **Step 1a ⚠ APPROVAL: ENABLE gating check** (stock module, imager stopped). The owner watches and listens at the focuser while 20 pulses at 1.5 ms are sent on ch 3 with ENABLE (ch 10) **high**, then the same 20 with DIR flipped (net zero if it does move). Record what they saw. Nothing in the spec establishes that ENABLE high blocks steps (the stepper chip is an open question), so no case relies on it unless this check confirms it.
- [ ] **Step 2 ⚠ APPROVAL: run against stock** (the focuser moves back and forth by net zero). Expected: all PASS; note the `ramp_500us_duration` values. A FAIL means the spec or the test is wrong: stop and resolve.
- [ ] **Step 3: Implement `eaf.c`:**
  - DT GPIOs as channels; all are inputs at probe (spec, Loading and Device-tree binding);
  - the misc device `eaf-misc` (0666), with open/release that don't touch running trains;
  - ioctls 1–8 per the spec table, using `eaf_logic.h`;
  - one hrtimer per channel, with a per-channel spinlock between ioctl and callback;
  - `remove` stops every channel and returns it to input.

  The driver leaves **every** channel an input at probe and open. The "static outputs, set to 0/1 at open" in the spec's channel table come from `zwoair_imager` (that table's role column is the consumer's), so the app sets them through SET_MODE and SET_LEVEL.
- [ ] **Step 4: Build** (`build-zwo-drivers.sh`); the host tests still pass.
- [ ] **Step 5 ⚠ APPROVAL: swap in ours (`--stop-holders`), run the conformance test.** Expected: all PASS, with ramp durations within 5 % of stock's.
- [ ] **Step 6 ⚠ APPROVAL: A/B with `host/focuser_move.py`**, stock then ours. Expected: identical `train` lines; `timing` within 10 %; position restored. Then `swap.sh eaf stock`.
- [ ] **Step 7: Commit** (`feat(drivers): open eaf, conformance-tested against stock`).

### Task 5: `pwm_gpio` logic

**Files:**
- Create: `drivers/zwo/pwm_gpio/pwm_logic.h`, `drivers/zwo/tests/test_pwm_logic.c`

**Interfaces:**
- Produces, all `static inline`:
  - `int pwm_check(u32 period_ns, u32 duty_ns)`: `-EINVAL` if the period is 0 or duty > period.
  - `#define PWM_MIN_INTERVAL_NS 1000`.
  - `struct pwm_chan_t { u32 period_ns, duty_ns; bool high; };`
  - `bool pwm_level_constant(const struct pwm_chan_t *c, bool *level)`: true and the level when duty is 0 (low) or duty ≥ period (high).
  - `u32 pwm_step(struct pwm_chan_t *c)`: toggles and returns the next interval, never below 1,000 ns.

- [ ] **Step 1: Write the failing tests**:

```c
static void test_check(void) {
    CHECK(pwm_check(0, 0) == -EINVAL);
    CHECK(pwm_check(100000, 100001) == -EINVAL);
    CHECK(pwm_check(100000, 100000) == 0 && pwm_check(100000, 0) == 0);
}
static void test_heater_90(void) {          /* stock heater: 100,000 ns, duty% x 1,000 */
    struct pwm_chan_t c = { 100000, 90000, true }; bool l;
    CHECK(!pwm_level_constant(&c, &l));
    u32 a = pwm_step(&c), b = pwm_step(&c);
    CHECK(a == 10000 && b == 90000);        /* high 90 us, then low 10 us */
}
static void test_constants(void) {
    struct pwm_chan_t z = { 100000, 0, false }, f = { 100000, 100000, false }; bool l;
    CHECK(pwm_level_constant(&z, &l) && l == false);
    CHECK(pwm_level_constant(&f, &l) && l == true);
}
static void test_floor(void) {
    struct pwm_chan_t c = { 100000, 500, true };
    CHECK(pwm_step(&c) >= PWM_MIN_INTERVAL_NS);
}
```

- [ ] **Step 2:** `make -C drivers/zwo/tests` → compile error.
- [ ] **Step 3: Implement `pwm_logic.h`.**
- [ ] **Step 4:** `make -C drivers/zwo/tests` → 0 failures for all three.
- [ ] **Step 5: Commit** (`feat(drivers): pwm_gpio logic with host tests`).

### Task 6: `pwm_gpio` module, holders, conformance, on-unit A/B

**Files:**
- Create: `drivers/zwo/pwm_gpio/pwm_gpio.c`, `tools/validation/drivers/device/conformance/pwm_gpio_conf.py`
- Modify: `drivers/zwo/Kbuild`

**Interfaces:**
- Consumes: `pwm_logic.h` (Task 5), Task 2's tooling, `swap.sh --stop-holders` (Task 4, which also stops and restarts `air_ble` for `pwm_gpio`).

- [ ] **Step 1: Write the conformance cases** in `pwm_gpio_conf.py`. Use **channel 5 (heater) only**; never channels 1–4.
  - `errno_bad_magic`, `errno_number_0`, `errno_number_9` (factory: `EINVAL`), `errno_index_14`.
  - `errno_set_pwm_duty_gt_period`: `EINVAL`, and GET_PWM unchanged.
  - `set_mode_2_is_noop`: SET_MODE 2 from mode 0 returns 0 and the mode stays 0.
  - `set_level_needs_mode_1`: `EINVAL` in mode 0.
  - `heater_10pct_duty`: period 100,000, duty 10,000 for 2 s; GPIO 82 is high in 5–15 % of samples; STOP returns 0, and the line ends as an input (`in`).
  - `start_stop_storm`: 1000 cycles; mode 0 at the end; no `Oops`, `BUG` or `WARNING` in `dmesg`.
  - `rmmod_during_pwm` (**ours only**).
- [ ] **Step 2 ⚠ APPROVAL: run against stock** (the heater pulses for a few seconds). Expected: all PASS. A FAIL means the spec or the test is wrong: stop and resolve.
- [ ] **Step 3: Implement `pwm_gpio.c`** to the spec, factory command set 1–8, with `pwm_logic.h`. Per-channel hrtimers and locking as in Task 4; `remove` stops all channels.
- [ ] **Step 4: Build**; the host tests still pass.
- [ ] **Step 5 ⚠ APPROVAL: swap in ours (`--stop-holders`), run the conformance test.** Expected: all PASS. Afterwards `air_ble` and the file server are running again.
- [ ] **Step 6 ⚠ APPROVAL: A/B with `host/heater_duty.py`**, stock then ours. Expected: each level within ±2 percentage points of stock's, and an **identical `final line` row** (Review Focus 3). Then swap back to stock.
- [ ] **Step 7: Commit** (`feat(drivers): open pwm_gpio, conformance-tested against stock`).

### Task 7: Provenance and results

**Files:**
- Create: `docs/validation/open-drivers.md`
- Modify: `docs/validation/kernel-source.md` (module table: the three open replacements), `docs/superpowers/specs/2026-11-13-seestar-os-design.md` (M2 status line, one sentence)

- [ ] **Step 1: Write `open-drivers.md`:**
  - **Provenance:** for each driver, the spec files and their commit, the public sources consulted, and a statement that no decompiler output or ZWO binary was read during implementation.
  - **Results:** the conformance outputs and A/B summaries for stock and ours, with dates and sha256 prefixes of each `.ko`.
  - **Rulings:** every ruling made during execution.
  - **Differences:** any behaviour left different on purpose (for example timer cancellation on removal), with the reason.
- [ ] **Step 2: Verify.** `make -C drivers/zwo/tests` passes. `cd tools && uv run --python 3.13 --with pytest python -m pytest -q` is green. The unit runs **stock** modules again (`lsmod`, and the sha256 of each loaded file against `/lib/modules/…/misc/`).
- [ ] **Step 3: Commit** (`docs(validation): open misc drivers, provenance and results`) and push.

---

## Out of scope (later plans)

- **`imx462` and `video_rkcif` deltas.** These are patches on public drivers, not new modules. `video_rkcif`'s spec leaves 44 size differences unattributed, so it is incomplete. The `imx462` slave period has an open question (5000 ms gave 4833 ms). Swapping camera modules needs its own procedure: the media pipeline holds them, and so do the imager and the file server's `sudo` wrapper (`/dev/video1`, `/dev/v4l-subdev2`). Settle those first.
- **`zwo-beeper`.** Firmware 7.75's DT has no `beeper` node, so nothing on this unit can test it.
- **Rockchip `develop-6.1`.** These drivers are written to be portable to it; building and testing there belongs to the M2 step-2 plan.
- **Making the open drivers the default** (replacing files under `/lib/modules` or `rc.local`). This plan only swaps at runtime.
