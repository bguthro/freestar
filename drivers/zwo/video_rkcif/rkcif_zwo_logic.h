/* SPDX-License-Identifier: GPL-2.0 */
/*
 * video_rkcif (ZWO revision): the two small rules the ZWO delta adds, kept
 * free of kernel calls so they can be tested on the host
 * (drivers/zwo/tests/test_rkcif_zwo_logic.c).
 *
 * Written from docs/specs/drivers/video_rkcif-zwo-delta.md (sections 1,
 * 2 and 4), seestar-os commits de7ced1 and bcf60b3, and the plan
 * docs/superpowers/plans/2026-12-03-open-video-rkcif.md. Clean room: no
 * ZWO code.
 */
#ifndef RKCIF_ZWO_LOGIC_H
#define RKCIF_ZWO_LOGIC_H

#include "zwo_compat.h"

#ifndef __KERNEL__
typedef int32_t s32;
/* Kernel-internal errno (include/linux/errno.h); not in libc's errno.h. */
#ifndef ENOIOCTLCMD
#define ENOIOCTLCMD	515
#endif
#endif

/*
 * Spec section 1: add the sensor's active-area offset to one coordinate
 * of the active crop. ret is the RKMODULE_GET_SENSOR_OFFSET result; on
 * any failure the offset is 0 and pos is returned unchanged.
 */
static inline s32 rkcif_zwo_offset_pos(s32 pos, int ret, u32 offset)
{
	return ret ? pos : pos + (s32)offset;
}

/*
 * Spec section 2: the result of forwarding S_SELECTION to the sensor.
 * -ENOIOCTLCMD (the sensor has no set_selection, or rejects it as
 * unsupported) counts as success; anything else is returned as is.
 */
static inline int rkcif_zwo_sel_ret(int ret)
{
	return ret == -ENOIOCTLCMD ? 0 : ret;
}

/* Spec section 4: the sanity check's slack beyond the input size. */
#define RKCIF_ZWO_CROP_SLACK_W	4
#define RKCIF_ZWO_CROP_SLACK_H	17

/*
 * Spec section 4: does a crop fit the input (the sensor's get_fmt size)?
 * Rejected only if left + width > input width + 4 or top + height > input
 * height + 17. Unsigned, as the spec says.
 */
static inline bool rkcif_zwo_crop_fits(u32 left, u32 width, u32 top,
				       u32 height, u32 in_w, u32 in_h)
{
	return left + width <= in_w + RKCIF_ZWO_CROP_SLACK_W &&
	       top + height <= in_h + RKCIF_ZWO_CROP_SLACK_H;
}

#endif /* RKCIF_ZWO_LOGIC_H */
