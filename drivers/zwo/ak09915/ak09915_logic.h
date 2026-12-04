// SPDX-License-Identifier: GPL-2.0
/*
 * ak09915: register map, chip-ID check, mode byte, raw-value decoding,
 * sampling-frequency arithmetic and the buffered record, kept free of kernel
 * calls so they can be tested on the host. u32 arithmetic only (no 64-bit
 * division, which a 32-bit ARM module can't link without a helper): the
 * period is at most 10^9 ns (1 Hz).
 *
 * Written from docs/specs/drivers/ak09915.md ("Probe", "Registers used",
 * "IIO interface"), seestar-os commit e33e2ea, and the plan
 * docs/superpowers/plans/2026-12-04-open-ak09915.md. Clean room: no ZWO code.
 */
#ifndef AK09915_LOGIC_H
#define AK09915_LOGIC_H

#include "zwo_compat.h"
#ifdef __KERNEL__
#include <linux/string.h>
#else
#include <string.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef int16_t s16;
typedef int64_t s64;
#endif

/* Registers (spec "Registers used"). */
#define AK09915_REG_WIA1	0x00	/* WIA1, WIA2 read as one 2-byte block */
#define AK09915_REG_ST1		0x10
#define AK09915_REG_HXL		0x11	/* HXL HXH HYL HYH HZL HZH TMPS ST2 */
#define AK09915_REG_ST2		0x18
#define AK09915_REG_CNTL2	0x31

/* The chip ID the driver requires (spec "Probe" step 2). */
#define AK09915_WIA1		0x48
#define AK09915_WIA2		0x0e

/* CNTL2 (spec "Registers used"): mode in bits 4:0, SDR is bit 6. */
#define AK09915_MODE_POWERDOWN	0x00
#define AK09915_MODE_SINGLE	0x01
#define AK09915_CNTL2_MODE_MASK	0x1f
#define AK09915_CNTL2_SDR	0x40

#define AK09915_ST1_DRDY	0x01
#define AK09915_ST2_HOFL	0x08

/* read_raw: clamp, and the DRDY poll (10 x 5 ms, sleep before each). */
#define AK09915_RAW_MAX		32752
#define AK09915_RAW_POLLS	10
#define AK09915_RAW_POLL_MS	5

/* SCALE: IIO_VAL_INT_PLUS_MICRO 0 / 1500 (0.15 uT/LSB in gauss). */
#define AK09915_SCALE_INT	0
#define AK09915_SCALE_MICRO	1500

/* sampling_frequency: 1..100 Hz; 200 ms (5 Hz) after probe. */
#define AK09915_FREQ_MIN	1
#define AK09915_FREQ_MAX	100
#define AK09915_DEFAULT_PERIOD_NS 200000000u
#define AK09915_NS_PER_S	1000000000u

/* Buffered sample: an 8-byte block from HXL, a 16-byte record. */
#define AK09915_DATA_LEN	8
#define AK09915_SCAN_LEN	16
#define AK09915_TS_OFFSET_NS	4500000

/* debug_reg_dump: these registers, in order, one line each. */
#define AK09915_NUM_DUMP_REGS	14
#define AK09915_DUMP_FMT	"%#2x: %#2x\n"
static const u8 ak09915_dump_regs[AK09915_NUM_DUMP_REGS] = {
	0x00, 0x01, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
	0x30, 0x31, 0x32,
};

static inline bool ak09915_wia_ok(u8 wia1, u8 wia2)
{
	return wia1 == AK09915_WIA1 && wia2 == AK09915_WIA2;
}

/* The CNTL2 byte for a mode; SDR is OR'ed in for low-noise drive. */
static inline u8 ak09915_cntl2(u8 mode, bool low_noise)
{
	return (mode & AK09915_CNTL2_MODE_MASK) |
	       (low_noise ? AK09915_CNTL2_SDR : 0);
}

/* A magnetometer channel's address (0/1/2 = X/Y/Z) -> its low register. */
static inline u8 ak09915_axis_reg(u32 address)
{
	return (u8)(AK09915_REG_HXL + 2 * address);
}

/* An SMBus word (low byte first), sign-extended and clamped to +-32752. */
static inline int ak09915_raw_value(u16 word)
{
	int v = (s16)word;

	if (v > AK09915_RAW_MAX)
		return AK09915_RAW_MAX;
	if (v < -AK09915_RAW_MAX)
		return -AK09915_RAW_MAX;
	return v;
}

static inline bool ak09915_drdy(u8 st1)
{
	return st1 & AK09915_ST1_DRDY;
}

static inline bool ak09915_overflow(u8 st2)
{
	return st2 & AK09915_ST2_HOFL;
}

static inline bool ak09915_freq_valid(u32 hz)
{
	return hz >= AK09915_FREQ_MIN && hz <= AK09915_FREQ_MAX;
}

/* The hrtimer period for a rate: 10^9 / hz ns, truncated; 0 for 0. */
static inline u32 ak09915_period_ns(u32 hz)
{
	return hz ? AK09915_NS_PER_S / hz : 0;
}

/* What sampling_frequency reads: 10^9 / period; 0 for a 0 period. */
static inline u32 ak09915_freq(u32 period_ns)
{
	return period_ns ? AK09915_NS_PER_S / period_ns : 0;
}

/*
 * A sampling_frequency write. parse_ret is the base-10 parse's result
 * (kstrtouint); any parse error or a rate outside 1..100 gives -EINVAL and
 * leaves *period_ns alone. Otherwise *period_ns is the new period, 0 back.
 */
static inline int ak09915_freq_parse(int parse_ret, u32 hz, u32 *period_ns)
{
	if (parse_ret || !ak09915_freq_valid(hz))
		return -EINVAL;
	*period_ns = ak09915_period_ns(hz);
	return 0;
}

/* The timestamp pushed with a sample: the top half's time + 4.5 ms. */
static inline s64 ak09915_scan_ts(s64 ts)
{
	return ts + AK09915_TS_OFFSET_NS;
}

/*
 * The 16-byte record: bytes 0-7 the 8 bytes read from HXL exactly as read
 * (register order, no byte swap, no clamp), bytes 8-15 the timestamp plus
 * the offset, s64 in CPU order. data may alias rec (the driver reads the
 * block straight into the record).
 */
static inline void ak09915_scan_fill(u8 *rec, const u8 *data, s64 ts)
{
	s64 t = ak09915_scan_ts(ts);

	if (rec != data)
		memmove(rec, data, AK09915_DATA_LEN);
	memcpy(rec + AK09915_DATA_LEN, &t, sizeof(t));
}

#endif /* AK09915_LOGIC_H */
