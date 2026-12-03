// SPDX-License-Identifier: GPL-2.0
/*
 * pwm_gpio: open replacement for ZWO's GPIO / software-PWM channel driver.
 *
 * The DT "gpios" list becomes numbered channels (index = position in the
 * list). Each channel is an input (mode 0), a static output (mode 1) or a
 * continuous software PWM (mode 2): an hrtimer drives the line raw high for
 * duty_ns, then raw low for period_ns - duty_ns, until STOP. Userspace
 * drives it through ioctls on /dev/pwm-gpio-misc (magic 'C'): the factory
 * build's commands 1-8; 9-11 (the package build's global PWM) give -EINVAL,
 * as in the factory build. Raw line levels only; DT flags are ignored.
 *
 * Probe requests every line as an input, as stock does (spec "Device-tree
 * binding": "Every channel starts as an input"). Removal is not described
 * by the spec: remove cancels every timer, returns channels that were
 * running a PWM to input (STOP), and leaves inputs and static outputs as
 * they are.
 *
 * Written from docs/specs/drivers/pwm_gpio.md, seestar-os commit 169f579
 * (PWM logic in pwm_logic.h, from commit d557160).
 * Clean room: no ZWO code.
 */
#include <linux/err.h>
#include <linux/fs.h>
#include <linux/gpio/consumer.h>
#include <linux/hrtimer.h>
#include <linux/ioctl.h>
#include <linux/kernel.h>
#include <linux/ktime.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/mod_devicetable.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/overflow.h>
#include <linux/pinctrl/consumer.h>
#include <linux/platform_device.h>
#include <linux/slab.h>
#include <linux/spinlock.h>
#include <linux/uaccess.h>

#include "pwm_logic.h"

/* Argument structures (spec "ioctls"): little-endian u32 fields. */
struct pg_work_mode {
	u32 index;
	u32 mode;
};

struct pg_gpio_level {
	u32 index;
	u32 level;
};

struct pg_pwm_param {
	u32 index;
	u32 period_ns;
	u32 duty_ns;
};

#define PG_MAGIC	'C'
#define PG_GET_MODE	_IOR(PG_MAGIC, 1, struct pg_work_mode)
#define PG_SET_MODE	_IOW(PG_MAGIC, 2, struct pg_work_mode)
#define PG_GET_PWM	_IOR(PG_MAGIC, 3, struct pg_pwm_param)
#define PG_SET_PWM	_IOW(PG_MAGIC, 4, struct pg_pwm_param)
#define PG_START	_IOW(PG_MAGIC, 5, u32)
#define PG_STOP		_IOW(PG_MAGIC, 6, u32)
/* Encoded as a write, but the level is copied back (spec). */
#define PG_GET_LEVEL	_IOW(PG_MAGIC, 7, struct pg_gpio_level)
#define PG_SET_LEVEL	_IOW(PG_MAGIC, 8, struct pg_gpio_level)
#define PG_NR_MAX	8	/* factory command set */

#define PG_MODE_INPUT	0
#define PG_MODE_OUTPUT	1
#define PG_MODE_PWM	2

/*
 * GET_PWM before any SET_PWM: 1,000,000,000 / 0. Not in the spec; OBSERVED
 * on stock 2026-12-02 (channel 5 with the imager stopped, never switched on).
 */
#define PG_DEFAULT_PERIOD_NS	1000000000u
#define PG_DEFAULT_DUTY_NS	0u

struct pg_chan {
	struct gpio_desc *gpio;
	struct hrtimer timer;
	spinlock_t lock;	/* mode and pwm: shared with the timer */
	u32 mode;
	struct pwm_chan_t pwm;	/* period, duty (SET_PWM) and the driven phase */
	/* Changed only under pg.mutex, never by the timer. */
	u32 level;		/* last level written in mode 1 */
};

struct pg {
	struct miscdevice misc;
	struct mutex mutex;	/* serialises ioctls and remove */
	unsigned int nchan;
	struct pg_chan ch[];
};

/* Hardirq context: one PWM edge (spec "Per-channel PWM"). */
static enum hrtimer_restart pg_timer_fn(struct hrtimer *t)
{
	struct pg_chan *c = container_of(t, struct pg_chan, timer);
	unsigned long flags;
	u32 next;

