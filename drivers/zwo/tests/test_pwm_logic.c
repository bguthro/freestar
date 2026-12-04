// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for pwm_logic.h.
 * Written from docs/specs/drivers/pwm_gpio.md ("ioctls", "Per-channel PWM"
 * and "Limits enforced"), seestar-os commit d557160.
 */
#include "check.h"
#include "../pwm_gpio/pwm_logic.h"

static void test_check(void)
{
	CHECK(pwm_check(0, 0) == -EINVAL);
	CHECK(pwm_check(100000, 100001) == -EINVAL);
	CHECK(pwm_check(100000, 100000) == 0 && pwm_check(100000, 0) == 0);
	CHECK(pwm_check(1, 1) == 0);			/* no frequency cap */
	CHECK(pwm_check(0xFFFFFFFFu, 0xFFFFFFFFu) == 0);
}

static void test_heater_90(void)	/* stock heater: 100,000 ns, duty% x 1,000 */
{
	struct pwm_chan_t c = { 100000, 90000, true };
	bool l;
	u32 a, b;

	CHECK(!pwm_level_constant(&c, &l));
	a = pwm_step(&c);
	CHECK(c.high == false);
	b = pwm_step(&c);
	CHECK(c.high == true);
	CHECK(a == 10000 && b == 90000);	/* low 10 us, then high 90 us */
}

/* START: begin with high = false, so the first step drives high for duty. */
static void test_start_sequence(void)
{
	struct pwm_chan_t c = { 100000, 20000, false };
	u32 i, high_ns = 0, low_ns = 0;

	for (i = 0; i < 10; i++) {
		u32 d = pwm_step(&c);

		if (c.high)
			high_ns += d;
		else
			low_ns += d;
	}
	CHECK(high_ns == 5 * 20000 && low_ns == 5 * 80000);
	CHECK(c.high == false);		/* even number of toggles */
}

static void test_constants(void)
{
	struct pwm_chan_t z = { 100000, 0, false }, f = { 100000, 100000, false };
	struct pwm_chan_t over = { 100000, 200000, false };
	bool l;

	CHECK(pwm_level_constant(&z, &l) && l == false);
	CHECK(pwm_level_constant(&f, &l) && l == true);
	CHECK(pwm_level_constant(&over, &l) && l == true);
}

static void test_floor(void)
{
	struct pwm_chan_t c = { 100000, 500, true };
	struct pwm_chan_t h = { 100000, 500, false };
	struct pwm_chan_t lo = { 100000, 99999, true };
	struct pwm_chan_t z = { 100000, 0, false };
	struct pwm_chan_t f = { 100000, 100000, true };
	struct pwm_chan_t p0 = { 0, 0, true };

	CHECK(pwm_step(&c) >= PWM_MIN_INTERVAL_NS);
	CHECK(pwm_step(&h) == PWM_MIN_INTERVAL_NS && h.high);	/* 500 ns high */
	CHECK(pwm_step(&lo) == PWM_MIN_INTERVAL_NS && !lo.high);	/* 1 ns low */
	/* Zero-length phases are floored too; pwm_step never returns 0. */
	CHECK(pwm_step(&z) == PWM_MIN_INTERVAL_NS);
	CHECK(pwm_step(&f) == PWM_MIN_INTERVAL_NS);
	CHECK(pwm_step(&p0) == PWM_MIN_INTERVAL_NS);
	CHECK(pwm_step(&p0) == PWM_MIN_INTERVAL_NS);
}

/*
 * A high phase floored to 1 us must not stretch the period: the low phase
 * takes up the difference, so n periods last exactly n x period.
 */
static void test_floor_keeps_period(void)
{
	struct pwm_chan_t c = { 100000, 500, false };
	u64 total = 0, high = 0;
	u32 i, d;

	for (i = 0; i < 2 * 1000; i++) {
		d = pwm_step(&c);
		total += d;
		if (c.high)
			high += d;
	}
	CHECK(total == 1000ull * 100000);
	CHECK(high == 1000ull * PWM_MIN_INTERVAL_NS);	/* 500 ns floored */
}

int main(void)
{
	test_check();
	test_heater_90();
	test_start_sequence();
	test_constants();
	test_floor();
	test_floor_keeps_period();
	printf("test_pwm_logic: %d failures\n", check_failures);
	return check_failures;
}
