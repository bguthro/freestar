// SPDX-License-Identifier: GPL-2.0
/*
 * imx462 driver
 *
 * Copyright (C) 2020 Rockchip Electronics Co., Ltd.
 * v1.0x01.0x00 first version
 *
 * seestar-os: the ZWO revision (00.01.09) of this driver, rebuilt in the
 * open. This file is the public Firefly v2.2.5e imx462.c with the changes
 * of docs/specs/drivers/imx462-zwo-delta.md (seestar-os commit 437b979)
 * applied, and the rulings recorded in docs/validation/open-drivers.md.
 * Pure logic is in imx462_logic.h. Clean room: no ZWO code.
 */

//#define DEBUG
#include <linux/device.h>
#include <linux/delay.h>
#include <linux/gpio/consumer.h>
#include <linux/hrtimer.h>
#include <linux/i2c.h>
#include <linux/module.h>
#include <linux/pm_runtime.h>
#include <linux/pwm.h>
#include <linux/regulator/consumer.h>
#include <linux/sysfs.h>
#include <linux/slab.h>
#include <linux/version.h>
#include <linux/workqueue.h>
#include <linux/rk-camera-module.h>
#include <linux/of_graph.h>
#include <media/media-entity.h>
#include <media/v4l2-async.h>
#include <media/v4l2-ctrls.h>
#include <media/v4l2-subdev.h>
#include <media/v4l2-fwnode.h>
#include <media/v4l2-mediabus.h>
#include <linux/pinctrl/consumer.h>
#include <linux/rk-preisp.h>

#include "imx462_logic.h"
#include "zwo_rkmodule.h"

/* ZWO's version (spec "Sources"); this is the open build of it */
#define DRIVER_VERSION			KERNEL_VERSION(0, 0x01, 0x09)
#ifndef V4L2_CID_DIGITAL_GAIN
#define V4L2_CID_DIGITAL_GAIN		V4L2_CID_GAIN
#endif

#define IMX462_LINK_FREQ_222M		222750000
#define IMX462_4LANES			4

/*
 * pixel rate = link frequency * 2 * lanes / bits per sample: 148.5 MHz for
 * the 12-bit linear mode (spec "Controls"), 178.2 MHz for 10-bit HDR.
 */
#define IMX462_PIXEL_RATE_NORMAL (IMX462_LINK_FREQ_222M * 2 / 12 * IMX462_4LANES)
#define IMX462_PIXEL_RATE_HDR (IMX462_LINK_FREQ_222M * 2 / 10 * IMX462_4LANES)

#define IMX462_XVCLK_FREQ		37125000

#define IMX462_REG_CHIP_ID		0x301e
/* Chip id read attempts and the pause between them (ruling). */
#define IMX462_CHIP_ID_TRIES		5
/* The id lines: up to 99 attempts, 3 ms apart, while busy (spec). */
#define IMX462_ID_GPIO_TRIES		99
#define IMX462_ID_GPIO_WAIT_MS		3

#define IMX462_REG_CTRL_MODE		0x3000
#define IMX462_MODE_SW_STANDBY		0x1
#define IMX462_MODE_STREAMING		0x0

/* Spec "Streaming": XMSTA, the XVS/XHS output select, the settle time */
#define IMX462_REG_MASTER_START		0x3002
#define IMX462_REG_XVS_XHS_OUT		0x304b
#define IMX462_XVS_XHS_OUT_MASTER	0x0a
#define IMX462_XVS_XHS_OUT_SLAVE	0x00
#define IMX462_STANDBY_SETTLE_MS	30
#define IMX462_HCG_BIT			BIT(4)	/* 0x3009 */

#define IMX462_REG_SHS1_H		0x3022
#define IMX462_REG_SHS1_M		0x3021
#define IMX462_REG_SHS1_L		0x3020

#define IMX462_REG_SHS2_H		0x3026
#define IMX462_REG_SHS2_M		0x3025
#define IMX462_REG_SHS2_L		0x3024

#define IMX462_REG_RHS1_H		0x3032 //readout time
#define IMX462_REG_RHS1_M		0x3031
#define IMX462_REG_RHS1_L		0x3030

#define IMX462_FETCH_HIGH_BYTE_EXP(VAL)	(((VAL) >> 16) & 0x0F)
#define IMX462_FETCH_MID_BYTE_EXP(VAL)	(((VAL) >> 8) & 0xFF)
#define IMX462_FETCH_LOW_BYTE_EXP(VAL)	((VAL) & 0xFF)

#define	IMX462_EXPOSURE_MIN		2
#define	IMX462_EXPOSURE_MAX		66666666	/* spec "Controls" */
#define	IMX462_EXPOSURE_STEP		1
#define IMX462_VTS_MAX			0x3ffff		/* 18-bit VMAX */

/* BLKLEVEL, low and high byte (0x300b INFERRED, mainline imx290) */
#define IMX462_REG_BLKLEVEL_L		0x300a
#define IMX462_REG_BLKLEVEL_H		0x300b

#define IMX462_GAIN_SWITCH_REG		0x3009
#define IMX462_REG_LF_GAIN		0x3014
#define IMX462_REG_SF_GAIN		0x30f2

#define IMX462_GAIN_MIN			0x00
#define IMX462_GAIN_MAX			0xee
#define IMX462_GAIN_STEP		1
#define IMX462_GAIN_DEFAULT		0x00

#define IMX462_GROUP_HOLD_REG		0x3001
#define IMX462_GROUP_HOLD_START		0x01
#define IMX462_GROUP_HOLD_END		0x00

#define USED_TEST_PATTERN
#ifdef USED_TEST_PATTERN
#define IMX462_REG_TEST_PATTERN		0x308c
#define	IMX462_TEST_PATTERN_ENABLE	BIT(0)
#endif

#define IMX462_REG_VTS_H		0x301a
#define IMX462_REG_VTS_M		0x3019
#define IMX462_REG_VTS_L		0x3018
#define IMX462_FETCH_HIGH_BYTE_VTS(VAL)	(((VAL) >> 16) & 0x03)
#define IMX462_FETCH_MID_BYTE_VTS(VAL)	(((VAL) >> 8) & 0xFF)
#define IMX462_FETCH_LOW_BYTE_VTS(VAL)	((VAL) & 0xFF)

#define REG_NULL			0xFFFF
#define REG_DELAY			0xFFFE

#define IMX462_REG_VALUE_08BIT		1
#define IMX462_REG_VALUE_16BIT		2
#define IMX462_REG_VALUE_24BIT		3

static bool g_isHCG;

#define IMX462_NAME			"imx462"

/* RKMODULE_GET_SENSOR_OFFSET: left 0, top 13 (spec "ioctls") */
#define IMX462_SENSOR_OFFSET_LEFT	0
#define IMX462_SENSOR_OFFSET_TOP	13

#define OF_CAMERA_PINCTRL_STATE_DEFAULT	"rockchip,camera_default"
#define OF_CAMERA_PINCTRL_STATE_SLEEP	"rockchip,camera_sleep"

#define IMX462_FLIP_REG			0x3007
#define MIRROR_BIT_MASK			BIT(1)
#define FLIP_BIT_MASK			BIT(0)

static const char * const imx462_supply_names[] = {
	"avdd",		/* Analog power */
	"dovdd",	/* Digital I/O power */
	"dvdd",		/* Digital core power */
};

#define IMX462_NUM_SUPPLIES ARRAY_SIZE(imx462_supply_names)

struct imx462_mode {
	u32 bus_fmt;
	u32 pix_fmt;
	u32 width;
	u32 height;
	struct v4l2_fract max_fps;
	u32 hts_def;
	u32 vts_def;
	u32 exp_def;
	const struct regval *reg_list;
	struct regval *crop_reg_list;	/* the window crop, rewritten at runtime */
	u32 hdr_mode;
	struct rkmodule_lvds_cfg lvds_cfg;
};

#define IMX462_NUM_MODES		2

struct imx462 {
	struct i2c_client	*client;
	struct gpio_desc	*reset_gpio;
	struct gpio_desc	*pwdn_gpio;
	struct gpio_desc	*power_gpio;	/* required, on first */
	struct gpio_desc	*master_gpio;	/* optional: 0 master, 1 slave */
	struct gpio_desc	*xvs_gpio;	/* optional: XVS in slave mode */
	struct pwm_device	*pwm;		/* XHS in slave mode */
	/* each optional: .consumer NULL when the DT has no such supply */
	struct regulator_bulk_data supplies[IMX462_NUM_SUPPLIES];

	struct pinctrl		*pinctrl;
	struct pinctrl_state	*pins_default;
	struct pinctrl_state	*pins_sleep;

	struct v4l2_subdev	subdev;
	struct media_pad	pad;
	struct v4l2_ctrl_handler ctrl_handler;
	struct v4l2_ctrl	*exposure;
	struct v4l2_ctrl	*anal_gain;
	struct v4l2_ctrl	*digi_gain;
	struct v4l2_ctrl	*hblank;
	struct v4l2_ctrl	*vblank;
	struct v4l2_ctrl	*pixel_rate;
	struct v4l2_ctrl	*link_freq;
#ifdef USED_TEST_PATTERN
	struct v4l2_ctrl	*test_pattern;
#endif
	struct v4l2_ctrl	*hflip;
	struct v4l2_ctrl	*vflip;
	struct mutex		mutex;
	bool			streaming;
	bool			power_on;
	const struct imx462_mode *support_modes;
	u32			support_modes_num;
	const struct imx462_mode *cur_mode;
	/* writable copies of the modes: the crop sets width, height, VTS */
	struct imx462_mode	modes[IMX462_NUM_MODES];
	struct regval		crop_regs[IMX462_CROP_TABLE_LEN];
	struct v4l2_rect	crop;
	bool			crop_set;	/* by set_selection or open */
	u32			module_index;
	const char		*module_facing;
	const char		*module_name;
	const char		*len_name;
	u32			cur_vts;
	bool			has_init_exp;
	struct preisp_hdrae_exp_s init_hdrae_exp;
	struct v4l2_fwnode_endpoint bus_cfg;
	u8			flip;
	/*
	 * Slave mode (spec "Streaming"): set by the exposure control;
	 * running_slave is the mode the current stream was started in.
	 */
	bool			slave;
	bool			running_slave;
	u32			vsync_ms;	/* slave frame period */
	u32			f1h_ns;		/* line time of the stream */
	struct hrtimer		timer;
	struct work_struct	xvs_work;
	u32			blklevel;	/* cam_s_off, default 30 */
};

#define to_imx462(sd) container_of(sd, struct imx462, subdev)

/*
 * Xclk 37.125Mhz
 */
static const struct regval imx462_global_regs[] = {
	{REG_NULL, 0x00},
};

/*
 * Xclk 37.125Mhz
 * max_framerate 30fps, 12-bit
 * lvds_datarate per lane 445.5Mbps 4 lane
 * ZWO revision (spec "Register tables"): 12-bit A/D and output, black
 * level 30, HMAX 4400, VMAX 1125, window cropping, INCKSEL2/4 and
 * EXTCK_FREQ added; REGHOLD and FRSEL removed; master start held
 * (0x3002 = 1) until stream start.
 */
