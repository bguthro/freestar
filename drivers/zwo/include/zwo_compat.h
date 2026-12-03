// SPDX-License-Identifier: GPL-2.0
/*
 * Types and errno shared by the open ZWO driver logic headers, so the
 * same headers build in the kernel and in host tests.
 * Written for docs/specs/drivers/ (pwrled_gpio.md, eaf.md, pwm_gpio.md),
 * seestar-os commit 98194cd.
 */
#ifndef ZWO_COMPAT_H
#define ZWO_COMPAT_H

#ifdef __KERNEL__
#include <linux/types.h>
#include <linux/errno.h>
#else
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <errno.h>
typedef uint32_t u32;
typedef uint64_t u64;
#endif

#endif /* ZWO_COMPAT_H */