	spin_lock_irqsave(&c->lock, flags);
	if (c->mode != PG_MODE_PWM) {
		/* Not in PWM mode: stop the timer (spec). */
		spin_unlock_irqrestore(&c->lock, flags);
		return HRTIMER_NORESTART;
	}
	next = pwm_step(&c->pwm);	/* never 0; at least 1 us */
	gpiod_set_raw_value(c->gpio, c->pwm.high);
	spin_unlock_irqrestore(&c->lock, flags);

	/*
	 * From the previous expiry, so the waveform doesn't drift: with
	 * now = expires this is exactly expires += next. A late callback
	 * leaves the next expiry in the past, so the missed edges replay in a
	 * burst and the phase catches up; nothing is skipped or inverted.
	 */
	hrtimer_forward(t, hrtimer_get_expires(t), ns_to_ktime(next));
	return HRTIMER_RESTART;
}

/*
 * Cancel the PWM, make the line an input, mode 0 (STOP, the first half of
 * SET_PWM, and SET_MODE leaving mode 2). Caller holds pg.mutex.
 */
static void pg_halt(struct pg_chan *c)
{
	unsigned long flags;

	/* Not under c->lock: the callback takes it. */
	hrtimer_cancel(&c->timer);
	spin_lock_irqsave(&c->lock, flags);
	c->mode = PG_MODE_INPUT;
	spin_unlock_irqrestore(&c->lock, flags);
	/* May sleep (pinctrl mutex); the timer is stopped. */
	gpiod_direction_input(c->gpio);
}

static int pg_set_mode(struct pg_chan *c, u32 mode)
{
	unsigned long flags;
	int ret;

	/*
	 * Only 0 and 1 do anything. Mode 2 (or >= 3) is accepted, returns 0
	 * and has no effect (spec, factory build). The same mode again does
	 * nothing (as in eaf; the pwm_gpio spec does not say).
	 */
	if (mode == c->mode || (mode != PG_MODE_INPUT && mode != PG_MODE_OUTPUT))
		return 0;
	if (c->mode == PG_MODE_PWM)
		pg_halt(c);	/* leaving mode 2 stops the PWM */
	if (mode == PG_MODE_INPUT) {
		ret = gpiod_direction_input(c->gpio);
	} else {
		ret = gpiod_direction_output_raw(c->gpio, 0);	/* driven low */
		c->level = 0;
	}
	if (ret)
		return ret;
	spin_lock_irqsave(&c->lock, flags);
	c->mode = mode;
	spin_unlock_irqrestore(&c->lock, flags);
	return 0;
}

static int pg_start(struct pg_chan *c)
{
	unsigned long flags;
	bool level;
	u32 first;
	int ret;

	if (c->mode == PG_MODE_PWM)
		return -EINVAL;		/* already in PWM mode */
	ret = pwm_check(c->pwm.period_ns, c->pwm.duty_ns);
	if (ret)
		return ret;

	if (pwm_level_constant(&c->pwm, &level)) {
		/* No edges: drive the level once, arm no timer. */
		ret = gpiod_direction_output_raw(c->gpio, level);
		if (ret)
			return ret;
		spin_lock_irqsave(&c->lock, flags);
		c->pwm.high = level;
		c->mode = PG_MODE_PWM;
		spin_unlock_irqrestore(&c->lock, flags);
		return 0;
	}

	/* The line becomes an output and the first high phase starts now. */
	ret = gpiod_direction_output_raw(c->gpio, 1);
	if (ret)
		return ret;
	spin_lock_irqsave(&c->lock, flags);
	c->pwm.high = false;
	first = pwm_step(&c->pwm);	/* high = true, returns duty_ns */
	c->mode = PG_MODE_PWM;
	hrtimer_start(&c->timer, ns_to_ktime(first), HRTIMER_MODE_REL);
	spin_unlock_irqrestore(&c->lock, flags);
	return 0;
}