static const struct regval imx462_linear_1920x1080_30fps_lvds_regs[] = {
	{0x3003, 0x01},
	{REG_DELAY, 0x10},
	{0x3000, 0x01},
	{0x3002, 0x01},
	{0x3005, 0x01},
	{0x3007, 0x40},
	{0x300A, 0x1E},
	{0x300E, 0x00},
	{0x300F, 0x00},
	{0x3010, 0x21},
	{0x3011, 0x02},
	{0x3012, 0x64},
	{0x3013, 0x00},
	{0x3016, 0x09},
	{0x3018, 0x65},
	{0x3019, 0x04},
	{0x301C, 0x30},
	{0x301D, 0x11},
	{0x3020, 0x02},
	{0x3046, 0xE1},
	{0x305C, 0x18},
	{0x305D, 0x00},
	{0x305E, 0x20},
	{0x305F, 0x01},
	{0x3070, 0x02},
	{0x3071, 0x11},
	{0x309B, 0x10},
	{0x309C, 0x22},
	{0x30A2, 0x02},
	{0x30A6, 0x20},
	{0x30A8, 0x20},
	{0x30AA, 0x20},
	{0x30AC, 0x20},
	{0x30B0, 0x43},
	{0x3119, 0x9E},
	{0x311C, 0x1E},
	{0x311E, 0x08},
	{0x3128, 0x05},
	{0x3129, 0x00},
	{0x313D, 0x83},
	{0x3150, 0x03},
	{0x315E, 0x1A},
	{0x3164, 0x1A},
	{0x317C, 0x00},
	{0x317E, 0x00},
	{0x31EC, 0x0E},
	{0x3257, 0x03},
	{0x3264, 0x1A},
	{0x3265, 0xB0},
	{0x3266, 0x02},
	{0x326B, 0x10},
	{0x3274, 0x1B},
	{0x3275, 0xA0},
	{0x3276, 0x02},
	{0x32B8, 0x50},
	{0x32B9, 0x10},
	{0x32BA, 0x00},
	{0x32BB, 0x04},
	{0x32C8, 0x50},
	{0x32C9, 0x10},
	{0x32CA, 0x00},
	{0x32CB, 0x04},
	{0x332C, 0xD3},
	{0x332D, 0x10},
	{0x332E, 0x0D},
	{0x3358, 0x06},
	{0x3359, 0xE1},
	{0x335A, 0x11},
	{0x3360, 0x1E},
	{0x3361, 0x61},
	{0x3362, 0x10},
	{0x33B0, 0x50},
	{0x33B2, 0x1A},
	{0x33B3, 0x04},
	{0x3444, 0x20},
	{0x3445, 0x25},
	{0x3480, 0x49},
	{REG_NULL, 0x00},
};

/*
 * Xclk 37.125Mhz
 * max_framerate 30fps
 * lvds_datarate per lane 445.5Mbps 4 lane
 * ZWO revision (spec "Register tables"): 0x309c = 0x22, 0x300e = 0x00
 * added, REGHOLD and FRSEL removed; master start held (0x3002 = 1) until
 * stream start.
 */
static const struct regval imx462_hdr2_1920x1080_lvds_regs[] = {
	{0x3003, 0x01},
	{REG_DELAY, 0x10},
	{0x3000, 0x01},
	{0x3002, 0x01},
	{0x3005, 0x00},
	{0x300A, 0x3C},
	{0x300C, 0x11},
	{0x300E, 0x00},
	{0x300F, 0x00},
	{0x3010, 0x21},
	{0x3011, 0x02},
	{0x3012, 0x64},
	{0x3016, 0x09},
	{0x301C, 0x98},
	{0x301D, 0x08},
	{0x3020, 0x02},
	{0x3024, 0xE1},
	{0x3030, 0x09},
	{0x3045, 0x03},
	{0x3046, 0xE0},
	{0x305C, 0x18},
	{0x305E, 0x20},
	{0x3070, 0x02},
	{0x3071, 0x11},
	{0x309B, 0x10},
	{0x309C, 0x22},
	{0x30A2, 0x02},
	{0x30A6, 0x20},
	{0x30A8, 0x20},
	{0x30AA, 0x20},
	{0x30AC, 0x20},
	{0x30B0, 0x43},
	{0x3106, 0x91},
	{0x3119, 0x9E},
	{0x311C, 0x1E},
	{0x311E, 0x08},
	{0x3128, 0x05},
	{0x3129, 0x1D},
	{0x313D, 0x83},
	{0x3150, 0x03},
	{0x315E, 0x1A},
	{0x3164, 0x1A},
	{0x31A0, 0xB4},
	{0x31A1, 0x02},
	{0x317C, 0x12},
	{0x317E, 0x00},
	{0x31EC, 0x37},
	{0x3257, 0x03},
	{0x3264, 0x1A},
	{0x3265, 0xB0},
	{0x3266, 0x02},
	{0x326B, 0x10},
	{0x3274, 0x1B},
	{0x3275, 0xA0},
	{0x3276, 0x02},
	{0x32B8, 0x50},
	{0x32B9, 0x10},
	{0x32BA, 0x00},
	{0x32BB, 0x04},
	{0x32C8, 0x50},
	{0x32C9, 0x10},
	{0x32CA, 0x00},
	{0x32CB, 0x04},
	{0x332C, 0xD3},
	{0x332D, 0x10},
	{0x332E, 0x0D},
	{0x3358, 0x06},
	{0x3359, 0xE1},
	{0x335A, 0x11},
	{0x3360, 0x1E},
	{0x3361, 0x61},
	{0x3362, 0x10},
	{0x33B0, 0x50},
	{0x33B2, 0x1A},
	{0x33B3, 0x04},
	{0x3415, 0x00},
	{0x3418, 0xB2},
	{0x3419, 0x08},
	{0x347B, 0x23},
	{0x3480, 0x49},
	{REG_NULL, 0x00},
};

/*
 * The width and height must be configured to be
 * the same as the current output resolution of the sensor.
 * The input width of the isp needs to be 16 aligned.
 * The input height of the isp needs to be 8 aligned.
 * If the width or height does not meet the alignment rules,
 * you can configure the cropping parameters with the following function to
 * crop out the appropriate resolution.
 * struct v4l2_subdev_pad_ops {
 *	.get_selection
 * }
 */
/*
 * ZWO modes (spec "Modes"): 12-bit linear 1920x1080 at 30 fps (the
 * default) and 10-bit HDRx2 1920x1080 at 30 fps. LVDS only. The LVDS sync
 * codes are public's (the spec gives none).
 */
static const struct imx462_mode lvds_supported_modes[] = {
	{
		.bus_fmt = MEDIA_BUS_FMT_SRGGB12_1X12,
		.pix_fmt = V4L2_PIX_FMT_SRGGB12,
		.width = 1920,
		.height = 1080,
		.max_fps = {
			.numerator = 10000,
			.denominator = 300000,
		},
		.exp_def = 2,
		.hts_def = 4400,
		.vts_def = 1125,
		.reg_list = imx462_linear_1920x1080_30fps_lvds_regs,
		.hdr_mode = NO_HDR,
		.lvds_cfg = {
			.mode = LS_FIRST,
			.frm_sync_code[LVDS_CODE_GRP_LINEAR] = {
				.odd_sync_code = {
					.act = {
						.sav = 0x200,
						.eav = 0x274,
					},
					.blk = {
						.sav = 0x2ac,
						.eav = 0x2d8,
					},
				},
			},
		},
	},
	{
		.bus_fmt = MEDIA_BUS_FMT_SRGGB10_1X10,
		.pix_fmt = V4L2_PIX_FMT_SRGGB10,
		.width = 1920,
		.height = 1080,
		.max_fps = {
			.numerator = 10000,
			.denominator = 300000,
		},
		.exp_def = 0x0473,
		.hts_def = 0x0898,
		.vts_def = 0x0465 * 2,
		.reg_list = imx462_hdr2_1920x1080_lvds_regs,
		.hdr_mode = HDR_X2,
		.lvds_cfg = {
			.mode  = SONY_DOL_HDR_1,
			.frm_sync_code[LVDS_CODE_GRP_LONG] = {
				.odd_sync_code = {
					.act = {
						.sav = 0x001,
						.eav = 0x075,
					},
					.blk = {
						.sav = 0x0ac,
						.eav = 0x0d8,
					},
				},//FID0 =1 N FRAME
				.even_sync_code = {
					.act = {
						.sav = 0x101,
						.eav = 0x175,
					},
					.blk = {
						.sav = 0x1ac,
						.eav = 0x1d8,
					},
				},//FID0 =1 N+1 FRAME
			},
			.frm_sync_code[LVDS_CODE_GRP_SHORT] = {
				.odd_sync_code = {
					.act = {
						.sav = 0x002,
						.eav = 0x076,
					},
					.blk = {
						.sav = 0x0ac,
						.eav = 0x0d8,
					},
				},//FID1 =1 N FRAME
				.even_sync_code = {
					.act = {
						.sav = 0x102,
						.eav = 0x176,
					},
					.blk = {
						.sav = 0x1ac,
						.eav = 0x1d8,
					},
				},//FID0 =1 N+1 FRAME
			},
		},
	},

};

static const s64 link_freq_menu_items[] = {
	IMX462_LINK_FREQ_222M
};

#ifdef USED_TEST_PATTERN
static const char * const imx462_test_pattern_menu[] = {
	"Disabled",
	"Bar Type 1",
	"Bar Type 2",
	"Bar Type 3",
	"Bar Type 4",
	"Bar Type 5",
	"Bar Type 6",
	"Bar Type 7",
	"Bar Type 8",
	"Bar Type 9",
	"Bar Type 10",
	"Bar Type 11",
	"Bar Type 12",
	"Bar Type 13",
	"Bar Type 14"
};
#endif

/* Write registers up to 4 at a time */
static int imx462_write_reg(struct i2c_client *client, u16 reg,
			    u32 len, u32 val)
{
	u32 buf_i, val_i;
	u8 buf[6];
	u8 *val_p;
	__be32 val_be;

	if (len > 4)
		return -EINVAL;

	buf[0] = reg >> 8;
	buf[1] = reg & 0xff;

	val_be = cpu_to_be32(val);
	val_p = (u8 *)&val_be;
	buf_i = 2;
	val_i = 4 - len;

	while (val_i < 4)
		buf[buf_i++] = val_p[val_i++];

	if (i2c_master_send(client, buf, len + 2) != len + 2)
		return -EIO;

	return 0;
}

static int imx462_write_array(struct i2c_client *client,
			      const struct regval *regs)
{
	u32 i;
	int ret = 0;

	for (i = 0; ret == 0 && regs[i].addr != REG_NULL; i++)
		if (unlikely(regs[i].addr == REG_DELAY))
			usleep_range(regs[i].val * 1000, regs[i].val * 2000);
		else
			ret = imx462_write_reg(client, regs[i].addr,
				IMX462_REG_VALUE_08BIT,
				regs[i].val);

	return ret;
}

/* Read registers up to 4 at a time */
static int imx462_read_reg(struct i2c_client *client, u16 reg,
			   unsigned int len, u32 *val)
{
	struct i2c_msg msgs[2];
	u8 *data_be_p;
	__be32 data_be = 0;
	__be16 reg_addr_be = cpu_to_be16(reg);
	int ret;

	if (len > 4 || !len)
		return -EINVAL;

	data_be_p = (u8 *)&data_be;
	/* Write register address */
	msgs[0].addr = client->addr;
	msgs[0].flags = 0;
	msgs[0].len = 2;
	msgs[0].buf = (u8 *)&reg_addr_be;

	/* Read data from register */
	msgs[1].addr = client->addr;
	msgs[1].flags = I2C_M_RD;
	msgs[1].len = len;
	msgs[1].buf = &data_be_p[4 - len];

	ret = i2c_transfer(client->adapter, msgs, ARRAY_SIZE(msgs));
	if (ret != ARRAY_SIZE(msgs))
		return -EIO;

	*val = be32_to_cpu(data_be);
	return 0;
}

