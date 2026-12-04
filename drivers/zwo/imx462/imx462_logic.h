// SPDX-License-Identifier: GPL-2.0
/*
 * imx462 (ZWO revision): exposure, crop, identity and PWM arithmetic, kept
 * free of kernel calls so it can be tested on the host
 * (drivers/zwo/tests/test_imx462_logic.c). 32-bit arithmetic, apart from
 * one 64-bit product divided by a 32-bit constant through div_u64() in the
 * kernel (a 32-bit ARM module can't link a plain 64-bit division).
 *
 * Written from docs/specs/drivers/imx462-zwo-delta.md ("Device-tree
 * binding", "Window crop", "Streaming", "Controls" and "sysfs"), seestar-os
 * commit 437b979, and the plan
 * docs/superpowers/plans/2026-12-03-open-imx462.md. Clean room: no ZWO
 * code.
 */
#ifndef IMX462_LOGIC_H
#define IMX462_LOGIC_H

#include "zwo_compat.h"

#ifdef __KERNEL__
#include <linux/math64.h>
#else
typedef uint8_t u8;
typedef uint16_t u16;
typedef int32_t s32;
#endif

/* One register write; addr IMX462_REG_END ends a table. */
struct regval {
	u16 addr;
	u8 val;
};

#define IMX462_REG_END			0xFFFF

/* One frame at 30 fps, ns: the line time is this over the mode's VTS. */
#define IMX462_FRAME_NS			33333333u
/* Exposures of at least 3 s run in slave mode (spec "Controls"). */
#define IMX462_SLAVE_NS			3000000000u

/* Module HWID that probe accepts (spec "Device-tree binding"). */
#define IMX462_HWID_REQUIRED		3

/* XHS pulse width, ns (spec "Streaming"). */
#define IMX462_XHS_DUTY_NS		100

/* Test-pattern menu: "Disabled" and 15 bars (spec "Test pattern"). */
#define IMX462_TEST_PATTERN_ENTRIES	16

/*
 * cam_s_off (spec "sysfs"): default 30; 0..511 accepted; only the low 8
 * bits are written, to 0x300a.
 */
#define IMX462_BLKLEVEL_DEFAULT		30
#define IMX462_BLKLEVEL_MAX		511

/* HDR exposure: the lowest SHS1 (as public's HDR AE path). */
#define IMX462_HDR_SHS1_MIN		2

/* Window crop limits (spec "Window crop"). */
#define IMX462_CROP_MAX_LEFT		1920
#define IMX462_CROP_MAX_TOP		1080
#define IMX462_CROP_MAX_WIDTH		1920
#define IMX462_CROP_MAX_HEIGHT		1080
#define IMX462_CROP_MAX_RIGHT		1944	/* left + width */
#define IMX462_CROP_MAX_BOTTOM		1096	/* top + height */
#define IMX462_CROP_VBLANK		45	/* VTS = height + 45 */

/* The crop table: 11 writes and the end marker. */
#define IMX462_CROP_TABLE_LEN		12

/* The result of an exposure change (spec "Controls"). */
struct imx462_exp {
	bool slave;	/* slave mode: host-timed frames */
	u32 shs1;	/* SHS1, 0x3020-0x3022 */
	u32 vmax;	/* VMAX, 0x3018-0x301a */
	u32 vsync_ms;	/* frame period, ms (used in slave mode only) */
};

/* A crop rectangle, as struct v4l2_rect. */
struct imx462_rect {
	s32 left;
	s32 top;
	u32 width;
	u32 height;
};

/* a * b / 1000, truncated; 0xFFFFFFFF if the result doesn't fit u32. */
static inline u32 imx462_mul_div_1k(u32 a, u32 b)
{
	u64 q;

#ifdef __KERNEL__
	q = div_u64((u64)a * b, 1000u);
#else
	q = (u64)a * b / 1000u;
#endif
	return q > 0xFFFFFFFFu ? 0xFFFFFFFFu : (u32)q;
}

