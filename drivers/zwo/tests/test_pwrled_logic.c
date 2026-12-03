// SPDX-License-Identifier: GPL-2.0
/*
 * Host tests for pwrled_logic.h.
 * Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 98194cd.
 */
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
	test_decode();
	test_breathe();
	printf("test_pwrled_logic: %d failures\n", check_failures);
	return check_failures;
}