static int imx462_get_reso_dist(const struct imx462_mode *mode,
				 struct v4l2_mbus_framefmt *framefmt)
{
	return abs(mode->width - framefmt->width) +
	       abs(mode->height - framefmt->height);
}

static const struct imx462_mode *
imx462_find_best_fit(struct imx462 *imx462, struct v4l2_subdev_format *fmt)
{
	struct v4l2_mbus_framefmt *framefmt = &fmt->format;
	int dist;
	int cur_best_fit = 0;
	int cur_best_fit_dist = -1;
	unsigned int i;

	for (i = 0; i < imx462->support_modes_num; i++) {
		dist = imx462_get_reso_dist(&imx462->support_modes[i], framefmt);
		if (cur_best_fit_dist == -1 || dist < cur_best_fit_dist) {
			cur_best_fit_dist = dist;
			cur_best_fit = i;
		}
	}
	return &imx462->support_modes[cur_best_fit];
}

static int imx462_set_fmt(struct v4l2_subdev *sd,
			  struct v4l2_subdev_pad_config *cfg,
			  struct v4l2_subdev_format *fmt)
{
	struct imx462 *imx462 = to_imx462(sd);
	const struct imx462_mode *mode;
	s64 h_blank, vblank_def;
	s32 dst_link_freq = 0;
	s64 dst_pixel_rate = 0;

	mutex_lock(&imx462->mutex);

	mode = imx462_find_best_fit(imx462, fmt);
	fmt->format.code = mode->bus_fmt;
	fmt->format.width = mode->width;
	fmt->format.height = mode->height;
	fmt->format.field = V4L2_FIELD_NONE;
	if (fmt->which == V4L2_SUBDEV_FORMAT_TRY) {
#ifdef CONFIG_VIDEO_V4L2_SUBDEV_API
		*v4l2_subdev_get_try_format(sd, cfg, fmt->pad) = fmt->format;
#else
		mutex_unlock(&imx462->mutex);
		return -ENOTTY;
#endif
	} else {
		imx462->cur_mode = mode;
		h_blank = mode->hts_def - mode->width;
		__v4l2_ctrl_modify_range(imx462->hblank, h_blank,
					 h_blank, 1, h_blank);
		vblank_def = mode->vts_def - mode->height;
		__v4l2_ctrl_modify_range(imx462->vblank, 0,
					 IMX462_VTS_MAX - mode->height,
					 1, vblank_def);
		dst_link_freq = 0;
		if (imx462->cur_mode->hdr_mode == NO_HDR)
			dst_pixel_rate = IMX462_PIXEL_RATE_NORMAL;
		else
			dst_pixel_rate = IMX462_PIXEL_RATE_HDR;
		__v4l2_ctrl_s_ctrl_int64(imx462->pixel_rate,
					 dst_pixel_rate);
		__v4l2_ctrl_s_ctrl(imx462->link_freq,
				   dst_link_freq);
		imx462->cur_vts = mode->vts_def;
	}

	mutex_unlock(&imx462->mutex);

	return 0;
}

static int imx462_get_fmt(struct v4l2_subdev *sd,
			  struct v4l2_subdev_pad_config *cfg,
			  struct v4l2_subdev_format *fmt)
{
	struct imx462 *imx462 = to_imx462(sd);
	const struct imx462_mode *mode = imx462->cur_mode;

	mutex_lock(&imx462->mutex);
	if (fmt->which == V4L2_SUBDEV_FORMAT_TRY) {
#ifdef CONFIG_VIDEO_V4L2_SUBDEV_API
		fmt->format = *v4l2_subdev_get_try_format(sd, cfg, fmt->pad);
#else
		mutex_unlock(&imx462->mutex);
		return -ENOTTY;
#endif
	} else {
		fmt->format.width = mode->width;
		fmt->format.height = mode->height;
		fmt->format.code = mode->bus_fmt;
		fmt->format.field = V4L2_FIELD_NONE;
	}
	mutex_unlock(&imx462->mutex);
	return 0;
}

static int imx462_enum_mbus_code(struct v4l2_subdev *sd,
				 struct v4l2_subdev_pad_config *cfg,
				 struct v4l2_subdev_mbus_code_enum *code)
{
	struct imx462 *imx462 = to_imx462(sd);
	const struct imx462_mode *mode = imx462->cur_mode;

	if (code->index != 0)
		return -EINVAL;
	code->code = mode->bus_fmt;

	return 0;
}

static int imx462_enum_frame_sizes(struct v4l2_subdev *sd,
				   struct v4l2_subdev_pad_config *cfg,
				   struct v4l2_subdev_frame_size_enum *fse)
{
	struct imx462 *imx462 = to_imx462(sd);

	if (fse->index >= imx462->support_modes_num)
		return -EINVAL;

	if (fse->code != imx462->support_modes[fse->index].bus_fmt)
		return -EINVAL;

	fse->min_width  = imx462->support_modes[fse->index].width;
	fse->max_width  = imx462->support_modes[fse->index].width;
	fse->max_height = imx462->support_modes[fse->index].height;
	fse->min_height = imx462->support_modes[fse->index].height;

	return 0;
}

/*
 * Write a black level: BLKLEVEL low byte to 0x300a (spec) and the high
 * bits to 0x300b (ruling: cam_s_off accepts 0..0xFFF).
 */
static int imx462_write_blklevel(struct imx462 *imx462, u32 level)
{
	int ret;

	ret = imx462_write_reg(imx462->client, IMX462_REG_BLKLEVEL_L,
			       IMX462_REG_VALUE_08BIT, level & 0xff);
	ret |= imx462_write_reg(imx462->client, IMX462_REG_BLKLEVEL_H,
				IMX462_REG_VALUE_08BIT, (level >> 8) & 0x0f);
	return ret;
}

#ifdef USED_TEST_PATTERN
/*
 * Spec "Controls": 15 menu entries; 0x308c = (n << 4) | 1 (READ), black
 * level 0. Off clears bit 0 and restores the cam_s_off black level. The
 * 0x300e writes are public's (ruling).
 */
static int imx462_enable_test_pattern(struct imx462 *imx462, u32 pattern)
{
	u32 val = 0;

	imx462_read_reg(imx462->client,
			IMX462_REG_TEST_PATTERN,
			IMX462_REG_VALUE_08BIT,
			&val);
	val = imx462_test_pattern_reg(pattern, val);
	if (pattern) {
		imx462_write_blklevel(imx462, 0);
		imx462_write_reg(imx462->client,
				 0x300e,
				 IMX462_REG_VALUE_08BIT,
				 0x00);
	} else {
		imx462_write_blklevel(imx462, imx462->blklevel);
		imx462_write_reg(imx462->client,
				 0x300e,
				 IMX462_REG_VALUE_08BIT,
				 0x01);
	}
	return imx462_write_reg(imx462->client,
				IMX462_REG_TEST_PATTERN,
				IMX462_REG_VALUE_08BIT,
				val);
}
#endif

static int imx462_g_frame_interval(struct v4l2_subdev *sd,
				   struct v4l2_subdev_frame_interval *fi)
{
	struct imx462 *imx462 = to_imx462(sd);
	const struct imx462_mode *mode = imx462->cur_mode;

	mutex_lock(&imx462->mutex);
	fi->interval = mode->max_fps;
	mutex_unlock(&imx462->mutex);

	return 0;
}

static int imx462_g_mbus_config(struct v4l2_subdev *sd,
				struct v4l2_mbus_config *config)
{
	u32 val = 0;

	val = 1 << (IMX462_4LANES - 1) |
			V4L2_MBUS_CSI2_CHANNEL_0 |
			V4L2_MBUS_CSI2_CONTINUOUS_CLOCK;
	config->type = V4L2_MBUS_CCP2;	/* LVDS only */
	config->flags = val;

	return 0;
}

static int imx462_set_hdrae(struct imx462 *imx462,
			    struct preisp_hdrae_exp_s *ae)
{
	u32 l_exp_time, m_exp_time, s_exp_time;
	u32 l_gain, m_gain, s_gain;
	u32 shs1 = 0, shs2 = 0, rhs1 = 0;
	u32 gain_switch = 0;
	int ret = 0;
	u8 cg_mode = 0;
	u32 fsc = imx462->cur_vts;//The HDR mode vts is double by default to workaround T-line

	if (!imx462->has_init_exp && !imx462->streaming) {
		imx462->init_hdrae_exp = *ae;
		imx462->has_init_exp = true;
		dev_dbg(&imx462->client->dev, "imx462 don't stream, record exp for hdr!\n");
		return ret;
	}

	l_exp_time = ae->long_exp_reg;
	m_exp_time = ae->middle_exp_reg;
	s_exp_time = ae->short_exp_reg;
	l_gain = ae->long_gain_reg;
	m_gain = ae->middle_gain_reg;
	s_gain = ae->short_gain_reg;

	if (imx462->cur_mode->hdr_mode == HDR_X2) {
		//2 stagger
		l_gain = m_gain;
		l_exp_time = m_exp_time;
		cg_mode = ae->middle_cg_mode;
	}
	dev_dbg(&imx462->client->dev,
		"rev exp req: L_time=%d, gain=%d, S_time=%d, gain=%d\n",
		l_exp_time, l_gain,
		s_exp_time, s_gain);
	ret = imx462_read_reg(imx462->client, IMX462_GAIN_SWITCH_REG,
				IMX462_REG_VALUE_08BIT, &gain_switch);
	if (!g_isHCG && cg_mode == GAIN_MODE_HCG) {
		gain_switch |= 0x0110;
		g_isHCG = true;
	} else if (g_isHCG && cg_mode == GAIN_MODE_LCG) {
		gain_switch &= 0xef;
		gain_switch |= 0x100;
		g_isHCG = false;
	}

	rhs1 = 0x09;
	shs1 = rhs1 - s_exp_time - 1;
	shs2 = fsc - l_exp_time - 1;
	if (shs1 < 2)
		shs1 = 2;
	if (shs2 < (rhs1 + 2))
		shs2 = rhs1 + 2;
	else if (shs2 > (fsc - 2))
		shs2 = fsc - 2;

	ret |= imx462_write_reg(imx462->client, IMX462_REG_SHS1_L,
		IMX462_REG_VALUE_08BIT,
		IMX462_FETCH_LOW_BYTE_EXP(shs1));
	ret |= imx462_write_reg(imx462->client, IMX462_REG_SHS1_M,
		IMX462_REG_VALUE_08BIT,
		IMX462_FETCH_MID_BYTE_EXP(shs1));
	ret |= imx462_write_reg(imx462->client, IMX462_REG_SHS1_H,
		IMX462_REG_VALUE_08BIT,
		IMX462_FETCH_HIGH_BYTE_EXP(shs1));

	ret |= imx462_write_reg(imx462->client, IMX462_REG_SHS2_L,
		IMX462_REG_VALUE_08BIT,
		IMX462_FETCH_LOW_BYTE_EXP(shs2));
	ret |= imx462_write_reg(imx462->client, IMX462_REG_SHS2_M,
		IMX462_REG_VALUE_08BIT,
		IMX462_FETCH_MID_BYTE_EXP(shs2));
	ret |= imx462_write_reg(imx462->client, IMX462_REG_SHS2_H,
		IMX462_REG_VALUE_08BIT,
		IMX462_FETCH_HIGH_BYTE_EXP(shs2));

	ret |= imx462_write_reg(imx462->client, IMX462_REG_LF_GAIN,
		IMX462_REG_VALUE_08BIT,
		l_gain);
	ret |= imx462_write_reg(imx462->client, IMX462_REG_SF_GAIN,
		IMX462_REG_VALUE_08BIT,
		s_gain);

