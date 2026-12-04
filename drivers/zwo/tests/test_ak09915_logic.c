// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for ak09915_logic.h.
 * Written from docs/specs/drivers/ak09915.md ("Probe", "Registers used",
 * "IIO interface"), seestar-os commit e33e2ea, and the plan
 * docs/superpowers/plans/2026-12-04-open-ak09915.md.
 */
#include <string.h>

#include "check.h"
#include "../ak09915/ak09915_logic.h"

/* Spec "Probe" step 2: exactly WIA1 0x48 and WIA2 0x0e. */
static void test_wia(void)
{
	CHECK(AK09915_WIA1 == 0x48);
	CHECK(AK09915_WIA2 == 0x0e);
	CHECK(ak09915_wia_ok(0x48, 0x0e));
	CHECK(!ak09915_wia_ok(0x48, 0x10));	/* AK09915C datasheet value */
	CHECK(!ak09915_wia_ok(0x0e, 0x48));	/* swapped */
	CHECK(!ak09915_wia_ok(0x48, 0x00));
	CHECK(!ak09915_wia_ok(0x00, 0x0e));
	CHECK(!ak09915_wia_ok(0x49, 0x0e));
	CHECK(!ak09915_wia_ok(0x48, 0x0f));
	CHECK(!ak09915_wia_ok(0xff, 0xff));
}

/* Spec "Registers used". */
static void test_registers(void)
{
	CHECK(AK09915_REG_WIA1 == 0x00);
	CHECK(AK09915_REG_ST1 == 0x10);
	CHECK(AK09915_REG_HXL == 0x11);
	CHECK(AK09915_REG_ST2 == 0x18);
	CHECK(AK09915_REG_CNTL2 == 0x31);
	CHECK(AK09915_DATA_LEN == 8);		/* HXL..HZH, TMPS, ST2 */
	CHECK(AK09915_REG_HXL + AK09915_DATA_LEN - 1 == AK09915_REG_ST2);
	/* Channel address 0/1/2 -> the axis's low register. */
	CHECK(ak09915_axis_reg(0) == 0x11);
	CHECK(ak09915_axis_reg(1) == 0x13);
	CHECK(ak09915_axis_reg(2) == 0x15);
}

/* CNTL2: mode in bits 4:0, bit 6 (SDR) only with the low-noise flag. */
static void test_cntl2(void)
{
	CHECK(AK09915_MODE_POWERDOWN == 0x00);
	CHECK(AK09915_MODE_SINGLE == 0x01);
	CHECK(ak09915_cntl2(AK09915_MODE_POWERDOWN, false) == 0x00);
	CHECK(ak09915_cntl2(AK09915_MODE_SINGLE, false) == 0x01);
	CHECK(ak09915_cntl2(AK09915_MODE_SINGLE, true) == 0x41);
	CHECK(ak09915_cntl2(AK09915_MODE_POWERDOWN, true) == 0x40);
	/* Bit 7 (FIFO) and bit 5 are never set; the mode is 5 bits. */
	CHECK(ak09915_cntl2(0xff, false) == 0x1f);
	CHECK(ak09915_cntl2(0xff, true) == 0x5f);
}

/* ST1 bit 0 DRDY, ST2 bit 3 HOFL; other bits ignored. */
static void test_status_bits(void)
{
	CHECK(!ak09915_drdy(0x00));
	CHECK(ak09915_drdy(0x01));
	CHECK(!ak09915_drdy(0xfe));
	CHECK(ak09915_drdy(0xff));
	CHECK(!ak09915_overflow(0x00));
	CHECK(ak09915_overflow(0x08));
	CHECK(!ak09915_overflow(0xf7));
	CHECK(ak09915_overflow(0xff));
}

/* read_raw: SMBus word (low byte first), sign-extended, clamped ±32752. */
static void test_raw_value(void)
{
	CHECK(AK09915_RAW_MAX == 32752);
	CHECK(ak09915_raw_value(0x0000) == 0);
	CHECK(ak09915_raw_value(0x0001) == 1);
	CHECK(ak09915_raw_value(0x1234) == 0x1234);
	CHECK(ak09915_raw_value(0xffff) == -1);
	CHECK(ak09915_raw_value(0x8010) == -32752);
	CHECK(ak09915_raw_value(0x7ff0) == 32752);
	CHECK(ak09915_raw_value(0x7ff1) == 32752);	/* clamped */
	CHECK(ak09915_raw_value(0x7fff) == 32752);
	CHECK(ak09915_raw_value(0x800f) == -32752);	/* clamped */
	CHECK(ak09915_raw_value(0x8000) == -32752);
	CHECK(ak09915_raw_value(0xfc18) == -1000);
	CHECK(AK09915_RAW_POLLS == 10);
	CHECK(AK09915_RAW_POLL_MS == 5);
}

/* SCALE is IIO_VAL_INT_PLUS_MICRO 0 / 1500, printed "0.001500". */
static void test_scale(void)
{
	char s[32];

	CHECK(AK09915_SCALE_INT == 0);
	CHECK(AK09915_SCALE_MICRO == 1500);
	/* The IIO core's INT_PLUS_MICRO format for a non-negative value. */
	snprintf(s, sizeof(s), "%d.%06u", AK09915_SCALE_INT,
		 (unsigned)AK09915_SCALE_MICRO);
	CHECK(strcmp(s, "0.001500") == 0);
}

