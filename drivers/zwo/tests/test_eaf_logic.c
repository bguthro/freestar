// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for eaf_logic.h.
 * Written from docs/specs/drivers/eaf.md, seestar-os commit cc9bedd.
 */
#include "check.h"
#include "../eaf/eaf_logic.h"

/* Run a train to the end and count rising edges. */
static int highs(struct eaf_train *t)
{
	bool done = false;
	int n = 1;	/* START drives the line high */

	while (!done) {
		eaf_train_step(t, &done);
		if (!done && t->high)
			n++;
	}
	return n;
}

static void test_count_and_backlash(void)
{
	struct eaf_train t;
	bool d = false;

	eaf_train_start(&t, 1500000, 50, 100, 0);
	CHECK(highs(&t) == 100);
	eaf_train_start(&t, 1500000, 50, 10, 3);
	CHECK(highs(&t) == 13);
	eaf_train_start(&t, 1500000, 50, 10, 3);
	eaf_train_step(&t, &d);
	eaf_train_step(&t, &d);	/* first pulse ends: a backlash pulse */
	CHECK(t.remaining == 10 && t.backlash_left == 2);
}

static void test_end_state(void)
{
	struct eaf_train t;
	bool d = false;

	eaf_train_start(&t, 1500000, 50, 1, 0);
	CHECK(t.high);
	eaf_train_step(&t, &d);		/* high ends */
	CHECK(!d && !t.high);
	eaf_train_step(&t, &d);		/* low ends: the only pulse is counted */
	CHECK(d && !t.high && t.remaining == 0);
}

static void test_phases_and_rounding(void)
{
	struct eaf_train t;
	bool d = false;
	u32 lo, hi;

	eaf_train_start(&t, 1500050, 50, 5, 0);
	lo = eaf_train_step(&t, &d);
	hi = eaf_train_step(&t, &d);
	CHECK(lo == 750000 && hi == 750000);	/* 50 x floor(1500050/100) */
}

static void test_checks(void)
{
	CHECK(eaf_check_set(101) == -EINVAL && eaf_check_set(100) == 0);
	CHECK(eaf_check_start(0, 50) == -EINVAL);
	CHECK(eaf_check_start(1500000, 0) == -EINVAL);
	CHECK(eaf_check_start(1500000, 101) == -EINVAL);
	CHECK(eaf_check_start(1500000, 1) == 0);
	CHECK(eaf_stored_count(0) == 0xFFFFFFFFu && eaf_stored_count(7) == 7);
}

static void test_ramp_500us(void)
{
	struct eaf_train t;
	bool d = false;
	u32 prev;
	int i;

	eaf_train_start(&t, 500000, 50, 0, 0);	/* unlimited */
	CHECK(t.working_ns == 1000000);
	prev = t.working_ns;
	for (i = 0; i < 200000 && t.working_ns > 500000; i++) {
		eaf_train_step(&t, &d);
		CHECK(prev - t.working_ns == 0 ||
		      prev - t.working_ns == EAF_RAMP_STEP_NS);
		prev = t.working_ns;
	}
	CHECK(t.working_ns == 500000 && !d);
	for (i = 0; i < 1000; i++)
		eaf_train_step(&t, &d);
	CHECK(t.working_ns == 500000 && !d);	/* never below period */
}

/* At 1 ms the ramp takes one 1 us step per pulse, i.e. per millisecond. */
static void test_ramp_rate(void)
{
	struct eaf_train t;
	bool d = false;
	u32 ns = 0;

	eaf_train_start(&t, 500000, 50, 0, 0);
	ns += eaf_train_step(&t, &d);		/* low */
	ns += eaf_train_step(&t, &d);		/* 2nd rising edge */
	CHECK(t.working_ns == 999000);
	ns += eaf_train_step(&t, &d);
	ns += eaf_train_step(&t, &d);		/* 3rd rising edge */
	CHECK(t.working_ns == 998000);

	/* Whole ramp, 1 ms -> 0.5 ms: 500 steps of about 0.75 ms each. */
	eaf_train_start(&t, 500000, 50, 0, 0);
	ns = 500000;				/* first high phase */
	while (t.working_ns > 500000)
		ns += eaf_train_step(&t, &d);
	CHECK(ns > 350000000 && ns < 400000000);
}

static void test_ramp_clamps(void)
{
	struct eaf_train t;
	bool d = false;
	int i;

	/* Period not a multiple of the 1 us step: must stop exactly at it. */
	eaf_train_start(&t, 999500, 50, 0, 0);
	for (i = 0; i < 100; i++)
		eaf_train_step(&t, &d);
	CHECK(t.working_ns == 999500);
}

static void test_no_ramp_above_1ms(void)
{
	struct eaf_train t;
	bool d = false;

	eaf_train_start(&t, 1500000, 50, 50, 0);
	while (!d)
		eaf_train_step(&t, &d);
	CHECK(t.working_ns == 1500000);
}

int main(void)
{
	test_count_and_backlash();
	test_end_state();
	test_phases_and_rounding();
	test_checks();
	test_ramp_500us();
	test_ramp_rate();
	test_ramp_clamps();
	test_no_ramp_above_1ms();
	printf("test_eaf_logic: %d failures\n", check_failures);
	return check_failures;
}
