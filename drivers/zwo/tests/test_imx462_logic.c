// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for imx462_logic.h.
 * Written from docs/specs/drivers/imx462-zwo-delta.md ("Device-tree
 * binding", "Window crop", "Streaming", "Controls" and "sysfs"), seestar-os
 * commit 437b979, and the plan
 * docs/superpowers/plans/2026-12-03-open-imx462.md.
 */
#include "check.h"
#include "../imx462/imx462_logic.h"
#include "../imx462/imx462_regs.h"

/* f1h_ns = 33,333,333 / VTS default (spec "Streaming"). */
static void test_f1h(void)
{
	CHECK(imx462_f1h_ns(1125) == 29629);	/* mode 0 */
	CHECK(imx462_f1h_ns(2250) == 14814);	/* mode 1 */
	CHECK(imx462_f1h_ns(0) == 0);		/* never divides by 0 */
}

/* L3 = 3,000,000,000 / f1h_ns, about 101,250 for mode 0 (spec "Controls"). */
static void test_l3(void)
{
	u32 l3 = imx462_l3_lines(29629);

	CHECK(l3 == 101252);
	CHECK(l3 > 101000 && l3 < 101500);
	CHECK(imx462_l3_lines(0) == 0);
}

/*
 * exposure < L3: master; VMAX = max(mode VTS default, exp + 2), SHS1 =
 * VMAX - exp - 1 (spec "Exposure"). Arguments: exposure, the mode's VTS
 * default (height + 45 after a crop), the mode height, f1h_ns.
 */
static void test_exposure_master(void)
{
	struct imx462_exp e;

	imx462_exp_decide(1000, 1125, 1080, 29629, &e);
	CHECK(!e.slave);
	CHECK(e.vmax == 1125);			/* max(1125, 1002) */
	CHECK(e.shs1 == 1125 - 1001);
	CHECK(e.vsync_ms == 29);		/* 1000 x 29 / 1000, kept */

	imx462_exp_decide(2, 1125, 1080, 29629, &e);	/* mode 0 default */
	CHECK(!e.slave);
	CHECK(e.vmax == 1125);
	CHECK(e.shs1 == 1122);
	CHECK(e.vsync_ms == 0);

	imx462_exp_decide(5000, 1125, 1080, 29629, &e);	/* past the frame */
	CHECK(!e.slave);
	CHECK(e.vmax == 5002);
	CHECK(e.shs1 == 1);			/* 5002 - 5000 - 1 */

	imx462_exp_decide(1123, 1125, 1080, 29629, &e);	/* exp + 2 == VTS */
	CHECK(e.vmax == 1125);
	CHECK(e.shs1 == 1);

	imx462_exp_decide(100, 765, 720, 29629, &e);	/* after a 720 crop */
	CHECK(e.vmax == 765);
	CHECK(e.shs1 == 664);
}

/* The threshold: L3 - 1 is master, L3 is slave (spec "Exposure"). */
static void test_exposure_threshold(void)
{
	struct imx462_exp e;
	u32 l3 = imx462_l3_lines(29629);

	imx462_exp_decide(l3 - 1, 1125, 1080, 29629, &e);
	CHECK(!e.slave);
	CHECK(e.vmax == l3 + 1);
	CHECK(e.shs1 == 1);

	imx462_exp_decide(l3, 1125, 1080, 29629, &e);
	CHECK(e.slave);
	CHECK(e.shs1 == 2);
	CHECK(e.vmax == 1080);			/* the mode height */
	CHECK(e.vsync_ms == imx462_vsync_ms(l3, 29629));
	CHECK(e.vsync_ms == 2936);		/* 101252 x 29 / 1000 */

	/* slave VMAX is the (cropped) mode height */
	imx462_exp_decide(l3, 765, 720, 29629, &e);
	CHECK(e.slave);
	CHECK(e.vmax == 720);
}

/*
 * vsync_ms = floor(exposure x floor(f1h_ns / 1000) / 1000) (spec
 * "Exposure"): 29 us for mode 0. 5000 ms converted at 30 us per line is
 * 166,666 lines, which gives the observed 4833 ms.
 */
static void test_vsync_ms(void)
{
	CHECK(imx462_vsync_ms(166666, 29629) == 4833);
	CHECK(imx462_vsync_ms(168754, 29629) == 4893);
	CHECK(imx462_vsync_ms(166656, 29629) == 4833);
	CHECK(imx462_vsync_ms(166689, 29629) == 4833);
	CHECK(imx462_vsync_ms(166690, 29629) == 4834);
	CHECK(imx462_vsync_ms(0, 29629) == 0);
	CHECK(imx462_vsync_ms(1000000, 1000) == 1000);
	CHECK(imx462_vsync_ms(1000000, 1999) == 1000);	/* us truncated */
	CHECK(imx462_vsync_ms(66666666, 29629) == 1933333);	/* the max */
	/* saturates rather than wrapping */
	CHECK(imx462_vsync_ms(0xFFFFFFFFu, 0xFFFFFFFFu) == 0xFFFFFFFFu);
}

static struct imx462_rect rect(int l, int t, u32 w, u32 h)
{
	struct imx462_rect r = { .left = l, .top = t, .width = w, .height = h };

	return r;
}

/* Crop bounds (spec "Window crop"). */
static void test_crop_valid(void)
{
	struct imx462_rect r;

	r = rect(0, 0, 1920, 1080);
	CHECK(imx462_crop_valid(&r));		/* default */
	r = rect(24, 16, 1920, 1080);
	CHECK(imx462_crop_valid(&r));		/* both sums at the limit */
	r = rect(25, 0, 1920, 1080);
	CHECK(!imx462_crop_valid(&r));		/* left + width 1945 */
	r = rect(0, 17, 1920, 1080);
	CHECK(!imx462_crop_valid(&r));		/* top + height 1097 */
	r = rect(0, 0, 1921, 100);
	CHECK(!imx462_crop_valid(&r));		/* width > 1920 */
	r = rect(0, 0, 100, 1081);
	CHECK(!imx462_crop_valid(&r));		/* height > 1080 */
	r = rect(1920, 0, 24, 100);
	CHECK(imx462_crop_valid(&r));		/* left at its limit */
	r = rect(1921, 0, 23, 100);
	CHECK(!imx462_crop_valid(&r));		/* left > 1920 */
	r = rect(0, 1080, 100, 16);
	CHECK(imx462_crop_valid(&r));		/* top at its limit */
	r = rect(0, 1081, 100, 15);
	CHECK(!imx462_crop_valid(&r));		/* top > 1080 */
	r = rect(-1, 0, 100, 100);
	CHECK(!imx462_crop_valid(&r));		/* negative (ruling) */
	r = rect(0, -1, 100, 100);
	CHECK(!imx462_crop_valid(&r));
	r = rect(0, 0, 0, 100);
	CHECK(!imx462_crop_valid(&r));		/* empty (ruling) */
	r = rect(0, 0, 100, 0);
	CHECK(!imx462_crop_valid(&r));
	r = rect(0, 0, 0xFFFFFFFFu, 1);
	CHECK(!imx462_crop_valid(&r));		/* no wrap in the sums */
	r = rect(0x7FFFFFFF, 0, 0x80000002u, 1);
	CHECK(!imx462_crop_valid(&r));
}

static void test_crop_vts(void)
{
	CHECK(imx462_crop_vts(1080) == 1125);
	CHECK(imx462_crop_vts(720) == 765);
	CHECK(imx462_crop_vts(1) == 46);
}

static const struct regval crop_default[IMX462_CROP_TABLE_LEN] = {
	{0x3018, 0x65}, {0x3019, 0x04}, {0x301a, 0x00},	/* VMAX 1125 */
	{0x3040, 0x00}, {0x3041, 0x00},			/* WINPH 0 */
	{0x3042, 0x80}, {0x3043, 0x07},			/* WINWH 1920 */
	{0x303c, 0x00}, {0x303d, 0x00},			/* WINPV 0 */
	{0x303e, 0x38}, {0x303f, 0x04},			/* WINWV 1080 */
	{0xffff, 0x00},
};

static const struct regval crop_sample[IMX462_CROP_TABLE_LEN] = {
	{0x3018, 0xfd}, {0x3019, 0x02}, {0x301a, 0x00},	/* VMAX 765 */
	{0x3040, 0x40}, {0x3041, 0x01},			/* WINPH 320 */
	{0x3042, 0x00}, {0x3043, 0x05},			/* WINWH 1280 */
	{0x303c, 0xb4}, {0x303d, 0x00},			/* WINPV 180 */
	{0x303e, 0xd0}, {0x303f, 0x02},			/* WINWV 720 */
	{0xffff, 0x00},
};

static int table_eq(const struct regval *a, const struct regval *b)
{
	int i;

	for (i = 0; i < IMX462_CROP_TABLE_LEN; i++)
		if (a[i].addr != b[i].addr || a[i].val != b[i].val)
			return 0;
	return 1;
}

static void test_crop_fill(void)
{
	struct regval t[IMX462_CROP_TABLE_LEN];
	struct imx462_rect r;

	CHECK(IMX462_CROP_TABLE_LEN == 12);

	r = rect(0, 0, 1920, 1080);
	imx462_crop_fill(t, &r);
	CHECK(table_eq(t, crop_default));

	r = rect(320, 180, 1280, 720);
	imx462_crop_fill(t, &r);
	CHECK(table_eq(t, crop_sample));
	CHECK(t[IMX462_CROP_TABLE_LEN - 1].addr == IMX462_REG_END);
}

/* HWID = 2 x id0 + id1; probe needs 3 (spec "Device-tree binding"). */
static void test_hwid(void)
{
	CHECK(imx462_hwid(0, 0) == 0);
	CHECK(imx462_hwid(0, 1) == 1);
	CHECK(imx462_hwid(1, 0) == 2);
	CHECK(imx462_hwid(1, 1) == 3);
	CHECK(imx462_hwid(5, 7) == 3);		/* any non-zero level is 1 */
	CHECK(IMX462_HWID_REQUIRED == 3);
}

static void test_chip_id(void)
{
	CHECK(imx462_chip_id_ok(0xb2));
	CHECK(imx462_chip_id_ok(0xf4));
	CHECK(!imx462_chip_id_ok(0x00));
	CHECK(!imx462_chip_id_ok(0xb3));
	CHECK(!imx462_chip_id_ok(0x1b2));
}

/*
 * 0x308c: (n << 4) | 1 for menu entry n (READ; the off-by-one against
 * public's (n - 1) << 4 is unresolved, ruling: follow READ). Off clears
 * bit 0 and keeps the rest.
 */
static void test_test_pattern(void)
{
	CHECK(IMX462_TEST_PATTERN_ENTRIES == 16);
	CHECK(imx462_test_pattern_reg(15, 0x00) == 0xf1);	/* the max */
	CHECK(imx462_test_pattern_reg(1, 0x00) == 0x11);
	CHECK(imx462_test_pattern_reg(2, 0x00) == 0x21);
	CHECK(imx462_test_pattern_reg(14, 0x00) == 0xe1);
	CHECK(imx462_test_pattern_reg(5, 0xff) == 0x51);	/* ignores cur */
	CHECK(imx462_test_pattern_reg(0, 0x51) == 0x50);	/* off */
	CHECK(imx462_test_pattern_reg(0, 0x00) == 0x00);
}

/* PWM (XHS) at probe: period max(f1h_ns, DT), duty 100 ns. */
static void test_pwm(void)
{
	CHECK(imx462_pwm_period_ns(29629, 29000) == 29629);	/* S50 DT */
	CHECK(imx462_pwm_period_ns(29629, 40000) == 40000);
	CHECK(imx462_pwm_period_ns(29629, 0) == 29629);
	CHECK(IMX462_XHS_DUTY_NS == 100);
}

/*
 * cam_s_off (spec "sysfs"): 0..511 accepted, default 30; one byte, the low
 * 8 bits, is written to 0x300a.
 */
static void test_black_level(void)
{
	CHECK(IMX462_BLKLEVEL_DEFAULT == 30);
	CHECK(imx462_blklevel_valid(0));
	CHECK(imx462_blklevel_valid(30));
	CHECK(imx462_blklevel_valid(0x1ff));
	CHECK(!imx462_blklevel_valid(0x200));
	CHECK(!imx462_blklevel_valid(0xfff));
	CHECK(!imx462_blklevel_valid(-1));


	/* only the low byte reaches 0x300a; 0x300b is never written */
	CHECK(imx462_blklevel_reg(30) == 0x1e);
	CHECK(imx462_blklevel_reg(255) == 0xff);
	CHECK(imx462_blklevel_reg(256) == 0x00);
	CHECK(imx462_blklevel_reg(511) == 0xff);
}

/* HDR exposure: SHS1 = VTS - exposure - 1, never below 2 (ruling). */
static void test_hdr_shs1(void)
{
	CHECK(imx462_hdr_shs1(2250, 1000) == 1249);
	CHECK(imx462_hdr_shs1(2250, 2247) == 2);
	CHECK(imx462_hdr_shs1(2250, 2248) == 2);	/* would be 1 */
	CHECK(imx462_hdr_shs1(2250, 2249) == 2);	/* would be 0 */
	CHECK(imx462_hdr_shs1(2250, 5000) == 2);	/* would wrap */
	CHECK(imx462_hdr_shs1(0, 0) == 2);
	CHECK(imx462_hdr_shs1(100, 0xFFFFFFFFu) == 2);
}

/* The value of the last write to addr in a table, or -1 if none. */
static int tbl_val(const struct regval *t, u16 addr)
{
	int i, v = -1;

	for (i = 0; t[i].addr != REG_NULL; i++)
		if (t[i].addr == addr)
			v = t[i].val;
	return v;
}

static int tbl_count(const struct regval *t, u16 addr)
{
	int i, n = 0;

	for (i = 0; t[i].addr != REG_NULL; i++)
		n += t[i].addr == addr;
	return n;
}

/* Entries including REG_DELAY and the REG_NULL end, as the spec counts. */
static int tbl_len(const struct regval *t)
{
	int i;

	for (i = 0; t[i].addr != REG_NULL; i++)
		;
	return i + 1;
}

/*
 * Pin both mode tables against the spec's "Register tables": the entry
 * counts (78, 81) and every row it adds, changes or removes.
 */
static void test_register_tables(void)
{
	const struct regval *lin = imx462_linear_1920x1080_30fps_lvds_regs;
	const struct regval *hdr = imx462_hdr2_1920x1080_lvds_regs;
	static const struct regval lin_rows[] = {
		/* changed */
		{0x3002, 0x01}, {0x3005, 0x01}, {0x300a, 0x1e},
		{0x301c, 0x30}, {0x301d, 0x11}, {0x3046, 0xe1},
		{0x309c, 0x22}, {0x3129, 0x00}, {0x317c, 0x00},
		{0x31ec, 0x0e},
		/* added */
		{0x3007, 0x40}, {0x3018, 0x65}, {0x3019, 0x04},
		{0x305d, 0x00}, {0x305f, 0x01}, {0x3444, 0x20},
		{0x3445, 0x25}, {0x300e, 0x00}, {0x3013, 0x00},
		/* unchanged public rows, spot checks */
		{0x3003, 0x01}, {0x3000, 0x01}, {0x3480, 0x49},
	};
	static const struct regval hdr_rows[] = {
		{0x3002, 0x01}, {0x309c, 0x22}, {0x300e, 0x00},
		{0x3003, 0x01}, {0x3000, 0x01}, {0x300c, 0x11},
		{0x3480, 0x49},
	};
	size_t i;

	CHECK(tbl_len(lin) == 78);
	CHECK(tbl_len(hdr) == 81);
	for (i = 0; i < sizeof(lin_rows) / sizeof(lin_rows[0]); i++) {
		CHECK(tbl_val(lin, lin_rows[i].addr) == lin_rows[i].val);
		CHECK(tbl_count(lin, lin_rows[i].addr) == 1);
	}
	for (i = 0; i < sizeof(hdr_rows) / sizeof(hdr_rows[0]); i++) {
		CHECK(tbl_val(hdr, hdr_rows[i].addr) == hdr_rows[i].val);
		CHECK(tbl_count(hdr, hdr_rows[i].addr) == 1);
	}
	/* removed: REGHOLD, FRSEL */
	CHECK(tbl_val(lin, 0x3001) == -1);
	CHECK(tbl_val(lin, 0x3009) == -1);
	CHECK(tbl_val(hdr, 0x3001) == -1);
	CHECK(tbl_val(hdr, 0x3009) == -1);
	/* the reset, then the 0x10 ms wait, start each table */
	CHECK(lin[0].addr == 0x3003 && lin[1].addr == REG_DELAY);
	CHECK(hdr[0].addr == 0x3003 && hdr[1].addr == REG_DELAY);
}

/* Spec "LVDS configuration": mode 0's 12-bit codes, public's << 2. */
static void test_lvds_codes(void)
{
	CHECK(IMX462_LVDS12_ACT_SAV == 0x800);
	CHECK(IMX462_LVDS12_ACT_EAV == 0x9d0);
	CHECK(IMX462_LVDS12_BLK_SAV == 0xab0);
	CHECK(IMX462_LVDS12_BLK_EAV == 0xb60);
	CHECK(IMX462_LVDS12_ACT_SAV == 0x200 << 2);
	CHECK(IMX462_LVDS12_ACT_EAV == 0x274 << 2);
	CHECK(IMX462_LVDS12_BLK_SAV == 0x2ac << 2);
	CHECK(IMX462_LVDS12_BLK_EAV == 0x2d8 << 2);
}

#define RG12 0x32314752u	/* V4L2_PIX_FMT_SRGGB12 */
#define RG10 0x30314752u	/* V4L2_PIX_FMT_SRGGB10 */

/*
 * set_fmt's mode choice (spec "Format negotiation"): only modes whose
 * fourcc equals code; nearest |dw| + |dh| against the current size; a tie
 * goes to the later mode; no match gives mode 0.
 */
static void test_pick_mode(void)
{
	const struct imx462_mode_key shipped[2] = {
		{ RG12, 1920, 1080 }, { RG10, 1920, 1080 },
	};
	const struct imx462_mode_key cropped[2] = {
		{ RG12, 640, 480 }, { RG10, 1920, 1080 },
	};
	const struct imx462_mode_key same[3] = {
		{ RG12, 1920, 1080 }, { RG12, 1280, 720 }, { RG10, 100, 100 },
	};
	const struct imx462_mode_key tie[3] = {
		{ RG12, 1000, 1000 }, { RG10, 1100, 1100 }, { RG12, 1200, 1200 },
	};

	CHECK(imx462_pick_mode(shipped, 2, RG12, 1920, 1080) == 0);
	CHECK(imx462_pick_mode(shipped, 2, RG12, 1, 1) == 0);
	CHECK(imx462_pick_mode(shipped, 2, RG10, 1920, 1080) == 1);
	CHECK(imx462_pick_mode(shipped, 2, RG10, 0, 0) == 1);
	/* media-bus codes and anything else: mode 0, any size */
	CHECK(imx462_pick_mode(shipped, 2, 0x3012, 1920, 1080) == 0);
	CHECK(imx462_pick_mode(shipped, 2, 0x300f, 1920, 1080) == 0);
	CHECK(imx462_pick_mode(shipped, 2, 0, 0, 0) == 0);
	/* full size after a crop still selects the RG12 mode */
	CHECK(imx462_pick_mode(cropped, 2, RG12, 1920, 1080) == 0);
	/* size decides among same-fourcc modes */
	CHECK(imx462_pick_mode(same, 3, RG12, 1920, 1080) == 0);
	CHECK(imx462_pick_mode(same, 3, RG12, 1280, 720) == 1);
	CHECK(imx462_pick_mode(same, 3, RG12, 1300, 700) == 1);
	CHECK(imx462_pick_mode(same, 3, RG12, 100, 100) == 1);	/* not RG10 */
	CHECK(imx462_pick_mode(same, 3, RG10, 1920, 1080) == 2);
	/* a tie goes to the later mode; |dw| + |dh| both ways */
	CHECK(imx462_pick_mode(tie, 3, RG12, 1100, 1100) == 2);
	CHECK(imx462_pick_mode(tie, 3, RG12, 1050, 1150) == 2);	/* 200 each */
	CHECK(imx462_pick_mode(tie, 3, RG12, 1040, 1150) == 0);	/* 190, 210 */
	CHECK(imx462_pick_mode(tie, 3, RG12, 1150, 1150) == 2);
	/* no modes at all: 0 */
	CHECK(imx462_pick_mode(shipped, 0, RG12, 1920, 1080) == 0);
}

int main(void)
{
	test_f1h();
	test_l3();
	test_exposure_master();
	test_exposure_threshold();
	test_vsync_ms();
	test_crop_valid();
	test_crop_vts();
	test_crop_fill();
	test_hwid();
	test_chip_id();
	test_test_pattern();
	test_pwm();
	test_black_level();
	test_hdr_shs1();
	test_register_tables();
	test_lvds_codes();
	test_pick_mode();
	printf("test_imx462_logic: %d failures\n", check_failures);
	return check_exit();
}