/* sampling_frequency: 1..100 Hz, period 1e9 / f ns truncated, default 5. */
static void test_freq(void)
{
	u32 hz;

	CHECK(AK09915_FREQ_MIN == 1);
	CHECK(AK09915_FREQ_MAX == 100);
	CHECK(AK09915_DEFAULT_PERIOD_NS == 200000000);
	CHECK(ak09915_freq(AK09915_DEFAULT_PERIOD_NS) == 5);
	CHECK(!ak09915_freq_valid(0));
	CHECK(ak09915_freq_valid(1));
	CHECK(ak09915_freq_valid(100));
	CHECK(!ak09915_freq_valid(101));
	CHECK(!ak09915_freq_valid(0xffffffffu));
	CHECK(ak09915_period_ns(1) == 1000000000u);
	CHECK(ak09915_period_ns(3) == 333333333u);	/* truncated */
	CHECK(ak09915_period_ns(7) == 142857142u);
	CHECK(ak09915_period_ns(5) == 200000000u);
	CHECK(ak09915_period_ns(100) == 10000000u);
	for (hz = 1; hz <= 100; hz++) {
		CHECK(ak09915_period_ns(hz) == 1000000000u / hz);
		CHECK(ak09915_freq(ak09915_period_ns(hz)) == hz);
	}
	CHECK(ak09915_freq(0) == 0);			/* never divides by 0 */
}

/* A write: the parse result and value -> period, or -EINVAL. */
static void test_freq_parse(void)
{
	u32 p = 12345;

	CHECK(ak09915_freq_parse(0, 10, &p) == 0);
	CHECK(p == 100000000u);
	p = 12345;
	CHECK(ak09915_freq_parse(0, 0, &p) == -EINVAL);
	CHECK(p == 12345);				/* untouched */
	CHECK(ak09915_freq_parse(0, 101, &p) == -EINVAL);
	CHECK(ak09915_freq_parse(0, 1000, &p) == -EINVAL);
	CHECK(p == 12345);
	CHECK(ak09915_freq_parse(-EINVAL, 10, &p) == -EINVAL);	/* no parse */
	CHECK(ak09915_freq_parse(-ERANGE, 10, &p) == -EINVAL);	/* overflow */
	CHECK(p == 12345);
	CHECK(ak09915_freq_parse(0, 1, &p) == 0);
	CHECK(p == 1000000000u);
	CHECK(ak09915_freq_parse(0, 100, &p) == 0);
	CHECK(p == 10000000u);
}

/*
 * The 16-byte record: the 8 bytes read from 0x11 unchanged (no byte swap,
 * no clamp), then the top-half timestamp + 4.5 ms, s64 in CPU order.
 */
static void test_scan(void)
{
	static const u8 data[8] = {
		0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x17, 0x08,
	};
	u8 rec[16];
	s64 ts, want = 1234567890123LL + 4500000;

	CHECK(AK09915_SCAN_LEN == 16);
	CHECK(AK09915_TS_OFFSET_NS == 4500000);
	CHECK(ak09915_scan_ts(0) == 4500000);
	CHECK(ak09915_scan_ts(1000000000LL) == 1004500000LL);
	memset(rec, 0x55, sizeof(rec));
	ak09915_scan_fill(rec, data, 1234567890123LL);
	CHECK(memcmp(rec, data, 8) == 0);
	CHECK(rec[0] == 0xa1 && rec[1] == 0xb2);	/* X: HXL, HXH */
	CHECK(rec[2] == 0xc3 && rec[3] == 0xd4);	/* Y */
	CHECK(rec[4] == 0xe5 && rec[5] == 0xf6);	/* Z */
	CHECK(rec[6] == 0x17);				/* TMPS */
	CHECK(rec[7] == 0x08);				/* ST2 */
	memcpy(&ts, rec + 8, sizeof(ts));
	CHECK(ts == want);
	/* Data at the clamp limits is pushed unclamped. */
	{
		static const u8 hi[8] = { 0xff, 0x7f, 0x00, 0x80, 0xf1, 0x7f,
					  0, 0 };

		ak09915_scan_fill(rec, hi, 0);
		CHECK(memcmp(rec, hi, 8) == 0);
	}
}

/* debug_reg_dump: 14 registers, in this order, one "%#2x: %#2x\n" each. */
static void test_dump(void)
{
	static const u8 want[14] = {
		0x00, 0x01, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17,
		0x18, 0x30, 0x31, 0x32,
	};

	CHECK(AK09915_NUM_DUMP_REGS == 14);
	CHECK(memcmp(ak09915_dump_regs, want, sizeof(want)) == 0);
	/*
	 * Only the format string is checked: the kernel's vsprintf prints 0
	 * as "0x0" under %#x, glibc as "0", so host output proves nothing.
	 */
	CHECK(strcmp(AK09915_DUMP_FMT, "%#2x: %#2x\n") == 0);
}

int main(void)
{
	test_wia();
	test_registers();
	test_cntl2();
	test_status_bits();
	test_raw_value();
	test_scale();
	test_freq();
	test_freq_parse();
	test_scan();
	test_dump();
	printf("test_ak09915_logic: %d failures\n", check_failures);
	return check_exit();
}
