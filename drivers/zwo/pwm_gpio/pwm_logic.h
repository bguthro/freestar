// SPDX-License-Identifier: GPL-2.0
/*
 * pwm_gpio: the period/duty check and the per-channel software PWM step,
 * kept free of kernel calls so they can be tested on the host. Safe for
 * hardirq context (the module calls pwm_step from its hrtimer callback):
 * pure state and u32 arithmetic, no allocation, no division.
 * Written from docs/specs/drivers/pwm_gpio.md ("ioctls", "Per-channel PWM"
 * and "Limits enforced"), seestar-os commit d557160.
 */
#ifndef PWM_LOGIC_H
#define PWM_LOGIC_H

#include "zwo_compat.h"

/* The next timer interval is never shorter than 1 us (package build). */
#define PWM_MIN_INTERVAL_NS	1000

/*
 * One channel's PWM. Each period the line is raw high for duty_ns, then
 * raw low for period_ns - duty_ns. high is the level currently driven.
 */
struct pwm_chan_t {
	u32 period_ns;
	u32 duty_ns;
	bool high;
};

/* SET_PWM and START: period_ns must be non-zero and duty_ns <= period_ns. */
static inline int pwm_check(u32 period_ns, u32 duty_ns)
{
	if (period_ns == 0 || duty_ns > period_ns)
		return -EINVAL;
	return 0;
}

/*
 * True when the waveform has no edges, with the level to hold in *level:
 * duty_ns == 0 holds low, duty_ns >= period_ns holds high. In that case the
 * caller drives the level once and arms no timer. False means the channel
 * toggles; *level is then left untouched.
 */
static inline bool pwm_level_constant(const struct pwm_chan_t *c, bool *level)
{
	if (c->duty_ns == 0) {
		*level = false;
		return true;
	}
	if (c->duty_ns >= c->period_ns) {
		*level = true;
		return true;
	}
	return false;
}

/*
 * Toggle c->high and return how long the new level lasts, in ns: duty_ns
 * for high, period_ns - duty_ns for low. The caller drives c->high and
 * re-arms the timer for the returned interval.
 *
 * The PWM is continuous, so there is no "done" result: the return value is
 * always an interval and never 0. Phases shorter than PWM_MIN_INTERVAL_NS,
 * including 0-length ones, are stretched to it, as the stock driver does.
 * Whether the channel should toggle at all is a separate question answered
 * by pwm_level_constant() (and a zero period is rejected by pwm_check());
 * if pwm_step is called anyway for such a channel it still returns the
 * 1 us floor rather than 0, so a timer is never re-armed at 0 ns.
 *
 * To START a channel, set high = false and call pwm_step once: the line
 * goes high for the first duty_ns.
 */
static inline u32 pwm_step(struct pwm_chan_t *c)
{
	u32 ns;

	c->high = !c->high;
	if (c->high)
		ns = c->duty_ns;
	else
		ns = c->duty_ns < c->period_ns ? c->period_ns - c->duty_ns : 0;
	return ns < PWM_MIN_INTERVAL_NS ? PWM_MIN_INTERVAL_NS : ns;
}

#endif /* PWM_LOGIC_H */
