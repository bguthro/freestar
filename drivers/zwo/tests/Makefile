# SPDX-License-Identifier: GPL-2.0
#
# Host tests for the open ZWO driver logic headers.
# Written for docs/specs/drivers/ (pwrled_gpio.md, eaf.md, pwm_gpio.md),
# seestar-os commit 98194cd; zwo-beeper.md, commit 24e6237;
# imx462-zwo-delta.md, commit 437b979; video_rkcif-zwo-delta.md, commit
# de7ced1; ak09915.md, commit e33e2ea.
#
# Every test_*.c here is built and run; a non-zero exit fails make.

# CC is make's built-in variable (default cc); override with make CC=clang.
CFLAGS  := -std=c99 -Wall -Wextra -Werror -I../include
TESTS   := $(patsubst %.c,%,$(wildcard test_*.c))
HEADERS := check.h $(wildcard ../include/*.h ../*/*_logic.h)

.PHONY: all clean
all: $(TESTS)
	@for t in $(TESTS); do ./$$t || exit 1; done

$(TESTS): %: %.c $(HEADERS)
	$(CC) $(CFLAGS) -o $@ $<

clean:
	rm -f $(TESTS)