/* Line time in ns: 33,333,333 / vts, truncated (29,629 for VTS 1125). */
static inline u32 imx462_f1h_ns(u32 vts)
{
	return vts ? IMX462_FRAME_NS / vts : 0;
}

/* L3: the number of lines in 3 s, 3,000,000,000 / f1h_ns, truncated. */
static inline u32 imx462_l3_lines(u32 f1h_ns)
{
	return f1h_ns ? IMX462_SLAVE_NS / f1h_ns : 0;
}

/*
 * The slave frame period in ms (spec "Exposure"): exposure lines x the line
 * time truncated to whole microseconds, / 1000, truncated:
 * floor(exposure x floor(f1h_ns / 1000) / 1000). For mode 0 the factor is
 * 29 us, not 29.629. Saturates instead of wrapping.
 */
static inline u32 imx462_vsync_ms(u32 exposure, u32 f1h_ns)
{
	return imx462_mul_div_1k(exposure, f1h_ns / 1000u);
}

/*
 * Decide master or slave mode for an exposure in lines (spec "Exposure").
 *
 * exposure < L3: master mode; VMAX = max(mode_vts, exposure + 2) and
 * SHS1 = VMAX - exposure - 1. Otherwise slave mode; SHS1 = 2 and VMAX is
 * the mode height (the host's XVS defines the frame). mode_vts is the
 * current mode's VTS default (height + 45 after a crop), mode_height its
 * height, f1h_ns the probe-time line time. vsync_ms, the period, is
 * computed in both modes (the driver keeps it as the last period). An
 * f1h_ns of 0 gives L3 = 0, so slave mode; the driver never passes 0.
 */
static inline void imx462_exp_decide(u32 exposure, u32 mode_vts,
				     u32 mode_height, u32 f1h_ns,
				     struct imx462_exp *out)
{
	u32 l3 = imx462_l3_lines(f1h_ns);

	out->vsync_ms = imx462_vsync_ms(exposure, f1h_ns);
	if (exposure < l3) {
		u32 need = exposure + 2;	/* exposure < L3 <= 3e9: no wrap */

		out->slave = false;
		out->vmax = mode_vts > need ? mode_vts : need;
		out->shs1 = out->vmax - exposure - 1;
	} else {
		out->slave = true;
		out->shs1 = 2;
		out->vmax = mode_height;
	}
}

/*
 * A crop rectangle is valid when left <= 1920, top <= 1080, width <= 1920,
 * height <= 1080, left + width <= 1944 and top + height <= 1096 (spec).
 * Negative offsets and an empty rectangle are also rejected (ruling).
 */
static inline bool imx462_crop_valid(const struct imx462_rect *r)
{
	if (r->left < 0 || r->top < 0 || !r->width || !r->height)
		return false;
	if ((u32)r->left > IMX462_CROP_MAX_LEFT ||
	    (u32)r->top > IMX462_CROP_MAX_TOP ||
	    r->width > IMX462_CROP_MAX_WIDTH ||
	    r->height > IMX462_CROP_MAX_HEIGHT)
		return false;
	/* each term is now at most 1920, so the sums can't wrap */
	return (u32)r->left + r->width <= IMX462_CROP_MAX_RIGHT &&
	       (u32)r->top + r->height <= IMX462_CROP_MAX_BOTTOM;
}

/* VTS for a crop height: height + 45 (1125 for 1080). */
static inline u32 imx462_crop_vts(u32 height)
{
	return height + IMX462_CROP_VBLANK;
}

/*
 * Fill the crop table (IMX462_CROP_TABLE_LEN entries) for a valid
 * rectangle: VMAX (0x3018-0x301a), WINPH (0x3040/41, left), WINWH
 * (0x3042/43, width), WINPV (0x303c/3d, top), WINWV (0x303e/3f, height),
 * then the end marker (spec "Register tables").
 */
