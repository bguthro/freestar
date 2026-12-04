// SPDX-License-Identifier: GPL-2.0
/*
 * zwo-beeper: tone arithmetic, status names and the ring sequence, kept free
 * of kernel calls so they can be tested on the host. u32 arithmetic only (no
 * 64-bit division, which a 32-bit ARM module can't link without a helper).
 *
 * The ring is a pure step function: the module's work item calls
 * beeper_ring_next() for each step and does what it returns (a tone or a
 * wait of *ms, or the end); stop is beeper_ring_stop(). The caller
 * serialises the calls (the module holds a spinlock).
 *
 * Written from docs/specs/drivers/zwo-beeper.md ("Device-tree binding",
 * "Userspace interface" and "Behaviour"), seestar-os commit 24e6237, and the
 * rulings in docs/superpowers/plans/2026-12-03-open-zwo-beeper.md.
 * Clean room: no ZWO code.
 */
#ifndef BEEPER_LOGIC_H
#define BEEPER_LOGIC_H

#include "zwo_compat.h"

/* SET_FREQ and the freq attribute accept 20-20000 Hz (spec "ioctls"). */
#define BEEPER_FREQ_MIN		20
#define BEEPER_FREQ_MAX		20000

/* Defaults after probe (spec "Behaviour"). */
#define BEEPER_DEFAULT_FREQ		1000
#define BEEPER_DEFAULT_DURATION_MS	1000
#define BEEPER_DEFAULT_INTERVALS_MS	1000
#define BEEPER_DEFAULT_COUNTS		1
#define BEEPER_DEFAULT_DUTY		50

/* GET_STATUS values (spec "ioctls"). */
enum beeper_status {
	BEEPER_UNUSED	= 0,
	BEEPER_RINGING	= 1,
	BEEPER_AWAITING	= 2,
};

/* What the status attribute accepts. */
enum beeper_cmd {
	BEEPER_CMD_STOP	= 0,
	BEEPER_CMD_START = 1,
};

/* One step of a ring. */
enum beeper_act {
	BEEPER_ACT_DONE,	/* the ring is over (ended or stopped) */
	BEEPER_ACT_TONE,	/* PWM on for *ms, then off */
	BEEPER_ACT_WAIT,	/* silence for *ms */
};

/* The settings; a ring keeps a copy taken when it begins. */
struct beeper_cfg {
	u32 freq;	/* Hz */
	u32 duration;	/* tone length, ms */
	u32 counts;	/* number of tones */
	u32 intervals;	/* silence between tones, ms */
	u32 duty;	/* percent; above 100 keeps the PWM's duty */
};

struct beeper_ring {
	struct beeper_cfg cfg;
	u32 status;	/* enum beeper_status */
	u32 rung;	/* tones started so far */
	bool waited;	/* the interval before tone rung + 1 is done */
	bool stopped;
};

static inline bool beeper_freq_valid(u32 hz)
{
	return hz >= BEEPER_FREQ_MIN && hz <= BEEPER_FREQ_MAX;
}

/*
 * The default frequency from the optional "beeper-hz" property. read_ret is
 * the property read's result (non-zero: absent or unreadable). A value of 0
 * or outside 20-20000 also gives 1000 Hz (ruling; stock does not validate
 * it, and 0 would divide by zero).
 */
static inline u32 beeper_dt_freq(int read_ret, u32 hz)
{
	if (read_ret || !beeper_freq_valid(hz))
		return BEEPER_DEFAULT_FREQ;
	return hz;
}

/* Period in ns, 10^9 / hz, truncated. 0 for hz 0 (never divides by 0). */
static inline u32 beeper_period_ns(u32 hz)
{
	return hz ? 1000000000u / hz : 0;
}

/*
 * The duty in ns: pct % of period_ns, rounded to the nearest ns (halves
 * up). Above 100 % the PWM's current duty cur_ns is kept (spec). Computed
 * as period / 100 x pct plus the rounded rest, which is exact and stays in
 * u32 for any period: period x pct itself can exceed 2^32 (20 Hz is 5e7 ns).
 */
