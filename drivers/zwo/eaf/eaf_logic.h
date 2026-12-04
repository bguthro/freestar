// SPDX-License-Identifier: GPL-2.0
/*
 * eaf: ioctl argument checks and the pulse-train state machine (phases,
 * backlash, counting and the ramp from 1 ms), kept free of kernel calls so
 * they can be tested on the host. Safe for hardirq context: no allocation,
 * u32 arithmetic only, divisions only by constants.
 * Written from docs/specs/drivers/eaf.md ("ioctls" and "Pulse train"),
 * seestar-os commit cc9bedd; ramp restart corrected to the stock
 * measurement at seestar-os commit 52ae858.
 */
#ifndef EAF_LOGIC_H
#define EAF_LOGIC_H

#include "zwo_compat.h"

#define EAF_MIN_WORKING_NS	1000000	/* trains start no faster than 1 ms */
#define EAF_RAMP_STEP_NS	1000	/* working period shrinks 1 us a step */
#define EAF_RAMP_LIMIT_NS	1000000	/* pulses x working period to exceed */
#define EAF_UNLIMITED		0xFFFFFFFFu

struct eaf_train {
	u32 period_ns;		/* requested period */
	u32 duty;		/* percent, 1..100 */
	u32 backlash_left;	/* backlash pulses still to emit */
	u32 remaining;		/* counted pulses left (excludes backlash) */
	u32 working_ns;		/* current period, ramps down to period_ns */
	u32 ramp_pulses;	/* pulses started since the last ramp change */
	bool high;		/* current line level */
};

/* SET_PWM: duty above 100 is rejected and nothing is stored. */
static inline int eaf_check_set(u32 duty)
{
	return duty <= 100 ? 0 : -EINVAL;
}

/* START: needs a non-zero period and a duty of 1..100. */
static inline int eaf_check_start(u32 period_ns, u32 duty)
{
	if (period_ns == 0 || duty < 1 || duty > 100)
		return -EINVAL;
	return 0;
}

/* SET_PWM stores a count of 0 ("unlimited") as 0xFFFFFFFF. */
static inline u32 eaf_stored_count(u32 cntr)
{
	return cntr == 0 ? EAF_UNLIMITED : cntr;
}

/*
 * Begin a train. The caller drives the line high now (spec item 1); the
 * first timer expiry should be after eaf_phase_ns(t, true).
 * count is taken through eaf_stored_count, so 0 means unlimited.
 * Precondition: eaf_check_start(period_ns, duty) returned 0 (the module
 * calls this only after it passed). Nothing is checked again here: a duty
 * above 100 would make the low phase's (100 - duty) wrap.
 */
static inline void eaf_train_start(struct eaf_train *t, u32 period_ns,
				   u32 duty, u32 count, u32 backlash)
{
	t->period_ns = period_ns;
	t->duty = duty;
	t->backlash_left = backlash;
	t->remaining = eaf_stored_count(count);
	t->working_ns = period_ns > EAF_MIN_WORKING_NS ?
			period_ns : EAF_MIN_WORKING_NS;
	t->ramp_pulses = 1;	/* the pulse START begins */
	t->high = true;
}

/* Length of a high or low phase at the current working period (item 3). */
static inline u32 eaf_phase_ns(const struct eaf_train *t, bool high)
{
	u32 unit = t->working_ns / 100;

	return (high ? t->duty : 100 - t->duty) * unit;
}

/*
 * Ramp (item 6), at each rising edge: while the working period is above
 * the requested one, once (pulses started since the last change) x
 * (working period) exceeds 1 ms, shrink the working period by 1 us
 * (never below period_ns) and restart the pulse count at 0: the pulse
 * that begins on the changing edge belongs to the old window. (The pulse
 * START begins does count.) So from 1 ms down to 0.5 ms every second
 * pulse shrinks the period by 1 us: 400 pulses at 0.5 ms take about
 * 360 ms, matching stock (OBSERVED 2026-12-02: 359.0 and 359.9 ms from the
 * first decrement to remaining 0; this model gives 359.0 ms). Counting the
 * changing edge's pulse instead (restart at 1) would give 319 ms.
 * The product stays below 2^32: ramp_pulses resets as soon as it passes
 * 1e6 / working_ns, so it is at most about 2e6.
 */
static inline void eaf_ramp(struct eaf_train *t)
{
	if (t->working_ns <= t->period_ns)
		return;
	t->ramp_pulses++;
	if (t->ramp_pulses * t->working_ns <= EAF_RAMP_LIMIT_NS)
		return;
	if (t->working_ns - t->period_ns > EAF_RAMP_STEP_NS)
		t->working_ns -= EAF_RAMP_STEP_NS;
	else
		t->working_ns = t->period_ns;
	t->ramp_pulses = 0;	/* restart; this edge's pulse is not counted */
}

/*
 * Call at each timer expiry. Toggles the phase and returns the length of
 * the new phase in ns. At the end of a low phase (item 4) it consumes a
 * backlash pulse if any remain, otherwise a counted pulse; when no counted
 * pulses remain it sets *done, leaves the line low and returns 0.
 * A return of 0 does not by itself mean done: a phase can be 0 ns long
 * (the low phase at duty 100, or a phase of a working period below 100 ns).
 * Test *done, which is set only at the end; the caller floors a 0-ns
 * re-arm (Ruling 8).
 */
static inline u32 eaf_train_step(struct eaf_train *t, bool *done)
{
	if (t->high) {
		t->high = false;
		return eaf_phase_ns(t, false);
	}

	if (t->backlash_left) {
		t->backlash_left--;
	} else {
		if (t->remaining)
			t->remaining--;
		if (!t->remaining) {
			*done = true;
			return 0;
		}
	}

	t->high = true;
	eaf_ramp(t);
	return eaf_phase_ns(t, true);
}

#endif /* EAF_LOGIC_H */