static long pg_do_ioctl(struct pg *p, unsigned int cmd, void __user *up)
{
	struct pg_chan *c;
	unsigned long flags;
	u32 index;

	if (_IOC_TYPE(cmd) != PG_MAGIC)
		return -EINVAL;		/* magic failed */
	if (_IOC_NR(cmd) == 0 || _IOC_NR(cmd) > PG_NR_MAX)
		return -EINVAL;		/* number failed (9-11 included) */
	/* Every command starts with a u32 channel index. */
	if (copy_from_user(&index, up, sizeof(index)))
		return -EFAULT;
	if (index >= p->nchan)
		return -EINVAL;		/* index out of range */
	c = &p->ch[index];

	switch (cmd) {
	case PG_GET_MODE: {
		struct pg_work_mode wm = { .index = index };

		spin_lock_irqsave(&c->lock, flags);
		wm.mode = c->mode;
		spin_unlock_irqrestore(&c->lock, flags);
		return copy_to_user(up, &wm, sizeof(wm)) ? -EFAULT : 0;
	}
	case PG_SET_MODE: {
		struct pg_work_mode wm;

		if (copy_from_user(&wm, up, sizeof(wm)))
			return -EFAULT;
		return pg_set_mode(c, wm.mode);
	}
	case PG_GET_PWM: {
		struct pg_pwm_param pp = { .index = index };

		spin_lock_irqsave(&c->lock, flags);
		pp.period_ns = c->pwm.period_ns;
		pp.duty_ns = c->pwm.duty_ns;
		spin_unlock_irqrestore(&c->lock, flags);
		return copy_to_user(up, &pp, sizeof(pp)) ? -EFAULT : 0;
	}
	case PG_SET_PWM: {
		struct pg_pwm_param pp;

		if (copy_from_user(&pp, up, sizeof(pp)))
			return -EFAULT;
		pg_halt(c);	/* first: stop, line to input, mode 0 */
		if (pwm_check(pp.period_ns, pp.duty_ns))
			return -EINVAL;	/* nothing stored */
		spin_lock_irqsave(&c->lock, flags);
		c->pwm.period_ns = pp.period_ns;
		c->pwm.duty_ns = pp.duty_ns;
		spin_unlock_irqrestore(&c->lock, flags);
		return 0;
	}
	case PG_START:
		return pg_start(c);
	case PG_STOP:
		pg_halt(c);
		return 0;	/* unlike eaf, STOP returns 0 */
	case PG_GET_LEVEL: {
		struct pg_gpio_level gl = { .index = index };

		if (c->mode == PG_MODE_PWM)
			return -EINVAL;		/* not in GPIO mode */
		gl.level = c->mode == PG_MODE_OUTPUT ? c->level :
			   !!gpiod_get_raw_value(c->gpio);
		return copy_to_user(up, &gl, sizeof(gl)) ? -EFAULT : 0;
	}
	case PG_SET_LEVEL: {
		struct pg_gpio_level gl;

		if (copy_from_user(&gl, up, sizeof(gl)))
			return -EFAULT;
		if (c->mode != PG_MODE_OUTPUT)
			return -EINVAL;		/* not in GPIO output mode */
		c->level = gl.level ? 1 : 0;
		gpiod_set_raw_value(c->gpio, c->level);
		return 0;
	}
	default:
		return -EINVAL;
	}
}

static long pg_ioctl(struct file *f, unsigned int cmd, unsigned long arg)
{
	/* misc_open sets private_data to the miscdevice. */
	struct pg *p = container_of(f->private_data, struct pg, misc);
	long ret;

	mutex_lock(&p->mutex);
	ret = pg_do_ioctl(p, cmd, (void __user *)arg);
	mutex_unlock(&p->mutex);
	return ret;
}

/*
 * No open/release: opens are not exclusive and closing changes no channel
 * (spec "Device node", factory build).
 */
static const struct file_operations pg_fops = {
	.owner		= THIS_MODULE,
	.unlocked_ioctl	= pg_ioctl,
	.llseek		= noop_llseek,
};

