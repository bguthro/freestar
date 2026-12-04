// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for video_rkcif/rkcif_zwo_logic.h.
 * Written from docs/specs/drivers/video_rkcif-zwo-delta.md (sections 1,
 * 2 and 4), seestar-os commits de7ced1 and bcf60b3, and the plan
 * docs/superpowers/plans/2026-12-03-open-video-rkcif.md.
 */
#include "check.h"
#include "../video_rkcif/rkcif_zwo_logic.h"

/* Spec section 1: imx462 reports {0, 13}; a failure means offset 0. */
static void test_offset(void)
{
	CHECK(rkcif_zwo_offset_pos(0, 0, 13) == 13);	/* top, imx462 */
	CHECK(rkcif_zwo_offset_pos(0, 0, 0) == 0);	/* left, imx462 */
	CHECK(rkcif_zwo_offset_pos(100, 0, 13) == 113);	/* on a user crop */
	CHECK(rkcif_zwo_offset_pos(100, -ENOIOCTLCMD, 13) == 100);
	CHECK(rkcif_zwo_offset_pos(100, -EINVAL, 13) == 100);
}

/* Spec section 2: -ENOIOCTLCMD is success; other errors pass through. */
static void test_sel_ret(void)
{
	CHECK(rkcif_zwo_sel_ret(0) == 0);
	CHECK(rkcif_zwo_sel_ret(-ENOIOCTLCMD) == 0);
	CHECK(rkcif_zwo_sel_ret(-EINVAL) == -EINVAL);
	CHECK(rkcif_zwo_sel_ret(-ENODEV) == -ENODEV);
}

/* Spec section 4: reject only past input + 4 columns or + 17 lines. */
static void test_crop_fits(void)
{
	/* imx462 1920x1080 after the {0, 13} offset: 1093 <= 1097 */
	CHECK(rkcif_zwo_crop_fits(0, 1920, 13, 1080, 1920, 1080));
	CHECK(rkcif_zwo_crop_fits(0, 1920, 17, 1080, 1920, 1080));
	CHECK(!rkcif_zwo_crop_fits(0, 1920, 18, 1080, 1920, 1080));
	CHECK(!rkcif_zwo_crop_fits(0, 1920, 0, 1098, 1920, 1080));
	/* width bound: + 4 */
	CHECK(rkcif_zwo_crop_fits(4, 1920, 0, 1080, 1920, 1080));
	CHECK(!rkcif_zwo_crop_fits(5, 1920, 0, 1080, 1920, 1080));
	CHECK(!rkcif_zwo_crop_fits(0, 1925, 0, 1080, 1920, 1080));
	/* the public check alone would reject these */
	CHECK(rkcif_zwo_crop_fits(0, 1924, 0, 1097, 1920, 1080));
}

/*
 * Sections 1 and 4 together: the active crop plus the sensor offset
 * passes the check, at full size and for a sensor ROI (section 2).
 */
static void test_crop_plus_offset(void)
{
	s32 left = rkcif_zwo_offset_pos(0, 0, 0);
	s32 top = rkcif_zwo_offset_pos(0, 0, 13);

	CHECK(left == 0 && top == 13);
	CHECK(rkcif_zwo_crop_fits(left, 1920, top, 1080, 1920, 1080));
	/* an ROI: get_fmt and the bounds both follow the window */
	CHECK(rkcif_zwo_crop_fits(left, 640, top, 480, 640, 480));
	CHECK(rkcif_zwo_crop_fits(left, 64, top, 64, 64, 64));
	/* a failed offset query leaves the crop at 0 */
	top = rkcif_zwo_offset_pos(0, -ENOIOCTLCMD, 13);
	CHECK(top == 0);
	CHECK(rkcif_zwo_crop_fits(left, 1920, top, 1080, 1920, 1080));
}

int main(void)
{
	test_offset();
	test_sel_ret();
	test_crop_fits();
	test_crop_plus_offset();
	printf("test_rkcif_zwo_logic: %d failures\n", check_failures);
	return check_exit();
}
