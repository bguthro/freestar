// SPDX-License-Identifier: GPL-2.0
/*
 * pwrled_gpio: open replacement for ZWO's power-button LED driver.
 *
 * Three LED lines (DT "gpios", index 0/1/2 = groups A/B/C) in one of four
 * colour groups and one of three patterns (steady, blink, breathe), chosen
 * by writing a decimal command to /dev/pwrled-misc. Raw line levels only:
 * raw high = on on all three lines, whatever the DT's active-low flags.
 *
 * Written from docs/specs/drivers/pwrled_gpio.md, seestar-os commit 460123a.
 * Clean room: no ZWO code.
 */
#include <linux/err.h>
#include <linux/fs.h>
#include <linux/gpio/consumer.h>
#include <linux/hrtimer.h>
#include <linux/kernel.h>
#include <linux/ktime.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/mod_devicetable.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/slab.h>
#include <linux/spinlock.h>
#include <linux/uaccess.h>

#include "pwrled_logic.h"

#define PWRLED_NLINES	3

struct pwrled {
	struct gpio_desc *gpio[PWRLED_NLINES];
	struct miscdevice misc;
	struct hrtimer timer;
	struct mutex wlock;	/* serialises write and remove */
	spinlock_t lock;	/* state shared with the timer callback */
	int mode;		/* reported by read */
	u32 mask;		/* lines of the current group */
	enum pwrled_pattern pat;
	bool lit;		/* blink: lines on in the current phase */
	bool in_on;		/* breathe: in the on-phase of a period */
	struct pwrled_breathe br;
};

/* Drive the lines in MASK raw high and the others raw low. */
static void pwrled_drive(struct pwrled *p, u32 mask)
{
	int i;

	for (i = 0; i < PWRLED_NLINES; i++)
		gpiod_set_raw_value(p->gpio[i], !!(mask & (1u << i)));
}

/* Hardirq context: blink and breathe. */
static enum hrtimer_restart pwrled_timer_fn(struct hrtimer *t)
{
	struct pwrled *p = container_of(t, struct pwrled, timer);
	unsigned long flags;
	u64 next;

	spin_lock_irqsave(&p->lock, flags);
	if (p->pat == PWRLED_BLINK) {
		p->lit = !p->lit;
		pwrled_drive(p, p->lit ? p->mask : 0);
		next = PWRLED_BLINK_NS;
	} else if (p->pat == PWRLED_BREATHE) {
		u32 on = p->br.on_ns;

		if (p->in_on) {
			/* End of the on-phase: off for the rest of the period. */
			pwrled_drive(p, 0);
			next = PWRLED_BREATHE_PERIOD_NS - on;
			p->in_on = false;
			pwrled_breathe_period(&p->br);
		} else if (on == 0 || on >= PWRLED_BREATHE_PERIOD_NS) {
			/* Ends of the ramp: one phase is zero length. */
			pwrled_drive(p, on ? p->mask : 0);
			next = PWRLED_BREATHE_PERIOD_NS;
			pwrled_breathe_period(&p->br);
		} else {
			pwrled_drive(p, p->mask);
			next = on;
			p->in_on = true;
		}
	} else {
		spin_unlock_irqrestore(&p->lock, flags);
		return HRTIMER_NORESTART;
	}
	spin_unlock_irqrestore(&p->lock, flags);

	hrtimer_forward_now(t, ns_to_ktime(next));
	return HRTIMER_RESTART;
}

static struct pwrled *pwrled_from_file(struct file *f)
{
	/* misc_open sets private_data to the miscdevice. */
	return container_of(f->private_data, struct pwrled, misc);
}

static ssize_t pwrled_write(struct file *f, const char __user *ubuf,
			    size_t len, loff_t *ppos)
{
	struct pwrled *p = pwrled_from_file(f);
	char kbuf[PWRLED_MAX_WRITE];
	unsigned long flags;
	enum pwrled_pattern pat;
	u32 mask;
	int cmd = 0, ret;

	mutex_lock(&p->wlock);
	/* Every write stops a running pattern first (not under p->lock). */
	hrtimer_cancel(&p->timer);

	if (len > PWRLED_MAX_WRITE || copy_from_user(kbuf, ubuf, len))
		ret = -EFAULT;
	else
		ret = pwrled_parse(kbuf, len, &cmd);

	spin_lock_irqsave(&p->lock, flags);
	if (ret) {
		/* Invalid: lines stay as they are, read reports 0. */
		p->mode = 0;
		p->pat = PWRLED_OFF;
		spin_unlock_irqrestore(&p->lock, flags);
		mutex_unlock(&p->wlock);
		return ret;
	}

	pwrled_decode(cmd, &mask, &pat);
	pwrled_drive(p, 0);		/* previous group off */
	p->mode = cmd;
	p->mask = mask;
	p->pat = pat;
	p->lit = false;
	p->in_on = false;
	pwrled_breathe_init(&p->br);
	if (pat == PWRLED_STEADY)
		pwrled_drive(p, mask);
	else if (pat == PWRLED_BLINK || pat == PWRLED_BREATHE)
		hrtimer_start(&p->timer, ns_to_ktime(PWRLED_FIRST_EDGE_NS),
			      HRTIMER_MODE_REL);
	spin_unlock_irqrestore(&p->lock, flags);

	mutex_unlock(&p->wlock);
	return len;
}