	if (gain_switch & 0x100) {
		ret |= imx462_write_reg(imx462->client,
				IMX462_GROUP_HOLD_REG,
				IMX462_REG_VALUE_08BIT,
				IMX462_GROUP_HOLD_START);
		ret |= imx462_write_reg(imx462->client, IMX462_GAIN_SWITCH_REG,
				IMX462_REG_VALUE_08BIT, gain_switch);
		ret |= imx462_write_reg(imx462->client,
				IMX462_GROUP_HOLD_REG,
				IMX462_REG_VALUE_08BIT,
				IMX462_GROUP_HOLD_END);
	}
	dev_dbg(&imx462->client->dev,
		"set l_gain:0x%x s_gain:0x%x shs2:0x%x shs1:0x%x\n",
		l_gain, s_gain, shs2, shs1);
	return ret;
}

static void imx462_get_module_inf(struct imx462 *imx462,
				  struct rkmodule_inf *inf)
{
	memset(inf, 0, sizeof(*inf));
	strscpy(inf->base.sensor, IMX462_NAME, sizeof(inf->base.sensor));
	strscpy(inf->base.module, imx462->module_name,
		sizeof(inf->base.module));
	strscpy(inf->base.lens, imx462->len_name, sizeof(inf->base.lens));
}

static int imx462_set_conversion_gain(struct imx462 *imx462, u32 *cg)
{
	int ret = 0;
	struct i2c_client *client = imx462->client;
	int cur_cg = *cg;
	u32 gain_switch = 0;

	ret = imx462_read_reg(client,
		IMX462_GAIN_SWITCH_REG,
		IMX462_REG_VALUE_08BIT,
		&gain_switch);
	if (g_isHCG && cur_cg == GAIN_MODE_LCG) {
		gain_switch &= 0xef;
		gain_switch |= 0x0100;
		g_isHCG = false;
	} else if (!g_isHCG && cur_cg == GAIN_MODE_HCG) {
		gain_switch |= 0x0110;
		g_isHCG = true;
	}

	if (gain_switch & 0x100) {
		ret |= imx462_write_reg(client,
			IMX462_GROUP_HOLD_REG,
			IMX462_REG_VALUE_08BIT,
			IMX462_GROUP_HOLD_START);
		ret |= imx462_write_reg(client,
			IMX462_GAIN_SWITCH_REG,
			IMX462_REG_VALUE_08BIT,
			gain_switch & 0xff);
		ret |= imx462_write_reg(client,
			IMX462_GROUP_HOLD_REG,
			IMX462_REG_VALUE_08BIT,
			IMX462_GROUP_HOLD_END);
	}

	return ret;
}

#define USED_SYS_DEBUG
#ifdef USED_SYS_DEBUG
//ag: echo 0 >  /sys/devices/platform/ff510000.i2c/i2c-1/1-0037/cam_s_cg
static ssize_t set_conversion_gain_status(struct device *dev,
	struct device_attribute *attr,
	const char *buf,
	size_t count)
{
	struct i2c_client *client = to_i2c_client(dev);
	struct v4l2_subdev *sd = i2c_get_clientdata(client);
	struct imx462 *imx462 = to_imx462(sd);
	int status = 0;
	int ret = 0;

	ret = kstrtoint(buf, 0, &status);
	if (!ret && status >= 0 && status < 2)
		imx462_set_conversion_gain(imx462, &status);
	else
		dev_err(dev, "input 0 for LCG, 1 for HCG, cur %d\n", status);
	return count;
}

/* cam_s_pwr: power-gpios, 0 off, 1 on (spec "sysfs") */
static ssize_t set_power_status(struct device *dev,
	struct device_attribute *attr,
	const char *buf,
	size_t count)
{
	struct i2c_client *client = to_i2c_client(dev);
	struct v4l2_subdev *sd = i2c_get_clientdata(client);
	struct imx462 *imx462 = to_imx462(sd);
	int status = 0;
	int ret = 0;

	ret = kstrtoint(buf, 0, &status);
	if (!ret && status >= 0 && status < 2)
		gpiod_set_value_cansleep(imx462->power_gpio, status);
	else
		dev_err(dev, "input 0 for power-down, 1 for power-up\n");
	return count;
}

/*
 * cam_s_off: the black level, 0..0xFFF (ruling). Remembered for
 * test-pattern off and written now if the sensor is powered (spec
 * "sysfs"); otherwise it applies at the next stream start, when the
 * test-pattern control restores it.
 */
static ssize_t set_black_level(struct device *dev,
	struct device_attribute *attr,
	const char *buf,
	size_t count)
{
	struct i2c_client *client = to_i2c_client(dev);
	struct v4l2_subdev *sd = i2c_get_clientdata(client);
	struct imx462 *imx462 = to_imx462(sd);
	int level = 0;
	int ret = 0;

	ret = kstrtoint(buf, 0, &level);
	if (ret || !imx462_blklevel_valid(level)) {
		dev_err(dev, "wrong offset\n");
		return count;
	}
	mutex_lock(&imx462->mutex);
	imx462->blklevel = level;
	if (pm_runtime_get_if_in_use(dev) > 0) {
		if (imx462_write_blklevel(imx462, level))
			dev_err(dev, "failed to write the offset\n");
		pm_runtime_put(dev);
	}
	mutex_unlock(&imx462->mutex);
	return count;
}

static struct device_attribute attributes[] = {
	__ATTR(cam_s_cg, S_IWUSR, NULL, set_conversion_gain_status),
	__ATTR(cam_s_pwr, S_IWUSR, NULL, set_power_status),
	__ATTR(cam_s_off, S_IWUSR, NULL, set_black_level),
};

static int add_sysfs_interfaces(struct device *dev)
{
	int i;

	for (i = 0; i < ARRAY_SIZE(attributes); i++)
		if (device_create_file(dev, attributes + i))
			goto undo;
	return 0;
undo:
	for (i--; i >= 0 ; i--)
		device_remove_file(dev, attributes + i);
	dev_err(dev, "%s: failed to create sysfs interface\n", __func__);
	return -ENODEV;
}

static void remove_sysfs_interfaces(struct device *dev)
{
	int i;

	for (i = ARRAY_SIZE(attributes) - 1; i >= 0; i--)
		device_remove_file(dev, attributes + i);
}
#endif

static long imx462_ioctl(struct v4l2_subdev *sd, unsigned int cmd, void *arg)
{
	struct imx462 *imx462 = to_imx462(sd);
	struct rkmodule_hdr_cfg *hdr;
	struct rkmodule_lvds_cfg *lvds_cfg;
	struct rkmodule_sensor_offset *offset;
	u32 i, h, w;
	long ret = 0;
	s64 dst_pixel_rate = 0;
	s32 dst_link_freq = 0;

	BUILD_BUG_ON(RKMODULE_GET_SENSOR_OFFSET != 0x800856D4);
	BUILD_BUG_ON(RKMODULE_SET_QUICK_STREAM != 0x400456CA);

	switch (cmd) {
	case RKMODULE_GET_MODULE_INFO:
		imx462_get_module_inf(imx462, (struct rkmodule_inf *)arg);
		break;
	case PREISP_CMD_SET_HDRAE_EXP:
		ret = imx462_set_hdrae(imx462, arg);
		break;
	case RKMODULE_GET_HDR_CFG:
		hdr = (struct rkmodule_hdr_cfg *)arg;
		if (imx462->cur_mode->hdr_mode == NO_HDR)
			hdr->esp.mode = HDR_NORMAL_VC;
		else
			hdr->esp.mode = HDR_ID_CODE;
		hdr->hdr_mode = imx462->cur_mode->hdr_mode;
		break;
	case RKMODULE_SET_HDR_CFG:
		hdr = (struct rkmodule_hdr_cfg *)arg;
		for (i = 0; i < imx462->support_modes_num; i++) {
			if (imx462->support_modes[i].hdr_mode == hdr->hdr_mode) {
				imx462->cur_mode = &imx462->support_modes[i];
				break;
			}
		}
		if (i == imx462->support_modes_num) {
			dev_err(&imx462->client->dev,
				"not find hdr mode:%d config\n",
				hdr->hdr_mode);
			ret = -EINVAL;
		} else {
			w = imx462->cur_mode->hts_def - imx462->cur_mode->width;
			h = imx462->cur_mode->vts_def - imx462->cur_mode->height;
			__v4l2_ctrl_modify_range(imx462->hblank, w, w, 1, w);
			__v4l2_ctrl_modify_range(imx462->vblank, 0,
				IMX462_VTS_MAX - imx462->cur_mode->height,
				1, h);
			dst_link_freq = 0;
			if (imx462->cur_mode->hdr_mode == NO_HDR)
				dst_pixel_rate = IMX462_PIXEL_RATE_NORMAL;
			else
				dst_pixel_rate = IMX462_PIXEL_RATE_HDR;
			__v4l2_ctrl_s_ctrl_int64(imx462->pixel_rate,
						 dst_pixel_rate);
			__v4l2_ctrl_s_ctrl(imx462->link_freq,
					   dst_link_freq);
			imx462->cur_vts = imx462->cur_mode->vts_def;
		}
		break;
	case RKMODULE_SET_CONVERSION_GAIN:
		ret = imx462_set_conversion_gain(imx462, (u32 *)arg);
		break;
	case RKMODULE_GET_LVDS_CFG:
		lvds_cfg = (struct rkmodule_lvds_cfg *)arg;
		memcpy(lvds_cfg, &imx462->cur_mode->lvds_cfg,
			sizeof(struct rkmodule_lvds_cfg));
		break;
	case RKMODULE_SET_QUICK_STREAM:
		/* rejected (spec "ioctls") */
		dev_warn(&imx462->client->dev, "not quick stream.\n");
		ret = -EINVAL;
		break;
	case RKMODULE_GET_SENSOR_OFFSET:
		/* the active-area offset (spec "ioctls") */
		offset = (struct rkmodule_sensor_offset *)arg;
		offset->left = IMX462_SENSOR_OFFSET_LEFT;
		offset->top = IMX462_SENSOR_OFFSET_TOP;
		break;
	default:
		ret = -ENOIOCTLCMD;
		break;
	}
	return ret;
}

