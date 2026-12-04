// SPDX-License-Identifier: GPL-2.0
/*
 * Minimal host test helper for the open ZWO driver logic headers.
 * Written for docs/specs/drivers/ (pwrled_gpio.md, eaf.md, pwm_gpio.md),
 * seestar-os commit 98194cd.
 */
#ifndef ZWO_TESTS_CHECK_H
#define ZWO_TESTS_CHECK_H

#include <stdio.h>

static int check_failures;

#define CHECK(cond)                                                     \
	do {                                                            \
		if (!(cond)) {                                          \
			check_failures++;                               \
			fprintf(stderr, "%s:%d: CHECK failed: %s\n",    \
				__FILE__, __LINE__, #cond);             \
		}                                                       \
	} while (0)

/*
 * main's exit status: 1 if any CHECK failed, else 0. Returning the count
 * itself would wrap: 256 failures would exit 0 and pass make.
 */
static inline int check_exit(void)
{
	return check_failures ? 1 : 0;
}

#endif /* ZWO_TESTS_CHECK_H */
