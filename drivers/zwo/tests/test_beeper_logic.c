// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for beeper_logic.h.
 * Written from docs/specs/drivers/zwo-beeper.md ("Device-tree binding",
 * "Userspace interface" and "Behaviour"), seestar-os commit 24e6237, and the
 * rulings in docs/superpowers/plans/2026-12-03-open-zwo-beeper.md.
 */
#include <string.h>

#include "check.h"
#include "../zwo-beeper/beeper_logic.h"

static const struct beeper_cfg dflt = {
	.freq = BEEPER_DEFAULT_FREQ, .duration = BEEPER_DEFAULT_DURATION_MS,
	.counts = BEEPER_DEFAULT_COUNTS, .intervals = BEEPER_DEFAULT_INTERVALS_MS,
	.duty = BEEPER_DEFAULT_DUTY,
};

static void test_defaults(void)
{
	CHECK(BEEPER_DEFAULT_FREQ == 1000);
	CHECK(BEEPER_DEFAULT_DURATION_MS == 1000);
	CHECK(BEEPER_DEFAULT_INTERVALS_MS == 1000);
	CHECK(BEEPER_DEFAULT_COUNTS == 1);
	CHECK(BEEPER_DEFAULT_DUTY == 50);
}

static void test_freq_bounds(void)
{
	CHECK(!beeper_freq_valid(0));
	CHECK(!beeper_freq_valid(19));
	CHECK(beeper_freq_valid(20));
	CHECK(beeper_freq_valid(1000));
	CHECK(beeper_freq_valid(20000));
	CHECK(!beeper_freq_valid(20001));
	CHECK(!beeper_freq_valid(0xFFFFFFFFu));
}

/* beeper-hz: absent (read error), 0 or out of range gives 1000 (ruling). */
static void test_dt_freq(void)
{
	CHECK(beeper_dt_freq(-22, 0) == 1000);		/* property absent */
	CHECK(beeper_dt_freq(-22, 4000) == 1000);	/* not read: ignored */
	CHECK(beeper_dt_freq(0, 0) == 1000);		/* stock: divide by 0 */
	CHECK(beeper_dt_freq(0, 19) == 1000);
	CHECK(beeper_dt_freq(0, 20001) == 1000);
	CHECK(beeper_dt_freq(0, 20) == 20);
	CHECK(beeper_dt_freq(0, 2700) == 2700);
	CHECK(beeper_dt_freq(0, 20000) == 20000);
}

static void test_period(void)
{
	CHECK(beeper_period_ns(1000) == 1000000);
	CHECK(beeper_period_ns(20) == 50000000);
	CHECK(beeper_period_ns(20000) == 50000);
	CHECK(beeper_period_ns(3) == 333333333);	/* truncated */
	CHECK(beeper_period_ns(0) == 0);		/* never divides by 0 */
}

static void test_duty(void)
{
	/* 1000 Hz at 50 %. */
	CHECK(beeper_duty_ns(1000000, 50, 7) == 500000);
	/* 20 Hz: period x duty overflows u32, the result must not. */
	CHECK(beeper_duty_ns(50000000, 50, 7) == 25000000);
	CHECK(beeper_duty_ns(50000000, 99, 7) == 49500000);
	CHECK(beeper_duty_ns(50000000, 100, 7) == 50000000);
	/* 20000 Hz. */
	CHECK(beeper_duty_ns(50000, 50, 7) == 25000);
	CHECK(beeper_duty_ns(50000, 1, 7) == 500);
	/* Duty 0 and 100. */
	CHECK(beeper_duty_ns(1000000, 0, 7) == 0);
	CHECK(beeper_duty_ns(1000000, 100, 7) == 1000000);
	/* Above 100: the PWM's existing duty is kept. */
	CHECK(beeper_duty_ns(1000000, 101, 7) == 7);
	CHECK(beeper_duty_ns(1000000, 0xFFFFFFFFu, 123) == 123);
	/* Rounded to the nearest ns: 333333333 x 1 % = 3333333.33. */
	CHECK(beeper_duty_ns(333333333, 1, 0) == 3333333);
	/* 333333333 x 50 % = 166666666.5, rounds up. */
	CHECK(beeper_duty_ns(333333333, 50, 0) == 166666667);
	/* 333333333 x 33 % = 109999999.89, rounds up. */
	CHECK(beeper_duty_ns(333333333, 33, 0) == 110000000);
	/* 1e9/19999 = 50002 ns; x 33 % = 16500.66. */
	CHECK(beeper_duty_ns(50002, 33, 0) == 16501);
}

