// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for video_rkcif/rkcif_zwo_logic.h.
 * Written from docs/specs/drivers/video_rkcif-zwo-delta.md (sections 1
 * and 2), seestar-os commit de7ced1, and the plan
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

int main(void)
{
	test_offset();
	test_sel_ret();
	printf("test_rkcif_zwo_logic: %d failures\n", check_failures);
	return check_exit();
}
