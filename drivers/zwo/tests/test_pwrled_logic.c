// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for pwrled_logic.h.
 * Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 98194cd.
 */
#include <string.h>

#include "check.h"
#include "../pwrled_gpio/pwrled_logic.h"

static void test_parse(void)
{
	int c;

	CHECK(pwrled_parse("0", 1, &c) == 0 && c == 0);
	CHECK(pwrled_parse("12", 2, &c) == 0 && c == 12);
	CHECK(pwrled_parse("13", 2, &c) == -EFAULT);
	CHECK(pwrled_parse("1\n", 2, &c) == -EFAULT);
	CHECK(pwrled_parse("", 0, &c) == -EFAULT);
	CHECK(pwrled_parse("012", 3, &c) == -EFAULT);	/* exact string compare */
	CHECK(pwrled_parse("123456789012345678901", 21, &c) == -EFAULT);
}

/* Every valid command, and strings at and past each boundary. */
static void test_parse_breadth(void)
{
	static const char *const bad[] = {
		"13", "99", "00", "01", "09", "-1", "+1", " 1", "1 ", "a", "1a",
		"\n", "x",
	};
	char s[3];
	int c, i;

	for (i = 0; i <= 12; i++) {
		snprintf(s, sizeof(s), "%d", i);
		c = -1;
		CHECK(pwrled_parse(s, strlen(s), &c) == 0 && c == i);
	}
	for (i = 0; i < (int)(sizeof(bad) / sizeof(bad[0])); i++)
		CHECK(pwrled_parse(bad[i], strlen(bad[i]), &c) == -EFAULT);
	/* 20 bytes (the stock limit) and 21: both invalid, not valid commands. */
	CHECK(pwrled_parse("12345678901234567890", 20, &c) == -EFAULT);
	CHECK(pwrled_parse("123456789012345678901", 21, &c) == -EFAULT);
	/* Only LEN bytes are parsed: "12" with len 1 is "1". */
	CHECK(pwrled_parse("12", 1, &c) == 0 && c == 1);
}

/*
 * Embedded NUL: the whole payload must match, so "1\0" (2 bytes) and "\0"
 * are rejected rather than read as the C string "1" or "". Parity with
 * stock is unspecified (open-drivers.md, Differences).
 */
static void test_parse_embedded_nul(void)
{
	int c = -1;

	CHECK(pwrled_parse("1\0", 2, &c) == -EFAULT && c == -1);
	CHECK(pwrled_parse("\0", 1, &c) == -EFAULT);
	CHECK(pwrled_parse("\0" "1", 2, &c) == -EFAULT);
	CHECK(pwrled_parse("1\0" "2", 3, &c) == -EFAULT);
}

/* All 13 commands: lines and pattern (spec "write" table). */
static void test_decode_all(void)
{
	static const struct { u32 mask; enum pwrled_pattern pat; } want[13] = {
		{ 0, PWRLED_OFF },
		{ 1, PWRLED_STEADY }, { 2, PWRLED_STEADY }, { 3, PWRLED_STEADY },
		{ 1, PWRLED_BLINK }, { 2, PWRLED_BLINK }, { 3, PWRLED_BLINK },
		{ 1, PWRLED_BREATHE }, { 2, PWRLED_BREATHE }, { 3, PWRLED_BREATHE },
		{ 4, PWRLED_STEADY }, { 4, PWRLED_BLINK }, { 4, PWRLED_BREATHE },
	};
	u32 m;
	enum pwrled_pattern p;
	int i;

	for (i = 0; i <= 12; i++) {
		pwrled_decode(i, &m, &p);
		CHECK(m == want[i].mask && p == want[i].pat);
	}
	pwrled_decode(13, &m, &p);
	CHECK(m == 0 && p == PWRLED_OFF);
	pwrled_decode(-1, &m, &p);
	CHECK(m == 0 && p == PWRLED_OFF);
}

/* main's exit status: any failure count, even 256, must exit non-zero. */
static void test_check_exit(void)
{
	int saved = check_failures, many, none;

	check_failures = 256;		/* would wrap to exit status 0 */
	many = check_exit();
	check_failures = 0;
	none = check_exit();
	check_failures = saved;
	CHECK(many == 1 && none == 0);
}

static void test_decode(void)
{
	u32 m;
	enum pwrled_pattern p;

	pwrled_decode(0, &m, &p);  CHECK(m == 0 && p == PWRLED_OFF);
	pwrled_decode(3, &m, &p);  CHECK(m == 3 && p == PWRLED_STEADY);
	pwrled_decode(5, &m, &p);  CHECK(m == 2 && p == PWRLED_BLINK);
	pwrled_decode(7, &m, &p);  CHECK(m == 1 && p == PWRLED_BREATHE);
	pwrled_decode(10, &m, &p); CHECK(m == 4 && p == PWRLED_STEADY);
	pwrled_decode(12, &m, &p); CHECK(m == 4 && p == PWRLED_BREATHE);
}

static void test_breathe(void)
{
	struct pwrled_breathe b;
	int i;
	u32 peak = 0;

	pwrled_breathe_init(&b);
	CHECK(b.on_ns == 0);
	for (i = 0; i < 25; i++)
		pwrled_breathe_period(&b);
	CHECK(b.on_ns == 10000);
	for (i = 25; i < 2500; i++) {
		pwrled_breathe_period(&b);
		if (b.on_ns > peak)
			peak = b.on_ns;
	}
	CHECK(peak == 1000000);
	for (i = 2500; i < 5000; i++)
		pwrled_breathe_period(&b);
	CHECK(b.on_ns == 0);		/* one full breath is about 5 s */
}

int main(void)
{
	test_parse();
	test_parse_breadth();
	test_parse_embedded_nul();
	test_decode();
	test_decode_all();
	test_check_exit();
	test_breathe();
	printf("test_pwrled_logic: %d failures\n", check_failures);
	return check_exit();
}
