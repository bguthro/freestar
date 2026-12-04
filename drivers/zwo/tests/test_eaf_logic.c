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

/* From 1 ms the ramp takes one 1 us step every second pulse. */
static void test_ramp_rate(void)
{
	struct eaf_train t;
	bool d = false;
	u64 ns;
	int edges;

	eaf_train_start(&t, 500000, 50, 0, 0);
	eaf_train_step(&t, &d);			/* low */
	eaf_train_step(&t, &d);			/* 2nd rising edge */
	CHECK(t.working_ns == 999000);
	eaf_train_step(&t, &d);
	eaf_train_step(&t, &d);			/* 3rd: no change */
	CHECK(t.working_ns == 999000);
	eaf_train_step(&t, &d);
	eaf_train_step(&t, &d);			/* 4th */
	CHECK(t.working_ns == 998000);

	/* Whole ramp, 1 ms -> 0.5 ms: 500 steps, each two pulses long. */
	eaf_train_start(&t, 500000, 50, 0, 0);
	ns = 500000;				/* first high phase */
	edges = 1;
	while (t.working_ns > 500000) {
		ns += eaf_train_step(&t, &d);
		if (t.high)
			edges++;
	}
	CHECK(edges == 1000);	/* change k on edge 2k */
	CHECK(ns > 745000000 && ns < 755000000);
}

/*
 * Stock's ramp_500us_duration (OBSERVED 2026-12-02): 400 pulses at 0.5 ms
 * took 359.0 and 359.9 ms from the first decrement to remaining 0.
 */
static void test_ramp_400_matches_stock(void)
{
	struct eaf_train t;
	bool d = false;
	u64 ns, first = 0;

	eaf_train_start(&t, 500000, 50, 400, 0);
	ns = eaf_phase_ns(&t, true);
	for (;;) {
		u32 next = eaf_train_step(&t, &d);

		if (!first && t.remaining < 400)
			first = ns;
		if (d)
			break;
		ns += next;
	}
	ns -= first;
	CHECK(ns > 355000000 && ns < 363000000);	/* stock 359.0-359.9 ms */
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

/*
 * At or above 1 ms the working period is the requested one throughout. The
 * control (999,000 ns) must ramp, so an implementation that never touches
 * working_ns fails here too.
 */
static void test_no_ramp_above_1ms(void)
{
	struct eaf_train t;
	bool d = false;
	u32 ns;
	int bad = 0;

	eaf_train_start(&t, 1500000, 50, 50, 0);
	while (!d) {
		ns = eaf_train_step(&t, &d);
		if (!d && ns != 750000)
			bad++;
	}
	CHECK(bad == 0 && t.working_ns == 1500000);

	d = false;
	eaf_train_start(&t, 1000000, 50, 50, 0);
	while (!d)
		eaf_train_step(&t, &d);
	CHECK(t.working_ns == 1000000);

	/* Control: just below 1 ms, the second rising edge steps to 999 us. */
	d = false;
	eaf_train_start(&t, 999000, 50, 50, 0);
	CHECK(t.working_ns == 1000000);
	eaf_train_step(&t, &d);
	eaf_train_step(&t, &d);
	CHECK(t.working_ns == 999000);
}

/* Count 0 is unlimited: remaining starts at 0xFFFFFFFF and counts down. */
static void test_unlimited_counts_down(void)
{
	struct eaf_train t;
	bool d = false;
	int i;

	eaf_train_start(&t, 1500000, 50, 0, 0);
	CHECK(t.remaining == 0xFFFFFFFFu);
	for (i = 0; i < 3; i++) {
		eaf_train_step(&t, &d);		/* high ends */
		eaf_train_step(&t, &d);		/* low ends: one counted */
	}
	CHECK(!d && t.remaining == 0xFFFFFFFFu - 3);
}

/* Duty 100: the low phase is 0 ns (the module floors the re-arm, Ruling 8). */
static void test_duty_100_zero_low_phase(void)
{
	struct eaf_train t;
	bool d = false;
	u32 lo, hi;

	eaf_train_start(&t, 1500000, 100, 2, 0);
	CHECK(eaf_phase_ns(&t, true) == 1500000);
	lo = eaf_train_step(&t, &d);
	CHECK(lo == 0 && !d && !t.high);	/* 0 ns, but not done */
	hi = eaf_train_step(&t, &d);
	CHECK(hi == 1500000 && !d && t.high);
}

/* The high phase returned on a ramping edge is at the new working period. */
static void test_ramp_edge_uses_new_period(void)
{
	struct eaf_train t;
	bool d = false;
	u32 lo, hi;

	eaf_train_start(&t, 500000, 50, 0, 0);
	lo = eaf_train_step(&t, &d);		/* low, still at 1 ms */
	hi = eaf_train_step(&t, &d);		/* 2nd rising edge: 999 us */
	CHECK(lo == 500000);
	CHECK(t.working_ns == 999000 && hi == 50 * (999000 / 100));
}

int main(void)
{
	test_count_and_backlash();
	test_end_state();
	test_phases_and_rounding();
	test_checks();
	test_ramp_500us();
	test_ramp_rate();
	test_ramp_400_matches_stock();
	test_ramp_clamps();
	test_no_ramp_above_1ms();
	test_unlimited_counts_down();
	test_duty_100_zero_low_phase();
	test_ramp_edge_uses_new_period();
	printf("test_eaf_logic: %d failures\n", check_failures);
	return check_failures;
}