#ifdef CONFIG_COMPAT
static long imx462_compat_ioctl32(struct v4l2_subdev *sd,
				  unsigned int cmd, unsigned long arg)
{
	void __user *up = compat_ptr(arg);
	struct rkmodule_inf *inf;
	struct rkmodule_hdr_cfg *hdr;
	struct preisp_hdrae_exp_s *hdrae;
	struct rkmodule_sensor_offset offset;
	long ret;
	u32 cg = 0;
	u32 stream = 0;

	switch (cmd) {
	case RKMODULE_GET_MODULE_INFO:
		inf = kzalloc(sizeof(*inf), GFP_KERNEL);
		if (!inf) {
			ret = -ENOMEM;
			return ret;
		}

		ret = imx462_ioctl(sd, cmd, inf);
		if (!ret) {
			ret = copy_to_user(up, inf, sizeof(*inf));
			if (ret)
				ret = -EFAULT;
		}
		kfree(inf);
		break;
	case RKMODULE_GET_HDR_CFG:
		hdr = kzalloc(sizeof(*hdr), GFP_KERNEL);
		if (!hdr) {
			ret = -ENOMEM;
			return ret;
		}

		ret = imx462_ioctl(sd, cmd, hdr);
		if (!ret) {
			ret = copy_to_user(up, hdr, sizeof(*hdr));
			if (ret)
				ret = -EFAULT;
		}
		kfree(hdr);
		break;
	case RKMODULE_SET_HDR_CFG:
		hdr = kzalloc(sizeof(*hdr), GFP_KERNEL);
		if (!hdr) {
			ret = -ENOMEM;
			return ret;
		}

		if (copy_from_user(hdr, up, sizeof(*hdr)))
			return -EFAULT;

		ret = imx462_ioctl(sd, cmd, hdr);
		kfree(hdr);
		break;
	case PREISP_CMD_SET_HDRAE_EXP:
		hdrae = kzalloc(sizeof(*hdrae), GFP_KERNEL);
		if (!hdrae) {
			ret = -ENOMEM;
			return ret;
		}

		if (copy_from_user(hdrae, up, sizeof(*hdrae)))
			return -EFAULT;

		ret = imx462_ioctl(sd, cmd, hdrae);
		kfree(hdrae);
		break;
	case RKMODULE_SET_CONVERSION_GAIN:
		if (copy_from_user(&cg, up, sizeof(cg)))
			return -EFAULT;

		ret = imx462_ioctl(sd, cmd, &cg);
		break;
	case RKMODULE_SET_QUICK_STREAM:
		if (copy_from_user(&stream, up, sizeof(u32)))
			return -EFAULT;

		ret = imx462_ioctl(sd, cmd, &stream);
		break;
	case RKMODULE_GET_SENSOR_OFFSET:
		ret = imx462_ioctl(sd, cmd, &offset);
		if (!ret && copy_to_user(up, &offset, sizeof(offset)))
			ret = -EFAULT;
		break;
	default:
		ret = -ENOIOCTLCMD;
		break;
	}

	return ret;
}
#endif

/*
 * Spec "Streaming", start step 2: 0x3009 bit 4 (HCG) from the current
 * conversion-gain choice, read-modify-write, so HCG survives a restart.
 */
static int imx462_apply_conversion_gain(struct imx462 *imx462)
{
	int ret = 0;
	struct i2c_client *client = imx462->client;
	u32 val = 0;

	ret = imx462_read_reg(client,
		IMX462_GAIN_SWITCH_REG,
		IMX462_REG_VALUE_08BIT,
		&val);
	if (ret)
		return ret;
	if (g_isHCG)
		val |= IMX462_HCG_BIT;
	else
		val &= ~IMX462_HCG_BIT;
	return imx462_write_reg(client,
		IMX462_GAIN_SWITCH_REG,
		IMX462_REG_VALUE_08BIT,
		val & 0xff);
}

/* The line time of the current mode, from its uncropped VTS (ruling). */
static u32 imx462_mode_f1h_ns(struct imx462 *imx462)
{
	return imx462_f1h_ns(
		lvds_supported_modes[imx462->cur_mode -
				     imx462->support_modes].vts_def);
}

/* One XVS low pulse of one line time; XVS idles high. */
static void imx462_xvs_pulse(struct imx462 *imx462)
{
	if (!imx462->xvs_gpio)
		return;
	gpiod_set_value_cansleep(imx462->xvs_gpio, 0);
	udelay(DIV_ROUND_UP(imx462->f1h_ns, 1000));
	gpiod_set_value_cansleep(imx462->xvs_gpio, 1);
}

static void imx462_xvs_work(struct work_struct *work)
{
	struct imx462 *imx462 = container_of(work, struct imx462, xvs_work);

	imx462_xvs_pulse(imx462);
}

/* Every vsync_ms in slave mode: queue an XVS pulse (hardirq context). */
static enum hrtimer_restart imx462_hrtimer(struct hrtimer *timer)
{
	struct imx462 *imx462 = container_of(timer, struct imx462, timer);

	schedule_work(&imx462->xvs_work);
	hrtimer_forward_now(timer, ms_to_ktime(READ_ONCE(imx462->vsync_ms)));
	return HRTIMER_RESTART;
}

static int imx462_xhs_enable(struct imx462 *imx462, bool on)
{
	struct pwm_state state;

	pwm_get_state(imx462->pwm, &state);
	state.enabled = on;
	return pwm_apply_state(imx462->pwm, &state);
}

/*
 * Leave standby in the mode the exposure control chose (spec
 * "Streaming"). Master: the sensor drives sync. Slave: the master is held,
 * the hrtimer paces XVS every vsync_ms and the PWM supplies XHS.
 */
static int __imx462_go(struct imx462 *imx462)
{
	struct i2c_client *client = imx462->client;
	int ret;

	imx462->f1h_ns = imx462_mode_f1h_ns(imx462);
	if (!imx462->slave) {
		ret = imx462_write_reg(client, IMX462_REG_XVS_XHS_OUT,
			IMX462_REG_VALUE_08BIT, IMX462_XVS_XHS_OUT_MASTER);
		ret |= imx462_write_reg(client, IMX462_REG_CTRL_MODE,
			IMX462_REG_VALUE_08BIT, IMX462_MODE_STREAMING);
		if (ret)
			return ret;
		msleep(IMX462_STANDBY_SETTLE_MS);
		imx462->running_slave = false;
		return imx462_write_reg(client, IMX462_REG_MASTER_START,
			IMX462_REG_VALUE_08BIT, 0);
	}

	ret = imx462_write_reg(client, IMX462_REG_MASTER_START,
		IMX462_REG_VALUE_08BIT, 1);
	ret |= imx462_write_reg(client, IMX462_REG_XVS_XHS_OUT,
		IMX462_REG_VALUE_08BIT, IMX462_XVS_XHS_OUT_SLAVE);
	ret |= imx462_write_reg(client, IMX462_REG_CTRL_MODE,
		IMX462_REG_VALUE_08BIT, IMX462_MODE_STREAMING);
	if (ret)
		return ret;
	msleep(IMX462_STANDBY_SETTLE_MS);
	imx462->running_slave = true;
	hrtimer_start(&imx462->timer,
		      ms_to_ktime(max_t(u32, imx462->vsync_ms, 1)),
		      HRTIMER_MODE_REL);
	ret = imx462_xhs_enable(imx462, true);
	if (ret)
		dev_err(&client->dev, "Failed to enable the XHS pwm (%d)\n",
			ret);
	imx462_xvs_pulse(imx462);
	return ret;
}

/*
 * Enter standby and wait 30 ms; then in master mode hold the master, in
 * slave mode stop the PWM, the timer and the work, leaving XVS high.
 */
static int __imx462_halt(struct imx462 *imx462)
{
	struct i2c_client *client = imx462->client;
	int ret;

	ret = imx462_write_reg(client, IMX462_REG_CTRL_MODE,
		IMX462_REG_VALUE_08BIT, IMX462_MODE_SW_STANDBY);
	msleep(IMX462_STANDBY_SETTLE_MS);
	if (!imx462->running_slave)
		return ret | imx462_write_reg(client, IMX462_REG_MASTER_START,
			IMX462_REG_VALUE_08BIT, 1);

	imx462_xhs_enable(imx462, false);
	hrtimer_cancel(&imx462->timer);
	cancel_work_sync(&imx462->xvs_work);
	if (imx462->xvs_gpio)
		gpiod_set_value_cansleep(imx462->xvs_gpio, 1);
	imx462->running_slave = false;
	return ret;
}

static int __imx462_start_stream(struct imx462 *imx462)
{
	int ret;

	ret = imx462_write_array(imx462->client, imx462->cur_mode->reg_list);
	if (ret)
		return ret;
	ret = imx462_write_array(imx462->client,
				 imx462->cur_mode->crop_reg_list);
	if (ret)
		return ret;
	ret = imx462_apply_conversion_gain(imx462);
	if (ret)
		return ret;
	/* In case these controls are set before streaming */
	ret = __v4l2_ctrl_handler_setup(&imx462->ctrl_handler);
	if (ret)
		return ret;
	if (imx462->has_init_exp && imx462->cur_mode->hdr_mode != NO_HDR) {
		ret = imx462_ioctl(&imx462->subdev, PREISP_CMD_SET_HDRAE_EXP,
			&imx462->init_hdrae_exp);
		if (ret) {
			dev_err(&imx462->client->dev,
				"init exp fail in hdr mode\n");
			return ret;
		}
	}

	return __imx462_go(imx462);
}

static int __imx462_stop_stream(struct imx462 *imx462)
{
	return __imx462_halt(imx462);
}

static int imx462_s_stream(struct v4l2_subdev *sd, int on)
{
	struct imx462 *imx462 = to_imx462(sd);
	struct i2c_client *client = imx462->client;
	int ret = 0;

	mutex_lock(&imx462->mutex);
	on = !!on;
	if (on == imx462->streaming)
		goto unlock_and_return;

	if (on) {
		ret = pm_runtime_get_sync(&client->dev);
		if (ret < 0) {
			pm_runtime_put_noidle(&client->dev);
			goto unlock_and_return;
		}

		ret = __imx462_start_stream(imx462);
		if (ret) {
			v4l2_err(sd, "start stream failed while write regs\n");
			pm_runtime_put(&client->dev);
			goto unlock_and_return;
		}
	} else {
		__imx462_stop_stream(imx462);
		pm_runtime_put(&client->dev);
	}

	imx462->streaming = on;

unlock_and_return:
	mutex_unlock(&imx462->mutex);

	return ret;
}

static int imx462_s_power(struct v4l2_subdev *sd, int on)
{
	struct imx462 *imx462 = to_imx462(sd);
	struct i2c_client *client = imx462->client;
	int ret = 0;

	mutex_lock(&imx462->mutex);

	/* If the power state is not modified - no work to do. */
	if (imx462->power_on == !!on)
		goto unlock_and_return;

	if (on) {
		ret = pm_runtime_get_sync(&client->dev);
		if (ret < 0) {
			pm_runtime_put_noidle(&client->dev);
			goto unlock_and_return;
		}

		ret = imx462_write_array(imx462->client, imx462_global_regs);
		if (ret) {
			v4l2_err(sd, "could not set init registers\n");
			pm_runtime_put_noidle(&client->dev);
			goto unlock_and_return;
		}

		imx462->power_on = true;
	} else {
		pm_runtime_put(&client->dev);
		imx462->power_on = false;
	}

unlock_and_return:
	mutex_unlock(&imx462->mutex);

	return ret;
}

/* Calculate the delay in us by clock rate and clock cycles */
static inline u32 imx462_cal_delay(u32 cycles)
{
	return DIV_ROUND_UP(cycles, IMX462_XVCLK_FREQ / 1000 / 1000);
}

/*
 * The supplies are optional (ruling): the spec has ZWO enabling two, which
 * two is unresolved, and the S50 DT names its supplies differently from
 * the public driver. Each one present is enabled in order and disabled in
 * reverse.
 */
static int imx462_regulators_enable(struct imx462 *imx462)
{
	int i, ret;

	for (i = 0; i < IMX462_NUM_SUPPLIES; i++) {
		if (!imx462->supplies[i].consumer)
			continue;
		ret = regulator_enable(imx462->supplies[i].consumer);
		if (ret)
			goto undo;
	}
	return 0;
undo:
	while (--i >= 0)
		if (imx462->supplies[i].consumer)
			regulator_disable(imx462->supplies[i].consumer);
	return ret;
}

static void imx462_regulators_disable(struct imx462 *imx462)
{
	int i;

	for (i = IMX462_NUM_SUPPLIES - 1; i >= 0; i--)
		if (imx462->supplies[i].consumer)
			regulator_disable(imx462->supplies[i].consumer);
}

