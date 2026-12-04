/* SPDX-License-Identifier: GPL-2.0 */
/*
 * ZWO's private addition to the Rockchip camera-module ioctls
 * (linux/rk-camera-module.h): the sensor's active-area offset, used by the
 * open imx462 driver and, per the spec, by ZWO's video_rkcif.
 *
 * Written from docs/specs/drivers/imx462-zwo-delta.md ("ioctls"),
 * seestar-os commit 437b979. The struct layout and the ioctl number
 * (0x800856D4) are from the spec; the macro name is ours. Clean room: no
 * ZWO code.
 */
#ifndef ZWO_RKMODULE_H
#define ZWO_RKMODULE_H

#include <linux/types.h>
#include <linux/rk-camera-module.h>

struct rkmodule_sensor_offset {
	__u32 left;
	__u32 top;
};

#define RKMODULE_GET_SENSOR_OFFSET	\
	_IOR('V', BASE_VIDIOC_PRIVATE + 20, struct rkmodule_sensor_offset)

#endif /* ZWO_RKMODULE_H */
