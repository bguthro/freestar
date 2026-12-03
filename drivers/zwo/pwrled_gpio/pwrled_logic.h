// SPDX-License-Identifier: GPL-2.0
/*
 * pwrled_gpio: command parsing, command decoding and the breathe ramp,
 * kept free of kernel calls so they can be tested on the host.
 * Written from docs/specs/drivers/pwrled_gpio.md ("write" and "Behaviour"),
 * seestar-os commit 98194cd.
 */
#ifndef PWRLED_LOGIC_H
#define PWRLED_LOGIC_H

#include "zwo_compat.h"

#define PWRLED_MAX_WRITE		20
#define PWRLED_MAX_CMD			12

#define PWRLED_BLINK_NS			1000000000	/* 1 s on, 1 s off */
#define PWRLED_FIRST_EDGE_NS		1000000		/* first edge 1 ms after write */
#define PWRLED_BREATHE_PERIOD_NS	1000000		/* 1 kHz software PWM */
#define PWRLED_BREATHE_STEP_NS		10000		/* on-time step: 10 us */
#define PWRLED_BREATHE_STEP_PERIODS	25		/* periods per step */

/* Line mask bits: bit 0 = line 0 (group A), bit 1 = B, bit 2 = C. */
#define PWRLED_LINE_A			(1u << 0)
#define PWRLED_LINE_B			(1u << 1)
#define PWRLED_LINE_C			(1u << 2)

enum pwrled_pattern { PWRLED_OFF, PWRLED_STEADY, PWRLED_BLINK, PWRLED_BREATHE };

/*
 * Parse a write payload. Only the exact strings "0" to "12" are valid: no
 * sign, no leading zero, no trailing newline. Anything else, including a
 * payload longer than 20 bytes, is -EFAULT (as the stock driver returns).
 */
static inline int pwrled_parse(const char *buf, size_t len, int *cmd)
{
	int val;

	/* "0".."12" are at most 2 bytes, so this also rejects > 20 bytes. */
	if (len == 0 || len > 2)
		return -EFAULT;
	if (buf[0] < '0' || buf[0] > '9')
		return -EFAULT;
	val = buf[0] - '0';
	if (len == 2) {
		if (val == 0 || buf[1] < '0' || buf[1] > '9')
			return -EFAULT;
		val = val * 10 + (buf[1] - '0');
	}
	if (val > PWRLED_MAX_CMD)
		return -EFAULT;
	*cmd = val;
	return 0;
}

/*
 * Map a valid command (0..12) to the lines it lights and its pattern.
 * 1-9: groups A, B, A+B cycling, steady/blink/breathe in threes.
 * 10-12: group C steady/blink/breathe. 0 (or anything else): off.
 */
static inline void pwrled_decode(int cmd, u32 *line_mask,
				 enum pwrled_pattern *pat)
{
	static const u32 groups[3] = {
		PWRLED_LINE_A, PWRLED_LINE_B, PWRLED_LINE_A | PWRLED_LINE_B,
	};

	if (cmd >= 1 && cmd <= 9) {
		*line_mask = groups[(cmd - 1) % 3];
		*pat = (enum pwrled_pattern)(PWRLED_STEADY + (cmd - 1) / 3);
	} else if (cmd >= 10 && cmd <= PWRLED_MAX_CMD) {
		*line_mask = PWRLED_LINE_C;
		*pat = (enum pwrled_pattern)(PWRLED_STEADY + (cmd - 10));
	} else {
		*line_mask = 0;
		*pat = PWRLED_OFF;
	}
}

/*
 * Breathe ramp state. on_ns is the on-time of the current 1 ms period; it
 * starts at 0 and moves 10 us every 25 periods up to the full 1 ms and back.
 * At either end the direction flips, and that period has a zero-length
 * phase (all off at 0, all on at 1 ms).
 */
struct pwrled_breathe {
	u32 on_ns;
	int dir;	/* +1 brightening, -1 dimming */
	u32 periods;	/* periods since the last step */
};

static inline void pwrled_breathe_init(struct pwrled_breathe *b)
{
	b->on_ns = 0;
	b->dir = 1;
	b->periods = 0;
}

/* Call once per PWRLED_BREATHE_PERIOD_NS period. */
static inline void pwrled_breathe_period(struct pwrled_breathe *b)
{
	if (++b->periods < PWRLED_BREATHE_STEP_PERIODS)
		return;
	b->periods = 0;
	if (b->dir > 0)
		b->on_ns += PWRLED_BREATHE_STEP_NS;
	else
		b->on_ns -= PWRLED_BREATHE_STEP_NS;
	if (b->on_ns >= PWRLED_BREATHE_PERIOD_NS) {
		b->on_ns = PWRLED_BREATHE_PERIOD_NS;
		b->dir = -1;
	} else if (b->on_ns == 0) {
		b->dir = 1;
	}
}

#endif /* PWRLED_LOGIC_H */