static int __imx462_power_on(struct imx462 *imx462)
{
	int ret;
	u32 delay_us;
	struct device *dev = &imx462->client->dev;

	if (!IS_ERR_OR_NULL(imx462->pins_default)) {
		ret = pinctrl_select_state(imx462->pinctrl,
					   imx462->pins_default);
		if (ret < 0)
			dev_err(dev, "could not set pins\n");
	}

	/* No clock: the module has its own oscillator (spec, INFERRED). */
	ret = imx462_regulators_enable(imx462);
	if (ret < 0) {
		dev_err(dev, "Failed to enable regulators\n");
		return ret;
	}

	gpiod_set_value_cansleep(imx462->power_gpio, 1);

	if (!IS_ERR(imx462->reset_gpio))
		gpiod_set_value_cansleep(imx462->reset_gpio, 0);
	usleep_range(500, 1000);
	if (!IS_ERR(imx462->reset_gpio))
		gpiod_set_value_cansleep(imx462->reset_gpio, 1);

	if (!IS_ERR(imx462->pwdn_gpio))
		gpiod_set_value_cansleep(imx462->pwdn_gpio, 1);

	/* 8192 cycles prior to first SCCB transaction */
	delay_us = imx462_cal_delay(8192);
	usleep_range(delay_us, delay_us * 2);
	usleep_range(5000, 10000);
	return 0;
}

static void __imx462_power_off(struct imx462 *imx462)
{
	int ret;
	struct device *dev = &imx462->client->dev;

	if (!IS_ERR(imx462->pwdn_gpio))
		gpiod_set_value_cansleep(imx462->pwdn_gpio, 0);
	if (!IS_ERR(imx462->reset_gpio))
		gpiod_set_value_cansleep(imx462->reset_gpio, 0);
	if (!IS_ERR_OR_NULL(imx462->pins_sleep)) {
		ret = pinctrl_select_state(imx462->pinctrl,
					   imx462->pins_sleep);
		if (ret < 0)
			dev_dbg(dev, "could not set pins\n");
	}
	imx462_regulators_disable(imx462);
	gpiod_set_value_cansleep(imx462->power_gpio, 0);
}

static int imx462_runtime_resume(struct device *dev)
{
	struct i2c_client *client = to_i2c_client(dev);
	struct v4l2_subdev *sd = i2c_get_clientdata(client);
	struct imx462 *imx462 = to_imx462(sd);

	return __imx462_power_on(imx462);
}

static int imx462_runtime_suspend(struct device *dev)
{
	struct i2c_client *client = to_i2c_client(dev);
	struct v4l2_subdev *sd = i2c_get_clientdata(client);
	struct imx462 *imx462 = to_imx462(sd);

	__imx462_power_off(imx462);

	return 0;
}

/*
 * Apply a valid crop (spec "Window crop"): rewrite the crop table and set
 * the current mode's width, height and VTS = height + 45. It reaches the
 * sensor at the next stream start, after the mode table. In HDR the mode
 * keeps public's doubled VTS convention (ruling); the VMAX register is
 * height + 45 in both.
 */
static void imx462_apply_crop(struct imx462 *imx462,
			      const struct imx462_rect *r)
{
	struct imx462_mode *mode =
		&imx462->modes[imx462->cur_mode - imx462->support_modes];
	u32 vts = imx462_crop_vts(r->height);

	imx462_crop_fill(imx462->crop_regs, r);
	mode->width = r->width;
	mode->height = r->height;
	mode->vts_def = mode->hdr_mode == HDR_X2 ? 2 * vts : vts;
	imx462->cur_vts = mode->vts_def;
	imx462->crop.left = r->left;
	imx462->crop.top = r->top;
	imx462->crop.width = r->width;
	imx462->crop.height = r->height;
}

#ifdef CONFIG_VIDEO_V4L2_SUBDEV_API
static int imx462_open(struct v4l2_subdev *sd, struct v4l2_subdev_fh *fh)
{
	struct imx462 *imx462 = to_imx462(sd);
	struct v4l2_mbus_framefmt *try_fmt =
				v4l2_subdev_get_try_format(sd, fh->pad, 0);
	const struct imx462_mode *def_mode = &imx462->support_modes[0];

	mutex_lock(&imx462->mutex);
	/* Initialize try_fmt */
	try_fmt->width = def_mode->width;
	try_fmt->height = def_mode->height;
	try_fmt->code = def_mode->bus_fmt;
	try_fmt->field = V4L2_FIELD_NONE;

	/*
	 * Spec "Window crop": the full window if no crop is set, then HFLIP,
	 * VFLIP and the test pattern to 0 and VBLANK to 2, on every open.
	 */
	if (!imx462->crop_set) {
		struct imx462_rect full = {
			.left = 0, .top = 0,
			.width = IMX462_CROP_MAX_WIDTH,
			.height = IMX462_CROP_MAX_HEIGHT,
		};

		imx462_apply_crop(imx462, &full);
		imx462->crop_set = true;
	}
	__v4l2_ctrl_s_ctrl(imx462->hflip, 0);
	__v4l2_ctrl_s_ctrl(imx462->vflip, 0);
#ifdef USED_TEST_PATTERN
	__v4l2_ctrl_s_ctrl(imx462->test_pattern, 0);
#endif
	__v4l2_ctrl_s_ctrl(imx462->vblank, 2);

	mutex_unlock(&imx462->mutex);

	return 0;
}
#endif

static int imx462_enum_frame_interval(struct v4l2_subdev *sd,
				       struct v4l2_subdev_pad_config *cfg,
				       struct v4l2_subdev_frame_interval_enum *fie)
{
	struct imx462 *imx462 = to_imx462(sd);

	if (fie->index >= imx462->support_modes_num)
		return -EINVAL;

	fie->code = imx462->support_modes[fie->index].bus_fmt;
	fie->width = imx462->support_modes[fie->index].width;
	fie->height = imx462->support_modes[fie->index].height;
	fie->interval = imx462->support_modes[fie->index].max_fps;
	fie->reserved[0] = imx462->support_modes[fie->index].hdr_mode;
	return 0;
}

/*
 * Spec "Window crop": CROP returns the stored rectangle; CROP_BOUNDS
 * returns 0, 0 and the current mode's size.
 */
static int imx462_get_selection(struct v4l2_subdev *sd,
				struct v4l2_subdev_pad_config *cfg,
				struct v4l2_subdev_selection *sel)
{
	struct imx462 *imx462 = to_imx462(sd);
	int ret = 0;

	mutex_lock(&imx462->mutex);
	switch (sel->target) {
	case V4L2_SEL_TGT_CROP_BOUNDS:
		sel->r.left = 0;
		sel->r.top = 0;
		sel->r.width = imx462->cur_mode->width;
		sel->r.height = imx462->cur_mode->height;
		break;
	case V4L2_SEL_TGT_CROP:
		sel->r = imx462->crop;
		break;
	default:
		ret = -EINVAL;
		break;
	}
	mutex_unlock(&imx462->mutex);
	return ret;
}

/*
 * Spec "Window crop": set V4L2_SEL_TGT_CROP. An invalid rectangle gives
 * -EINVAL. V4L2_SUBDEV_FORMAT_TRY only validates (ruling).
 */
static int imx462_set_selection(struct v4l2_subdev *sd,
				struct v4l2_subdev_pad_config *cfg,
				struct v4l2_subdev_selection *sel)
{
	struct imx462 *imx462 = to_imx462(sd);
	struct device *dev = &imx462->client->dev;
	struct imx462_rect r = {
		.left = sel->r.left, .top = sel->r.top,
		.width = sel->r.width, .height = sel->r.height,
	};

	if (sel->target != V4L2_SEL_TGT_CROP)
		return -EINVAL;
	if (!imx462_crop_valid(&r)) {
		dev_err(dev, "invalid parameter: crop %d,%d %ux%u\n",
			r.left, r.top, r.width, r.height);
		dev_err(dev, "Failed to set crop\n");
		return -EINVAL;
	}
	if (sel->which == V4L2_SUBDEV_FORMAT_TRY)
		return 0;

	mutex_lock(&imx462->mutex);
	imx462_apply_crop(imx462, &r);
	imx462->crop_set = true;
	mutex_unlock(&imx462->mutex);
	return 0;
}

static const struct dev_pm_ops imx462_pm_ops = {
	SET_RUNTIME_PM_OPS(imx462_runtime_suspend,
			   imx462_runtime_resume, NULL)
};

#ifdef CONFIG_VIDEO_V4L2_SUBDEV_API
static const struct v4l2_subdev_internal_ops imx462_internal_ops = {
	.open = imx462_open,
};
#endif

static const struct v4l2_subdev_core_ops imx462_core_ops = {
	.s_power = imx462_s_power,
	.ioctl = imx462_ioctl,
#ifdef CONFIG_COMPAT
	.compat_ioctl32 = imx462_compat_ioctl32,
#endif
};

static const struct v4l2_subdev_video_ops imx462_video_ops = {
	.s_stream = imx462_s_stream,
	.g_frame_interval = imx462_g_frame_interval,
	.g_mbus_config = imx462_g_mbus_config,
};

static const struct v4l2_subdev_pad_ops imx462_pad_ops = {
	.enum_mbus_code = imx462_enum_mbus_code,
	.enum_frame_size = imx462_enum_frame_sizes,
	.enum_frame_interval = imx462_enum_frame_interval,
	.get_fmt = imx462_get_fmt,
	.set_fmt = imx462_set_fmt,
	.get_selection = imx462_get_selection,
	.set_selection = imx462_set_selection,
};

static const struct v4l2_subdev_ops imx462_subdev_ops = {
	.core	= &imx462_core_ops,
	.video	= &imx462_video_ops,
	.pad	= &imx462_pad_ops,
};