static int pg_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct pinctrl *pins;
	struct pg *p;
	int n, i, ret;

	/* The spec's ioctl table. */
	BUILD_BUG_ON(PG_GET_MODE != 0x80084301 || PG_SET_MODE != 0x40084302);
	BUILD_BUG_ON(PG_GET_PWM != 0x800C4303 || PG_SET_PWM != 0x400C4304);
	BUILD_BUG_ON(PG_START != 0x40044305 || PG_STOP != 0x40044306);
	BUILD_BUG_ON(PG_GET_LEVEL != 0x40084307 || PG_SET_LEVEL != 0x40084308);

	if (!dev->of_node)
		return -EINVAL;
	n = gpiod_count(dev, NULL);
	if (n <= 0) {
		dev_err(dev, "no \"gpios\"\n");
		return -EINVAL;
	}

	p = devm_kzalloc(dev, struct_size(p, ch, n), GFP_KERNEL);
	if (!p)
		return -ENOMEM;
	p->nchan = n;
	mutex_init(&p->mutex);

	pins = devm_pinctrl_get_select_default(dev);
	if (IS_ERR(pins)) {
		dev_err(dev, "pinctrl \"default\": %ld\n", PTR_ERR(pins));
		return PTR_ERR(pins);
	}

	/*
	 * Every channel starts as an input in mode 0, as in stock (spec
	 * "Device-tree binding"). Any line that can't be had fails the probe,
	 * so no channel is left unusable.
	 */
	for (i = 0; i < n; i++) {
		struct pg_chan *c = &p->ch[i];

		c->gpio = devm_gpiod_get_index(dev, NULL, i, GPIOD_IN);
		if (IS_ERR(c->gpio)) {
			ret = PTR_ERR(c->gpio);
			if (ret != -EPROBE_DEFER)
				dev_err(dev, "channel %d: %d\n", i, ret);
			return ret;
		}
		spin_lock_init(&c->lock);
		hrtimer_init(&c->timer, CLOCK_MONOTONIC, HRTIMER_MODE_REL);
		c->timer.function = pg_timer_fn;
		c->mode = PG_MODE_INPUT;
		c->pwm.period_ns = PG_DEFAULT_PERIOD_NS;
		c->pwm.duty_ns = PG_DEFAULT_DUTY_NS;
	}
	platform_set_drvdata(pdev, p);

	/* Last, once every channel is ready: no node points at a failed probe. */
	p->misc.minor = MISC_DYNAMIC_MINOR;
	p->misc.name = "pwm-gpio-misc";
	p->misc.fops = &pg_fops;
	p->misc.mode = 0666;
	p->misc.parent = dev;
	ret = misc_register(&p->misc);
	if (ret)
		return ret;
	dev_info(dev, "%d channels\n", n);
	return 0;
}

static int pg_remove(struct platform_device *pdev)
{
	struct pg *p = platform_get_drvdata(pdev);
	unsigned int i;

	misc_deregister(&p->misc);
	mutex_lock(&p->mutex);
	/* Every timer is cancelled before any line is touched. */
	for (i = 0; i < p->nchan; i++)
		hrtimer_cancel(&p->ch[i].timer);
	/*
	 * Channels that were running a PWM are stopped (input, as STOP). The
	 * spec does not describe removal: inputs and static outputs (the power
	 * ports among them) are left as they are.
	 */
	for (i = 0; i < p->nchan; i++)
		if (p->ch[i].mode == PG_MODE_PWM)
			pg_halt(&p->ch[i]);
	mutex_unlock(&p->mutex);
	mutex_destroy(&p->mutex);
	return 0;
}

static const struct of_device_id pg_of_match[] = {
	{ .compatible = "pwm-gpio" },
	{ }
};
MODULE_DEVICE_TABLE(of, pg_of_match);

static struct platform_driver pg_driver = {
	.probe	= pg_probe,
	.remove	= pg_remove,
	.driver	= {
		.name			= "zwo-pwm-gpio",
		.of_match_table		= pg_of_match,
		/* No sysfs unbind under an open fd. */
		.suppress_bind_attrs	= true,
	},
};
module_platform_driver(pg_driver);

MODULE_DESCRIPTION("PWM-GPIO channels (open replacement)");
MODULE_AUTHOR("seestar-os");
MODULE_LICENSE("GPL");