/* Exhaustive: the u32 form equals the exact 64-bit rounding. */
static void test_duty_exact(void)
{
	u32 f, d;

	for (f = BEEPER_FREQ_MIN; f <= BEEPER_FREQ_MAX; f += 7) {
		u32 p = beeper_period_ns(f);

		for (d = 0; d <= 100; d++) {
			u64 want = ((u64)p * d + 50) / 100;

			if (beeper_duty_ns(p, d, 0) != want) {
				CHECK(beeper_duty_ns(p, d, 0) == want);
				return;
			}
		}
	}
}

static void test_status_names(void)
{
	u32 s;

	CHECK(BEEPER_UNUSED == 0 && BEEPER_RINGING == 1 && BEEPER_AWAITING == 2);
	CHECK(strcmp(beeper_status_name(BEEPER_UNUSED), "Unused") == 0);
	CHECK(strcmp(beeper_status_name(BEEPER_RINGING), "Ringing") == 0);
	CHECK(strcmp(beeper_status_name(BEEPER_AWAITING), "Awaiting") == 0);
	CHECK(beeper_status_name(3) == NULL);
	/* Round trip: name -> value -> name. */
	for (s = 0; s <= 2; s++)
		CHECK(beeper_status_parse(beeper_status_name(s)) == (int)s);
	CHECK(beeper_status_parse("Ringing\n") == BEEPER_RINGING);
	CHECK(beeper_status_parse("ringing") == -EINVAL);
	CHECK(beeper_status_parse("") == -EINVAL);
}

/* The status attribute's commands. */
static void test_cmd_parse(void)
{
	CHECK(beeper_cmd_parse("start") == BEEPER_CMD_START);
	CHECK(beeper_cmd_parse("start\n") == BEEPER_CMD_START);	/* echo */
	CHECK(beeper_cmd_parse("stop") == BEEPER_CMD_STOP);
	CHECK(beeper_cmd_parse("stop\n") == BEEPER_CMD_STOP);
	CHECK(beeper_cmd_parse("") == -EINVAL);
	CHECK(beeper_cmd_parse("\n") == -EINVAL);
	CHECK(beeper_cmd_parse("Start") == -EINVAL);
	CHECK(beeper_cmd_parse("start\n\n") == -EINVAL);
	CHECK(beeper_cmd_parse("starts") == -EINVAL);
	CHECK(beeper_cmd_parse("sta") == -EINVAL);
	CHECK(beeper_cmd_parse(" stop") == -EINVAL);
	CHECK(beeper_cmd_parse("1") == -EINVAL);
}

/* Step a ring to its end; record each action and wait, return the count. */
static int run(struct beeper_ring *r, int *acts, u32 *ms, u32 *st, int max)
{
	int n = 0;

	while (n < max) {
		acts[n] = beeper_ring_next(r, &ms[n]);
		st[n] = r->status;
		if (acts[n++] == BEEPER_ACT_DONE)
			break;
	}
	return n;
}

static void test_ring_count0(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	int a[4];
	u32 ms[4], st[4];

	c.counts = 0;
	CHECK(beeper_ring_begin(&r, &c) == 0);		/* nothing to queue */
	CHECK(r.status == BEEPER_UNUSED);
	CHECK(run(&r, a, ms, st, 4) == 1 && a[0] == BEEPER_ACT_DONE);
	CHECK(st[0] == BEEPER_UNUSED);
}

static void test_ring_count1(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	int a[4];
	u32 ms[4], st[4];

	CHECK(beeper_ring_begin(&r, &dflt) == 1);
	CHECK(r.status == BEEPER_RINGING);
	CHECK(run(&r, a, ms, st, 4) == 2);
	CHECK(a[0] == BEEPER_ACT_TONE && ms[0] == 1000 && st[0] == BEEPER_RINGING);
	CHECK(a[1] == BEEPER_ACT_DONE && st[1] == BEEPER_UNUSED);
}