/*
 * The current command as decimal text, without a newline. Unlike the stock
 * driver (which fills the buffer but returns 0) this returns the length, as
 * the spec recommends, and honours the file position so `cat` terminates.
 * So each open fd gets one read; a consumer reopens to read again (kept).
 */
static ssize_t pwrled_read(struct file *f, char __user *ubuf, size_t len,
			   loff_t *ppos)
{
	struct pwrled *p = pwrled_from_file(f);
	char text[PWRLED_MAX_WRITE + 1];
	unsigned long flags;
	int mode, n;

	spin_lock_irqsave(&p->lock, flags);
	mode = p->mode;
	spin_unlock_irqrestore(&p->lock, flags);

	n = scnprintf(text, sizeof(text), "%d", mode);
	return simple_read_from_buffer(ubuf, len, ppos, text, n);
}

static const struct file_operations pwrled_fops = {
	.owner	= THIS_MODULE,
	.read	= pwrled_read,
	.write	= pwrled_write,
	.llseek	= noop_llseek,
};

static int pwrled_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	unsigned long flags;
	struct pwrled *p;
	int i, ret, mode = 0;

	p = devm_kzalloc(dev, sizeof(*p), GFP_KERNEL);
	if (!p)
		return -ENOMEM;

	mutex_init(&p->wlock);
	spin_lock_init(&p->lock);
	hrtimer_init(&p->timer, CLOCK_MONOTONIC, HRTIMER_MODE_REL);
	p->timer.function = pwrled_timer_fn;
	p->pat = PWRLED_OFF;
	platform_set_drvdata(pdev, p);

	/*
	 * As in the stock driver, the misc device is registered before the
	 * DT checks. Unlike stock, it is removed again if they fail, so no
	 * node is left pointing at freed state.
	 */
	p->misc.minor = MISC_DYNAMIC_MINOR;
	p->misc.name = "pwrled-misc";
	p->misc.fops = &pwrled_fops;
	p->misc.mode = 0666;
	p->misc.parent = dev;
	ret = misc_register(&p->misc);
	if (ret)
		return ret;

	if (gpiod_count(dev, NULL) < PWRLED_NLINES) {
		dev_err(dev, "need %d lines in \"gpios\"\n", PWRLED_NLINES);
		ret = -EINVAL;
		goto err;
	}
	/*
	 * Each line starts at its asserted level, as in the stock driver
	 * (GPIOD_OUT_HIGH is logical, so an active-low line starts raw low;
	 * on the S50: 85 and 86 high, 87 low). From then on only raw levels.
	 */
	for (i = 0; i < PWRLED_NLINES; i++) {
		p->gpio[i] = devm_gpiod_get_index(dev, NULL, i, GPIOD_OUT_HIGH);
		if (IS_ERR(p->gpio[i])) {
			ret = PTR_ERR(p->gpio[i]);
			if (ret != -EPROBE_DEFER)
				dev_err(dev, "line %d: %d\n", i, ret);
			goto err;
		}
	}
	/*
	 * Initial mode, as stock: from the last active-high line of A, B.
	 * The node is already registered, so read() and write() may run now:
	 * mode is written under p->lock, as they access it.
	 */
	if (!gpiod_is_active_low(p->gpio[1]))
		mode = 2;
	else if (!gpiod_is_active_low(p->gpio[0]))
		mode = 1;
	if (mode) {
		spin_lock_irqsave(&p->lock, flags);
		p->mode = mode;
		spin_unlock_irqrestore(&p->lock, flags);
	}

	return 0;

err:
	misc_deregister(&p->misc);
	/* A write between misc_register and here may have started the timer. */
	mutex_lock(&p->wlock);
	hrtimer_cancel(&p->timer);
	mutex_unlock(&p->wlock);
	return ret;
}

static int pwrled_remove(struct platform_device *pdev)
{
	struct pwrled *p = platform_get_drvdata(pdev);

	misc_deregister(&p->misc);
	mutex_lock(&p->wlock);
	hrtimer_cancel(&p->timer);
	pwrled_drive(p, 0);
	mutex_unlock(&p->wlock);
	mutex_destroy(&p->wlock);
	return 0;
}

static const struct of_device_id pwrled_of_match[] = {
	{ .compatible = "zwo,pwrkeyled" },
	{ }
};
MODULE_DEVICE_TABLE(of, pwrled_of_match);

static struct platform_driver pwrled_driver = {
	.probe	= pwrled_probe,
	.remove	= pwrled_remove,
	.driver	= {
		.name			= "pwrled_gpio",
		.of_match_table		= pwrled_of_match,
		/* No sysfs unbind under an open fd. */
		.suppress_bind_attrs	= true,
	},
};
module_platform_driver(pwrled_driver);

MODULE_DESCRIPTION("Power-button LED patterns (open replacement)");
MODULE_AUTHOR("seestar-os");
MODULE_LICENSE("GPL");