static inline void imx462_crop_fill(struct regval *t,
				    const struct imx462_rect *r)
{
	u32 vts = imx462_crop_vts(r->height);
	u32 left = (u32)r->left, top = (u32)r->top;
	const struct regval w[IMX462_CROP_TABLE_LEN] = {
		{ 0x3018, vts & 0xFF },
		{ 0x3019, (vts >> 8) & 0xFF },
		{ 0x301a, (vts >> 16) & 0x03 },
		{ 0x3040, left & 0xFF },
		{ 0x3041, (left >> 8) & 0xFF },
		{ 0x3042, r->width & 0xFF },
		{ 0x3043, (r->width >> 8) & 0xFF },
		{ 0x303c, top & 0xFF },
		{ 0x303d, (top >> 8) & 0xFF },
		{ 0x303e, r->height & 0xFF },
		{ 0x303f, (r->height >> 8) & 0xFF },
		{ IMX462_REG_END, 0x00 },
	};
	int i;

	for (i = 0; i < IMX462_CROP_TABLE_LEN; i++)
		t[i] = w[i];
}

/* Module HWID from the id lines: 2 x id0 + id1, each level 0 or 1. */
static inline u32 imx462_hwid(int id0, int id1)
{
	return 2u * !!id0 + !!id1;
}

/* Chip id 0xb2 or 0xf4 (spec "Summary of changes"). */
static inline bool imx462_chip_id_ok(u32 id)
{
	return id == 0xb2 || id == 0xf4;
}

/*
 * The 0x308c value for test-pattern menu entry n (1..15), given its
 * current value cur: (n << 4) | 1 for a pattern (spec "Test pattern", not
 * public's (n - 1) << 4); for 0 (off), cur with bit 0 cleared.
 */
static inline u32 imx462_test_pattern_reg(u32 n, u32 cur)
{
	if (n)
		return ((n << 4) | 1) & 0xFF;
	return cur & ~1u & 0xFF;
}

/* XHS PWM period at probe: max(f1h_ns, the DT period), ns. */
static inline u32 imx462_pwm_period_ns(u32 f1h_ns, u32 dt_period_ns)
{
	return f1h_ns > dt_period_ns ? f1h_ns : dt_period_ns;
}

/* cam_s_off accepts 0..511: the value, taken as unsigned, below 512. */
static inline bool imx462_blklevel_valid(int v)
{
	return (u32)v <= IMX462_BLKLEVEL_MAX;
}

/* The 0x300a byte for a black level: its low 8 bits (spec "sysfs"). */
static inline u32 imx462_blklevel_reg(u32 level)
{
	return level & 0xFF;
}

/*
 * SHS1 for an exposure in HDR mode, as public (VTS - exposure - 1), but
 * never below 2, so it can't wrap (ruling).
 */
static inline u32 imx462_hdr_shs1(u32 vts, u32 exposure)
{
	if (exposure >= vts || vts - exposure - 1 < IMX462_HDR_SHS1_MIN)
		return IMX462_HDR_SHS1_MIN;
	return vts - exposure - 1;
}

/* What set_fmt compares of a mode: its fourcc and current size. */
struct imx462_mode_key {
	u32 pix_fmt;
	u32 width;
	u32 height;
};

static inline u32 imx462_absdiff(u32 a, u32 b)
{
	return a > b ? a - b : b - a;
}

/*
 * set_fmt's mode choice (spec "Format negotiation"): among the n modes
 * whose pix_fmt (a fourcc) equals code, the one nearest in |dw| + |dh| to
 * w x h (each mode's current size); a tie goes to the later mode. Mode 0
 * when none matches.
 */
static inline u32 imx462_pick_mode(const struct imx462_mode_key *m, u32 n,
				   u32 code, u32 w, u32 h)
{
	u32 i, best = 0, best_dist = 0;
	bool found = false;

	for (i = 0; i < n; i++) {
		u32 dist;

		if (m[i].pix_fmt != code)
			continue;
		dist = imx462_absdiff(m[i].width, w) +
		       imx462_absdiff(m[i].height, h);
		if (!found || dist <= best_dist) {
			best = i;
			best_dist = dist;
			found = true;
		}
	}
	return best;
}

#endif /* IMX462_LOGIC_H */