static int imx462_set_ctrl(struct v4l2_ctrl *ctrl)
{
	struct imx462 *imx462 = container_of(ctrl->handler,
					     struct imx462, ctrl_handler);
	struct i2c_client *client = imx462->client;
	struct imx462_exp exp = { 0 };
	bool linear = imx462->cur_mode->hdr_mode == NO_HDR;
	bool restart = false;
	int ret = 0;
	u32 shs1 = 0;
	u32 vts = 0;
	u32 val = 0;

	/*
	 * VBLANK no longer narrows the exposure range (ruling: the range is
	 * 2 ... 66,666,666, spec "Controls").
	 *
	 * Exposure in linear mode (spec "Controls"): below L3 lines master
	 * mode, from L3 slave mode. The choice is kept even while powered
	 * off, for the next stream start. A change of mode, or of the slave
	 * period, while streaming restarts the stream around the writes.
	 */
	if (ctrl->id == V4L2_CID_EXPOSURE && linear) {
		imx462_exp_decide(ctrl->val, imx462->cur_vts,
				  imx462->cur_mode->vts_def,
				  imx462_mode_f1h_ns(imx462), &exp);
		restart = imx462->streaming &&
			  (exp.slave != imx462->slave ||
			   (exp.slave && exp.vsync_ms != imx462->vsync_ms));
		imx462->slave = exp.slave;
		WRITE_ONCE(imx462->vsync_ms, exp.vsync_ms);
		if (!restart)
			gpiod_set_value_cansleep(imx462->master_gpio, exp.slave);
	}

	if (!pm_runtime_get_if_in_use(&client->dev))
		return 0;

	switch (ctrl->id) {
	case V4L2_CID_EXPOSURE:
		if (linear) {
			if (restart) {
				ret = __imx462_halt(imx462);
				gpiod_set_value_cansleep(imx462->master_gpio,
							 exp.slave);
			}
			ret |= imx462_write_reg(client, IMX462_REG_SHS1_H,
				IMX462_REG_VALUE_08BIT,
				IMX462_FETCH_HIGH_BYTE_EXP(exp.shs1));
			ret |= imx462_write_reg(client, IMX462_REG_SHS1_M,
				IMX462_REG_VALUE_08BIT,
				IMX462_FETCH_MID_BYTE_EXP(exp.shs1));
			ret |= imx462_write_reg(client, IMX462_REG_SHS1_L,
				IMX462_REG_VALUE_08BIT,
				IMX462_FETCH_LOW_BYTE_EXP(exp.shs1));
			ret |= imx462_write_reg(client, IMX462_REG_VTS_H,
				IMX462_REG_VALUE_08BIT,
				IMX462_FETCH_HIGH_BYTE_VTS(exp.vmax));
			ret |= imx462_write_reg(client, IMX462_REG_VTS_M,
				IMX462_REG_VALUE_08BIT,
				IMX462_FETCH_MID_BYTE_VTS(exp.vmax));
			ret |= imx462_write_reg(client, IMX462_REG_VTS_L,
				IMX462_REG_VALUE_08BIT,
				IMX462_FETCH_LOW_BYTE_VTS(exp.vmax));
			if (restart)
				ret |= __imx462_go(imx462);
			dev_dbg(&client->dev,
				"set exposure %d: %s, shs1 %u, vmax %u, vsync %u ms\n",
				ctrl->val, exp.slave ? "slave" : "master",
				exp.shs1, exp.vmax, exp.vsync_ms);
			break;
		}
		/* HDR: as public (ruling) */
		shs1 = imx462->cur_vts - (ctrl->val + 1);
		ret = imx462_write_reg(imx462->client,
			IMX462_REG_SHS1_H,
			IMX462_REG_VALUE_08BIT,
			IMX462_FETCH_HIGH_BYTE_EXP(shs1));
		ret |= imx462_write_reg(imx462->client,
			IMX462_REG_SHS1_M,
			IMX462_REG_VALUE_08BIT,
			IMX462_FETCH_MID_BYTE_EXP(shs1));
		ret |= imx462_write_reg(imx462->client,
			IMX462_REG_SHS1_L,
			IMX462_REG_VALUE_08BIT,
			IMX462_FETCH_LOW_BYTE_EXP(shs1));
		dev_dbg(&client->dev, "set exposure 0x%x, cur_vts 0x%x,shs1 0x%x\n",
			ctrl->val, imx462->cur_vts, shs1);
		break;
	case V4L2_CID_ANALOGUE_GAIN:
		ret = imx462_write_reg(imx462->client,
			IMX462_REG_LF_GAIN,
			IMX462_REG_VALUE_08BIT,
			ctrl->val);
		dev_dbg(&client->dev, "set analog gain 0x%x\n",
			ctrl->val);
		break;
	case V4L2_CID_VBLANK:
		vts = ctrl->val + imx462->cur_mode->height;
		imx462->cur_vts = vts;
		if (imx462->cur_mode->hdr_mode == HDR_X2)
			vts /= 2;
		ret = imx462_write_reg(imx462->client,
			IMX462_REG_VTS_H,
			IMX462_REG_VALUE_08BIT,
			IMX462_FETCH_HIGH_BYTE_VTS(vts));
		ret |= imx462_write_reg(imx462->client,
			IMX462_REG_VTS_M,
			IMX462_REG_VALUE_08BIT,
			IMX462_FETCH_MID_BYTE_VTS(vts));
		ret |= imx462_write_reg(imx462->client,
			IMX462_REG_VTS_L,
			IMX462_REG_VALUE_08BIT,
			IMX462_FETCH_LOW_BYTE_VTS(vts));
		dev_dbg(&client->dev, "set vts 0x%x\n",
			vts);
		break;
	case V4L2_CID_TEST_PATTERN:
#ifdef USED_TEST_PATTERN
		ret = imx462_enable_test_pattern(imx462, ctrl->val);
#endif
		break;
	case V4L2_CID_HFLIP:
		ret = imx462_read_reg(client,
				      IMX462_FLIP_REG,
				      IMX462_REG_VALUE_08BIT,
				      &val);
		if (ctrl->val)
			val |= MIRROR_BIT_MASK;
		else
			val &= ~MIRROR_BIT_MASK;
		ret |= imx462_write_reg(client,
					IMX462_FLIP_REG,
					IMX462_REG_VALUE_08BIT,
					val);
		if (ret == 0)
			imx462->flip = val;
		break;
	case V4L2_CID_VFLIP:
		ret = imx462_read_reg(client,
				      IMX462_FLIP_REG,
				      IMX462_REG_VALUE_08BIT,
				      &val);
		if (ctrl->val)
			val |= FLIP_BIT_MASK;
		else
			val &= ~FLIP_BIT_MASK;
		ret |= imx462_write_reg(client,
					IMX462_FLIP_REG,
					IMX462_REG_VALUE_08BIT,
					val);
		if (ret == 0)
			imx462->flip = val;
		break;
	default:
		dev_warn(&client->dev, "%s Unhandled id:0x%x, val:0x%x\n",
			 __func__, ctrl->id, ctrl->val);
		break;
	}

	pm_runtime_put(&client->dev);

	return ret;
}

static const struct v4l2_ctrl_ops imx462_ctrl_ops = {
	.s_ctrl = imx462_set_ctrl,
};

static int imx462_initialize_controls(struct imx462 *imx462)
{
	const struct imx462_mode *mode;
	struct v4l2_ctrl_handler *handler;
	s64 vblank_def;
	u32 h_blank;
	int ret;
	s32 dst_link_freq = 0;
	s64 dst_pixel_rate = 0;

	handler = &imx462->ctrl_handler;
	mode = imx462->cur_mode;
	ret = v4l2_ctrl_handler_init(handler, 9);
	if (ret)
		return ret;
	handler->lock = &imx462->mutex;

	imx462->link_freq = v4l2_ctrl_new_int_menu(handler, NULL, V4L2_CID_LINK_FREQ,
				      0, 0, link_freq_menu_items);

	dst_link_freq = 0;
	if (imx462->cur_mode->hdr_mode == NO_HDR)
		dst_pixel_rate = IMX462_PIXEL_RATE_NORMAL;
	else
		dst_pixel_rate = IMX462_PIXEL_RATE_HDR;
	__v4l2_ctrl_s_ctrl(imx462->link_freq,
			   dst_link_freq);
	imx462->pixel_rate = v4l2_ctrl_new_std(handler, NULL, V4L2_CID_PIXEL_RATE,
			  0, IMX462_PIXEL_RATE_HDR, 1, dst_pixel_rate);

	h_blank = mode->hts_def - mode->width;

	imx462->hblank = v4l2_ctrl_new_std(handler, NULL, V4L2_CID_HBLANK,
				h_blank, h_blank, 1, h_blank);
	if (imx462->hblank)
		imx462->hblank->flags |= V4L2_CTRL_FLAG_READ_ONLY;

	vblank_def = mode->vts_def - mode->height;
	imx462->cur_vts = mode->vts_def;
	imx462->vblank = v4l2_ctrl_new_std(handler, &imx462_ctrl_ops,
				V4L2_CID_VBLANK, 0,
				IMX462_VTS_MAX - mode->height,
				1, vblank_def);

	/* 2 ... 66,666,666 lines: long exposures run in slave mode */
	imx462->exposure = v4l2_ctrl_new_std(handler, &imx462_ctrl_ops,
				V4L2_CID_EXPOSURE, IMX462_EXPOSURE_MIN,
				IMX462_EXPOSURE_MAX, IMX462_EXPOSURE_STEP,
				mode->exp_def);

	imx462->anal_gain = v4l2_ctrl_new_std(handler, &imx462_ctrl_ops,
				V4L2_CID_ANALOGUE_GAIN, IMX462_GAIN_MIN,
				IMX462_GAIN_MAX, IMX462_GAIN_STEP,
				IMX462_GAIN_DEFAULT);

#ifdef USED_TEST_PATTERN
	imx462->test_pattern = v4l2_ctrl_new_std_menu_items(handler,
				&imx462_ctrl_ops, V4L2_CID_TEST_PATTERN,
				ARRAY_SIZE(imx462_test_pattern_menu) - 1,
				0, 0, imx462_test_pattern_menu);
#endif
	imx462->hflip = v4l2_ctrl_new_std(handler, &imx462_ctrl_ops,
				V4L2_CID_HFLIP, 0, 1, 1, 0);

	imx462->vflip = v4l2_ctrl_new_std(handler, &imx462_ctrl_ops,
				V4L2_CID_VFLIP, 0, 1, 1, 0);
	imx462->flip = 0;
	if (handler->error) {
		ret = handler->error;
		dev_err(&imx462->client->dev,
			"Failed to init controls(%d)\n", ret);
		goto err_free_handler;
	}

	imx462->subdev.ctrl_handler = handler;
	imx462->has_init_exp = false;

	return 0;

err_free_handler:
	v4l2_ctrl_handler_free(handler);

	return ret;
}

static int imx462_check_sensor_id(struct imx462 *imx462,
				  struct i2c_client *client)
{
	struct device *dev = &imx462->client->dev;
	u32 id = 0;
	int ret = 0;
	int i;

	/* 0xb2 or 0xf4, with retries (spec "Summary of changes") */
	for (i = 0; i < IMX462_CHIP_ID_TRIES; i++) {
		if (i)
			usleep_range(1000, 2000);
		id = 0;
		ret = imx462_read_reg(client, IMX462_REG_CHIP_ID,
				      IMX462_REG_VALUE_08BIT, &id);
		if (!ret && imx462_chip_id_ok(id))
			return 0;
	}
	dev_err(dev, "Unexpected sensor id(%06x), ret(%d)\n", id, ret);
	return -EINVAL;
}

/*
 * One id line's level: requested as an input, read and released, retrying
 * while it is busy (spec "Device-tree binding"). Returns 0/1 or an error.
 */
static int imx462_read_id_gpio(struct device *dev, const char *con_id)
{
	struct gpio_desc *gpio;
	int i, val;

	for (i = 0; i < IMX462_ID_GPIO_TRIES; i++) {
		gpio = gpiod_get(dev, con_id, GPIOD_IN);
		if (!IS_ERR(gpio))
			break;
		if (PTR_ERR(gpio) != -EBUSY)
			return PTR_ERR(gpio);
		msleep(IMX462_ID_GPIO_WAIT_MS);
	}
	if (IS_ERR(gpio))
		return PTR_ERR(gpio);
	val = gpiod_get_value_cansleep(gpio);
	gpiod_put(gpio);
	return val;
}

/* The module HWID, 2 x id0 + id1, must be 3 (spec "Device-tree binding"). */
static int imx462_check_hwid(struct device *dev)
{
	int id0, id1;
	u32 hwid;

	id0 = imx462_read_id_gpio(dev, "id0");
	if (id0 < 0) {
		dev_err(dev, "Failed to read id0-gpios (%d)\n", id0);
		return id0;
	}
	id1 = imx462_read_id_gpio(dev, "id1");
	if (id1 < 0) {
		dev_err(dev, "Failed to read id1-gpios (%d)\n", id1);
		return id1;
	}
	hwid = imx462_hwid(id0, id1);
	if (hwid != IMX462_HWID_REQUIRED) {
		dev_err(dev, "Module HWID error! (%u)\n", hwid);
		return -ENODEV;
	}
	return 0;
}

/*
 * XHS PWM at probe (spec "Streaming"): period max(f1h_ns, the DT period),
 * duty 100 ns, the DT polarity; enabled and disabled once to check it.
 */