static inline u32 beeper_duty_ns(u32 period_ns, u32 pct, u32 cur_ns)
{
	if (pct > 100)
		return cur_ns;
	return period_ns / 100 * pct + (period_ns % 100 * pct + 50) / 100;
}

/* "Unused", "Ringing" or "Awaiting"; NULL for any other value. */
static inline const char *beeper_status_name(u32 status)
{
	switch (status) {
	case BEEPER_UNUSED:
		return "Unused";
	case BEEPER_RINGING:
		return "Ringing";
	case BEEPER_AWAITING:
		return "Awaiting";
	default:
		return NULL;
	}
}

/* s equals want, or want plus one trailing newline (as sysfs_streq). */
static inline bool beeper_streq(const char *s, const char *want)
{
	while (*want && *s == *want) {
		s++;
		want++;
	}
	if (*want)
		return false;
	return s[0] == '\0' || (s[0] == '\n' && s[1] == '\0');
}

/* The status value for a status name, or -EINVAL. */
static inline int beeper_status_parse(const char *s)
{
	u32 i;

	for (i = BEEPER_UNUSED; i <= BEEPER_AWAITING; i++)
		if (beeper_streq(s, beeper_status_name(i)))
			return (int)i;
	return -EINVAL;
}

/* A write to the status attribute: "start" or "stop", else -EINVAL. */
static inline int beeper_cmd_parse(const char *s)
{
	if (beeper_streq(s, "start"))
		return BEEPER_CMD_START;
	if (beeper_streq(s, "stop"))
		return BEEPER_CMD_STOP;
	return -EINVAL;
}

/*
 * Start a ring with a copy of cfg. Only when Unused: otherwise -EBUSY (the
 * ioctl turns this into -EINVAL, sysfs keeps -EBUSY). Returns 1 when there
 * is a ring to run (Ringing; queue the work), 0 for counts 0 (nothing
 * rings, the status stays Unused).
 */
static inline int beeper_ring_begin(struct beeper_ring *r,
				    const struct beeper_cfg *cfg)
{
	if (r->status != BEEPER_UNUSED)
		return -EBUSY;
	r->cfg = *cfg;
	r->rung = 0;
	r->waited = false;
	r->stopped = false;
	if (cfg->counts == 0)
		return 0;
	r->status = BEEPER_RINGING;
	return 1;
}

/*
 * The next step, and the status during it. Every tone but the first is
 * preceded by a wait of cfg.intervals (Awaiting); each tone lasts
 * cfg.duration (Ringing). After the last tone, or once stopped: DONE, status
 * Unused. *ms is 0 for DONE; a 0 ms tone or wait is still returned, and the
 * caller skips the wait (ruling: 0 means no wait).
 */
static inline enum beeper_act beeper_ring_next(struct beeper_ring *r, u32 *ms)
{
	*ms = 0;
	if (r->stopped || r->rung >= r->cfg.counts) {
		r->status = BEEPER_UNUSED;
		return BEEPER_ACT_DONE;
	}
	if (r->rung > 0 && !r->waited) {
		r->waited = true;
		r->status = BEEPER_AWAITING;
		*ms = r->cfg.intervals;
		return BEEPER_ACT_WAIT;
	}
	r->waited = false;
	r->rung++;
	r->status = BEEPER_RINGING;
	*ms = r->cfg.duration;
	return BEEPER_ACT_TONE;
}

/*
 * Stop: the status is Unused at once and the next step is DONE. Returns
 * whether a ring was running (false: it was Unused, stop does nothing).
 */
static inline bool beeper_ring_stop(struct beeper_ring *r)
{
	bool busy = r->status != BEEPER_UNUSED;

	r->stopped = true;
	r->status = BEEPER_UNUSED;
	return busy;
}

#endif /* BEEPER_LOGIC_H */