/* Intervals before every tone but the first; no trailing wait. */
static void test_ring_count3(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	static const int want[] = {
		BEEPER_ACT_TONE, BEEPER_ACT_WAIT, BEEPER_ACT_TONE,
		BEEPER_ACT_WAIT, BEEPER_ACT_TONE, BEEPER_ACT_DONE,
	};
	static const u32 want_ms[] = { 100, 250, 100, 250, 100 };
	static const u32 want_st[] = {
		BEEPER_RINGING, BEEPER_AWAITING, BEEPER_RINGING,
		BEEPER_AWAITING, BEEPER_RINGING, BEEPER_UNUSED,
	};
	int a[8], i, n;
	u32 ms[8], st[8];

	c.counts = 3;
	c.duration = 100;
	c.intervals = 250;
	CHECK(beeper_ring_begin(&r, &c) == 1);
	n = run(&r, a, ms, st, 8);
	CHECK(n == 6);
	for (i = 0; i < 6 && i < n; i++) {
		CHECK(a[i] == want[i]);
		CHECK(st[i] == want_st[i]);
		if (i < 5)
			CHECK(ms[i] == want_ms[i]);
	}
	/* Finished: further steps stay done. */
	CHECK(beeper_ring_next(&r, &ms[0]) == BEEPER_ACT_DONE);
	CHECK(r.status == BEEPER_UNUSED);
}

/* Zero duration or interval: the step still happens, with a 0 ms wait. */
static void test_ring_zero_waits(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	int a[8];
	u32 ms[8], st[8];

	c.counts = 2;
	c.duration = 0;
	c.intervals = 0;
	CHECK(beeper_ring_begin(&r, &c) == 1);
	CHECK(run(&r, a, ms, st, 8) == 4);
	CHECK(a[0] == BEEPER_ACT_TONE && ms[0] == 0);
	CHECK(a[1] == BEEPER_ACT_WAIT && ms[1] == 0);
	CHECK(a[2] == BEEPER_ACT_TONE && ms[2] == 0);
	CHECK(a[3] == BEEPER_ACT_DONE);
}

/* The ring uses the settings it began with (snapshot at start). */
static void test_ring_snapshot(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	u32 ms;

	c.counts = 2;
	c.duration = 40;
	CHECK(beeper_ring_begin(&r, &c) == 1);
	c.duration = 999;
	c.counts = 9;
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_TONE && ms == 40);
	CHECK(r.cfg.freq == 1000 && r.cfg.duty == 50);
}

static void test_ring_busy(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	u32 ms;

	c.counts = 2;
	CHECK(beeper_ring_begin(&r, &c) == 1);
	CHECK(beeper_ring_begin(&r, &c) == -EBUSY);		/* Ringing */
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_TONE);
	CHECK(beeper_ring_begin(&r, &c) == -EBUSY);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_WAIT);
	CHECK(beeper_ring_begin(&r, &c) == -EBUSY);		/* Awaiting */
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_TONE);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_DONE);
	CHECK(beeper_ring_begin(&r, &c) == 1);			/* Unused again */
}

static void test_ring_stop_in_tone(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	u32 ms;

	c.counts = 3;
	CHECK(beeper_ring_begin(&r, &c) == 1);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_TONE);
	CHECK(beeper_ring_stop(&r) == true);	/* was busy */
	CHECK(r.status == BEEPER_UNUSED);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_DONE);
	CHECK(r.status == BEEPER_UNUSED);
	CHECK(beeper_ring_begin(&r, &c) == 1);	/* can start again */
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_TONE);
}

static void test_ring_stop_in_interval(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	struct beeper_cfg c = dflt;
	u32 ms;

	c.counts = 3;
	CHECK(beeper_ring_begin(&r, &c) == 1);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_TONE);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_WAIT);
	CHECK(r.status == BEEPER_AWAITING);
	CHECK(beeper_ring_stop(&r) == true);
	CHECK(r.status == BEEPER_UNUSED);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_DONE);
}

/* Stop before the first step (work queued, not yet run), and when idle. */
static void test_ring_stop_edges(void)
{
	struct beeper_ring r = { .status = BEEPER_UNUSED };
	u32 ms;

	CHECK(beeper_ring_stop(&r) == false);	/* Unused: nothing to do */
	CHECK(r.status == BEEPER_UNUSED);
	CHECK(beeper_ring_begin(&r, &dflt) == 1);
	CHECK(beeper_ring_stop(&r) == true);
	CHECK(beeper_ring_next(&r, &ms) == BEEPER_ACT_DONE);
	CHECK(beeper_ring_stop(&r) == false);
}

int main(void)
{
	test_defaults();
	test_freq_bounds();
	test_dt_freq();
	test_period();
	test_duty();
	test_duty_exact();
	test_status_names();
	test_cmd_parse();
	test_ring_count0();
	test_ring_count1();
	test_ring_count3();
	test_ring_zero_waits();
	test_ring_snapshot();
	test_ring_busy();
	test_ring_stop_in_tone();
	test_ring_stop_in_interval();
	test_ring_stop_edges();
	printf("test_beeper_logic: %d failures\n", check_failures);
	return check_exit();
}