static int imx462_init_pwm(struct imx462 *imx462)
{
	struct device *dev = &imx462->client->dev;
	struct pwm_state state;
	u32 f1h_ns = imx462_f1h_ns(lvds_supported_modes[0].vts_def);
	int ret;

	pwm_init_state(imx462->pwm, &state);
	state.period = imx462_pwm_period_ns(f1h_ns, state.period);
	state.duty_cycle = IMX462_XHS_DUTY_NS;
	state.enabled = true;
	ret = pwm_apply_state(imx462->pwm, &state);
	if (!ret) {
		state.enabled = false;
		ret = pwm_apply_state(imx462->pwm, &state);
	}
	if (ret)
		dev_err(dev, "Failed to set up the XHS pwm (%d)\n", ret);
	return ret;
}

static int imx462_configure_regulators(struct imx462 *imx462)
{
	struct device *dev = &imx462->client->dev;
	struct regulator *reg;
	unsigned int i;

	for (i = 0; i < IMX462_NUM_SUPPLIES; i++) {
		imx462->supplies[i].supply = imx462_supply_names[i];
		reg = devm_regulator_get_optional(dev, imx462_supply_names[i]);
		if (IS_ERR(reg)) {
			if (PTR_ERR(reg) != -ENODEV)
				return PTR_ERR(reg);
			dev_dbg(dev, "no %s supply\n", imx462_supply_names[i]);
			reg = NULL;
		}
		imx462->supplies[i].consumer = reg;
	}
	return 0;
}

static int imx462_probe(struct i2c_client *client,
			 const struct i2c_device_id *id)
{
	struct device *dev = &client->dev;
	struct device_node *node = dev->of_node;
	struct imx462 *imx462;
	struct v4l2_subdev *sd;
	char facing[2];
	int ret;
	int i;
	struct device_node *endpoint;

	dev_info(dev, "driver version: %02x.%02x.%02x (open seestar-os build)\n",
		DRIVER_VERSION >> 16,
		(DRIVER_VERSION & 0xff00) >> 8,
		DRIVER_VERSION & 0x00ff);

	imx462 = devm_kzalloc(dev, sizeof(*imx462), GFP_KERNEL);
	if (!imx462)
		return -ENOMEM;

	ret = of_property_read_u32(node, RKMODULE_CAMERA_MODULE_INDEX,
				   &imx462->module_index);
	ret |= of_property_read_string(node, RKMODULE_CAMERA_MODULE_FACING,
				       &imx462->module_facing);
	ret |= of_property_read_string(node, RKMODULE_CAMERA_MODULE_NAME,
				       &imx462->module_name);
	ret |= of_property_read_string(node, RKMODULE_CAMERA_LENS_NAME,
				       &imx462->len_name);
	if (ret) {
		dev_err(dev, "could not get module information!\n");
		return -EINVAL;
	}
	endpoint = of_graph_get_next_endpoint(dev->of_node, NULL);
	if (!endpoint) {
		dev_err(dev, "Failed to get endpoint\n");
		return -EINVAL;
	}

	ret = v4l2_fwnode_endpoint_parse(of_fwnode_handle(endpoint),
		&imx462->bus_cfg);
	if (ret)
		dev_warn(dev, "could not get bus config!\n");
	/* LVDS only (spec "Summary of changes"); the S50 DT has bus-type 3. */
	if (imx462->bus_cfg.bus_type != 3)
		dev_warn(dev, "endpoint bus-type %d, using LVDS\n",
			 imx462->bus_cfg.bus_type);
	BUILD_BUG_ON(ARRAY_SIZE(lvds_supported_modes) != IMX462_NUM_MODES);
	memcpy(imx462->modes, lvds_supported_modes, sizeof(imx462->modes));
	for (i = 0; i < IMX462_NUM_MODES; i++)
		imx462->modes[i].crop_reg_list = imx462->crop_regs;
	imx462->support_modes = imx462->modes;
	imx462->support_modes_num = IMX462_NUM_MODES;
	imx462->client = client;
	imx462->cur_mode = &imx462->support_modes[0];
	imx462->blklevel = IMX462_BLKLEVEL_DEFAULT;
	{
		/* the full window until a crop is set (spec "Window crop") */
		struct imx462_rect full = {
			.left = 0, .top = 0,
			.width = IMX462_CROP_MAX_WIDTH,
			.height = IMX462_CROP_MAX_HEIGHT,
		};

		imx462_apply_crop(imx462, &full);
	}

	imx462->reset_gpio = devm_gpiod_get(dev, "reset", GPIOD_OUT_LOW);
	if (IS_ERR(imx462->reset_gpio))
		dev_warn(dev, "Failed to get reset-gpios\n");

	imx462->pwdn_gpio = devm_gpiod_get(dev, "pwdn", GPIOD_OUT_LOW);
	if (IS_ERR(imx462->pwdn_gpio))
		dev_warn(dev, "Failed to get pwdn-gpios\n");

	imx462->power_gpio = devm_gpiod_get(dev, "power", GPIOD_OUT_HIGH);
	if (IS_ERR(imx462->power_gpio)) {
		dev_err(dev, "Failed to get power-gpios\n");
		return PTR_ERR(imx462->power_gpio);
	}

	imx462->master_gpio = devm_gpiod_get_optional(dev, "master",
						      GPIOD_OUT_LOW);
	if (IS_ERR(imx462->master_gpio)) {
		dev_err(dev, "Failed to get master-gpios\n");
		return PTR_ERR(imx462->master_gpio);
	}

	imx462->xvs_gpio = devm_gpiod_get_optional(dev, "xvs", GPIOD_OUT_HIGH);
	if (IS_ERR(imx462->xvs_gpio)) {
		dev_err(dev, "Failed to get xvs-gpios\n");
		return PTR_ERR(imx462->xvs_gpio);
	}

	ret = imx462_check_hwid(dev);
	if (ret)
		return ret;

	imx462->pwm = devm_pwm_get(dev, NULL);
	if (IS_ERR(imx462->pwm)) {
		dev_err(dev, "Failed to get pwm\n");
		return PTR_ERR(imx462->pwm);
	}
	ret = imx462_init_pwm(imx462);
	if (ret)
		return ret;

	ret = imx462_configure_regulators(imx462);
	if (ret) {
		dev_err(dev, "Failed to get power regulators\n");
		return ret;
	}

	imx462->pinctrl = devm_pinctrl_get(dev);
	if (!IS_ERR(imx462->pinctrl)) {
		imx462->pins_default =
			pinctrl_lookup_state(imx462->pinctrl,
					     OF_CAMERA_PINCTRL_STATE_DEFAULT);
		if (IS_ERR(imx462->pins_default))
			dev_err(dev, "could not get default pinstate\n");

		imx462->pins_sleep =
			pinctrl_lookup_state(imx462->pinctrl,
					     OF_CAMERA_PINCTRL_STATE_SLEEP);
		if (IS_ERR(imx462->pins_sleep))
			dev_err(dev, "could not get sleep pinstate\n");
	}

	mutex_init(&imx462->mutex);
	hrtimer_init(&imx462->timer, CLOCK_MONOTONIC, HRTIMER_MODE_REL);
	imx462->timer.function = imx462_hrtimer;
	INIT_WORK(&imx462->xvs_work, imx462_xvs_work);

	sd = &imx462->subdev;
	v4l2_i2c_subdev_init(sd, client, &imx462_subdev_ops);
	ret = imx462_initialize_controls(imx462);
	if (ret)
		goto err_destroy_mutex;

	ret = __imx462_power_on(imx462);
	if (ret)
		goto err_free_handler;

	ret = imx462_check_sensor_id(imx462, client);
	if (ret)
		goto err_power_off;

#ifdef CONFIG_VIDEO_V4L2_SUBDEV_API
	dev_err(dev, "set the video v4l2 subdev api\n");
	sd->internal_ops = &imx462_internal_ops;
	sd->flags |= V4L2_SUBDEV_FL_HAS_DEVNODE |
		     V4L2_SUBDEV_FL_HAS_EVENTS;
#endif
#if defined(CONFIG_MEDIA_CONTROLLER)
	dev_err(dev, "set the media controller\n");
	imx462->pad.flags = MEDIA_PAD_FL_SOURCE;
	sd->entity.function = MEDIA_ENT_F_CAM_SENSOR;
	ret = media_entity_pads_init(&sd->entity, 1, &imx462->pad);
	if (ret < 0)
		goto err_power_off;
#endif

	memset(facing, 0, sizeof(facing));
	if (strcmp(imx462->module_facing, "back") == 0)
		facing[0] = 'b';
	else
		facing[0] = 'f';

	snprintf(sd->name, sizeof(sd->name), "m%02d_%s_%s %s",
		 imx462->module_index, facing,
		 IMX462_NAME, dev_name(sd->dev));
	ret = v4l2_async_register_subdev_sensor_common(sd);
	if (ret) {
		dev_err(dev, "v4l2 async register subdev failed\n");
		goto err_clean_entity;
	}

	pm_runtime_set_active(dev);
	pm_runtime_enable(dev);
	pm_runtime_idle(dev);
	g_isHCG = false;
#ifdef USED_SYS_DEBUG
	add_sysfs_interfaces(dev);
#endif
	dev_err(dev, "v4l2 async register subdev success\n");
	return 0;

err_clean_entity:
#if defined(CONFIG_MEDIA_CONTROLLER)
	media_entity_cleanup(&sd->entity);
#endif
err_power_off:
	__imx462_power_off(imx462);
err_free_handler:
	v4l2_ctrl_handler_free(&imx462->ctrl_handler);
err_destroy_mutex:
	mutex_destroy(&imx462->mutex);

	return ret;
}

static int imx462_remove(struct i2c_client *client)
{
	struct v4l2_subdev *sd = i2c_get_clientdata(client);
	struct imx462 *imx462 = to_imx462(sd);

#ifdef USED_SYS_DEBUG
	remove_sysfs_interfaces(&client->dev);
#endif
	v4l2_async_unregister_subdev(sd);
	/* a slave-mode stream may still be pacing XVS and XHS */
	hrtimer_cancel(&imx462->timer);
	cancel_work_sync(&imx462->xvs_work);
	imx462_xhs_enable(imx462, false);
#if defined(CONFIG_MEDIA_CONTROLLER)
	media_entity_cleanup(&sd->entity);
#endif
	v4l2_ctrl_handler_free(&imx462->ctrl_handler);
	mutex_destroy(&imx462->mutex);

	pm_runtime_disable(&client->dev);
	if (!pm_runtime_status_suspended(&client->dev))
		__imx462_power_off(imx462);
	pm_runtime_set_suspended(&client->dev);

	return 0;
}

#if IS_ENABLED(CONFIG_OF)
static const struct of_device_id imx462_of_match[] = {
	{ .compatible = "sony,imx462" },
	{},
};
MODULE_DEVICE_TABLE(of, imx462_of_match);
#endif

static const struct i2c_device_id imx462_match_id[] = {
	{ "sony,imx462", 0 },
	{ },
};

static struct i2c_driver imx462_i2c_driver = {
	.driver = {
		.name = IMX462_NAME,
		.pm = &imx462_pm_ops,
		.of_match_table = of_match_ptr(imx462_of_match),
	},
	.probe		= &imx462_probe,
	.remove		= &imx462_remove,
	.id_table	= imx462_match_id,
};

static int __init sensor_mod_init(void)
{
	return i2c_add_driver(&imx462_i2c_driver);
}

static void __exit sensor_mod_exit(void)
{
	i2c_del_driver(&imx462_i2c_driver);
}

device_initcall_sync(sensor_mod_init);
module_exit(sensor_mod_exit);

MODULE_DESCRIPTION("Sony imx462 sensor driver");
MODULE_LICENSE("GPL v2");
