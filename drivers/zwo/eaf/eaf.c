// SPDX-License-Identifier: GPL-2.0
/*
 * eaf: open replacement for ZWO's focuser GPIO pulse-generator driver.
 *
 * The DT "gpios" list becomes numbered channels (index = position in the
 * list). Each channel is an input (mode 0), a static output (mode 1) or a
 * pulse generator (mode 2): an hrtimer toggles the line for a set number
 * of pulses (plus backlash pulses), ramping from 1 ms down to a shorter
 * requested period. Userspace drives it through ioctls on /dev/eaf-misc
 * (magic 'E', numbers 1-8). Raw line levels only; DT flags are ignored.
 * Every channel is an input at probe: the consumer (zwoair_imager) sets
 * its static outputs itself with SET_MODE and SET_LEVEL.
 *
 * Written from docs/specs/drivers/eaf.md, seestar-os commit 4208978
 * (pulse-train logic in eaf_logic.h, from commit c6a2e77).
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

#include "eaf_logic.h"

/* Argument structures (spec "ioctls"): little-endian u32 fields. */
struct eaf_work_mode {
	u32 index;
	u32 mode;
	u32 cntr;
};

struct eaf_gpio_level {
	u32 index;
	u32 level;
};

struct eaf_pwm_param {
	u32 index;
	u32 period_ns;
	u32 duty;
	u32 cntr;
	u32 backlash;
};

#define EAF_MAGIC	'E'
#define EAF_GET_MODE	_IOR(EAF_MAGIC, 1, struct eaf_work_mode)
#define EAF_SET_MODE	_IOW(EAF_MAGIC, 2, struct eaf_work_mode)
#define EAF_GET_PWM	_IOR(EAF_MAGIC, 3, struct eaf_pwm_param)
#define EAF_SET_PWM	_IOW(EAF_MAGIC, 4, struct eaf_pwm_param)
#define EAF_START	_IOW(EAF_MAGIC, 5, u32)
#define EAF_STOP	_IOW(EAF_MAGIC, 6, u32)
/* Encoded as a write, but the level is copied back (spec). */
#define EAF_GET_LEVEL	_IOW(EAF_MAGIC, 7, struct eaf_gpio_level)
#define EAF_SET_LEVEL	_IOW(EAF_MAGIC, 8, struct eaf_gpio_level)

#define EAF_MODE_INPUT	0
#define EAF_MODE_OUTPUT	1
#define EAF_MODE_PWM	2

/*
 * Ruling 8: every timer re-arm is at least 1 us. A phase can be 0 ns
 * (duty 100's low phase, or a working period under 100 ns), and a 0-ns
 * re-arm would loop in hardirq context.
 */
#define EAF_MIN_REARM_NS	1000

struct eaf;

struct eaf_chan {
	struct gpio_desc *gpio;
	struct hrtimer timer;
	spinlock_t lock;	/* mode, train, remaining: shared with the timer */
	u32 mode;
	struct eaf_train train;
	u32 remaining;		/* of the current or last train (GET_MODE) */
	/* Below: changed only under eaf.mutex, never by the timer. */
	u32 level;		/* last level written in mode 1 */
	u32 period_ns;		/* SET_PWM's stored parameters */
	u32 duty;
	u32 count;		/* configured count; 0 stored as 0xFFFFFFFF */
	u32 backlash;
};

struct eaf {
	struct miscdevice misc;
	struct mutex mutex;	/* serialises ioctls and remove */
	unsigned int nchan;
	struct eaf_chan ch[];
};

static u32 eaf_rearm_ns(u32 ns)
{
	return ns < EAF_MIN_REARM_NS ? EAF_MIN_REARM_NS : ns;
}

/* Hardirq context: one phase of a pulse train (spec "Pulse train"). */
static enum hrtimer_restart eaf_timer_fn(struct hrtimer *t)
{
	struct eaf_chan *c = container_of(t, struct eaf_chan, timer);
	unsigned long flags;
	bool done = false;
	u32 next;

	spin_lock_irqsave(&c->lock, flags);
	if (c->mode != EAF_MODE_PWM) {
		spin_unlock_irqrestore(&c->lock, flags);
		return HRTIMER_NORESTART;
	}
	next = eaf_train_step(&c->train, &done);
	c->remaining = c->train.remaining;
	if (done) {
		/* The train ends: line low, still mode 2, remaining 0 (item 5). */
		gpiod_set_raw_value(c->gpio, 0);
		spin_unlock_irqrestore(&c->lock, flags);
		return HRTIMER_NORESTART;
	}
	gpiod_set_raw_value(c->gpio, c->train.high);
	spin_unlock_irqrestore(&c->lock, flags);

	/*
	 * hrtimer_forward_now() advances the previous expiry by whole
	 * intervals until it is past now. On time, that is exactly one
	 * interval, so the train stays on its grid and doesn't drift. If this
	 * callback ran more than an interval late, the next edge goes to the
	 * first grid point after now instead of firing at once, so a delay
	 * stretches that phase rather than replaying the missed time in a
	 * burst, which is gentler on the motor. Each callback is still
	 * exactly one edge, so no pulse is dropped.
	 */
	hrtimer_forward_now(t, ns_to_ktime(eaf_rearm_ns(next)));
	return HRTIMER_RESTART;
}

/*
 * Stop any pulse train and make the line an input in mode 0 (STOP, and the
 * first half of SET_PWM). Returns the pulses completed (configured count
 * minus remaining) if the channel was in mode 2, also after a train that
 * ended by itself (OBSERVED stock 2026-12-02, Ruling 9), otherwise 0.
 * The remaining count is kept for GET_MODE. Caller holds eaf.mutex.
 */
static u32 eaf_halt(struct eaf_chan *c)
{
	unsigned long flags;
	u32 done = 0;

	/* Not under c->lock: the callback takes it. */
	hrtimer_cancel(&c->timer);
	spin_lock_irqsave(&c->lock, flags);
	if (c->mode == EAF_MODE_PWM)
		done = c->count - c->remaining;
	c->mode = EAF_MODE_INPUT;
	spin_unlock_irqrestore(&c->lock, flags);
	/* May sleep (pinctrl mutex); the timer is stopped. */
	gpiod_direction_input(c->gpio);
	return done;
}

static int eaf_set_mode(struct eaf_chan *c, u32 mode)
{
	unsigned long flags;
	int ret = 0;

	/* Only 0 and 1 do anything; the same mode again does nothing. */
	if (mode == c->mode || (mode != EAF_MODE_INPUT && mode != EAF_MODE_OUTPUT))
		return 0;
	if (c->mode == EAF_MODE_PWM)
		eaf_halt(c);	/* leaving mode 2 stops the train first */
	if (mode == EAF_MODE_INPUT)
		ret = gpiod_direction_input(c->gpio);
	else
		ret = gpiod_direction_output_raw(c->gpio, 0);	/* starts low */
	if (ret)
		return ret;	/* the stored level is unchanged */
	if (mode == EAF_MODE_OUTPUT)
		c->level = 0;
	spin_lock_irqsave(&c->lock, flags);
	c->mode = mode;
	spin_unlock_irqrestore(&c->lock, flags);
	return 0;
}

static int eaf_start(struct eaf_chan *c)
{
	unsigned long flags;
	int ret;

	if (c->mode == EAF_MODE_PWM)
		return -EINVAL;		/* already in PWM mode */
	ret = eaf_check_start(c->period_ns, c->duty);
	if (ret)
		return ret;
	/* The line becomes an output and goes high now (item 1). */
	ret = gpiod_direction_output_raw(c->gpio, 1);
	if (ret)
		return ret;
	spin_lock_irqsave(&c->lock, flags);
	eaf_train_start(&c->train, c->period_ns, c->duty, c->count, c->backlash);
	c->remaining = c->train.remaining;
	c->mode = EAF_MODE_PWM;
	hrtimer_start(&c->timer,
		      ns_to_ktime(eaf_rearm_ns(eaf_phase_ns(&c->train, true))),
		      HRTIMER_MODE_REL);
	spin_unlock_irqrestore(&c->lock, flags);
	return 0;
}

static long eaf_do_ioctl(struct eaf *e, unsigned int cmd, void __user *up)
{
	struct eaf_chan *c;
	unsigned long flags;
	u32 index;

	if (_IOC_TYPE(cmd) != EAF_MAGIC)
		return -EINVAL;		/* magic failed */
	if (_IOC_NR(cmd) == 0 || _IOC_NR(cmd) > 8)
		return -EINVAL;		/* number failed */
	/* Every command starts with a u32 channel index. */
	if (copy_from_user(&index, up, sizeof(index)))
		return -EFAULT;
	if (index >= e->nchan)
		return -EINVAL;		/* index out of range */
	c = &e->ch[index];

	switch (cmd) {
	case EAF_GET_MODE: {
		struct eaf_work_mode wm = { .index = index };

		spin_lock_irqsave(&c->lock, flags);
		wm.mode = c->mode;
		wm.cntr = c->remaining;
		spin_unlock_irqrestore(&c->lock, flags);
		return copy_to_user(up, &wm, sizeof(wm)) ? -EFAULT : 0;
	}
	case EAF_SET_MODE: {
		struct eaf_work_mode wm;

		if (copy_from_user(&wm, up, sizeof(wm)))
			return -EFAULT;
		return eaf_set_mode(c, wm.mode);
	}
	case EAF_GET_PWM: {
		struct eaf_pwm_param pp = {
			.index = index, .period_ns = c->period_ns, .duty = c->duty,
			.cntr = c->count, .backlash = c->backlash,
		};

		return copy_to_user(up, &pp, sizeof(pp)) ? -EFAULT : 0;
	}
	case EAF_SET_PWM: {
		struct eaf_pwm_param pp;

		if (copy_from_user(&pp, up, sizeof(pp)))
			return -EFAULT;
		eaf_halt(c);	/* first: stop, line to input, mode 0 */
		if (eaf_check_set(pp.duty))
			return -EINVAL;	/* nothing stored */
		c->period_ns = pp.period_ns;
		c->duty = pp.duty;
		c->count = eaf_stored_count(pp.cntr);
		c->backlash = pp.backlash;
		return 0;
	}
	case EAF_START:
		return eaf_start(c);
	case EAF_STOP: {
		u32 done = eaf_halt(c);

		/* Returned to userspace; never mistaken for an errno. */
		return done > INT_MAX ? INT_MAX : done;
	}
	case EAF_GET_LEVEL: {
		struct eaf_gpio_level gl = { .index = index };

		if (c->mode == EAF_MODE_PWM)
			return -EINVAL;		/* not in GPIO mode */
		gl.level = c->mode == EAF_MODE_OUTPUT ? c->level :
			   !!gpiod_get_raw_value(c->gpio);
		return copy_to_user(up, &gl, sizeof(gl)) ? -EFAULT : 0;
	}
	case EAF_SET_LEVEL: {
		struct eaf_gpio_level gl;

		if (copy_from_user(&gl, up, sizeof(gl)))
			return -EFAULT;
		if (c->mode != EAF_MODE_OUTPUT)
			return -EINVAL;		/* not in GPIO output mode */
		c->level = gl.level ? 1 : 0;
		gpiod_set_raw_value(c->gpio, c->level);
		return 0;
	}
	default:
		return -EINVAL;
	}
}

static long eaf_ioctl(struct file *f, unsigned int cmd, unsigned long arg)
{
	/* misc_open sets private_data to the miscdevice. */
	struct eaf *e = container_of(f->private_data, struct eaf, misc);
	long ret;

	mutex_lock(&e->mutex);
	ret = eaf_do_ioctl(e, cmd, (void __user *)arg);
	mutex_unlock(&e->mutex);
	return ret;
}

/* No open/release: any number of opens, and closing never stops a train. */
static const struct file_operations eaf_fops = {
	.owner		= THIS_MODULE,
	.unlocked_ioctl	= eaf_ioctl,
	.llseek		= noop_llseek,
};

static int eaf_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct pinctrl *pins;
	struct eaf *e;
	int n, i, ret;

	/* The spec's ioctl table. */
	BUILD_BUG_ON(EAF_GET_MODE != 0x800C4501 || EAF_SET_MODE != 0x400C4502);
	BUILD_BUG_ON(EAF_GET_PWM != 0x80144503 || EAF_SET_PWM != 0x40144504);
	BUILD_BUG_ON(EAF_START != 0x40044505 || EAF_STOP != 0x40044506);
	BUILD_BUG_ON(EAF_GET_LEVEL != 0x40084507 || EAF_SET_LEVEL != 0x40084508);

	if (!dev->of_node)
		return -EINVAL;
	n = gpiod_count(dev, NULL);
	if (n <= 0) {
		dev_err(dev, "no \"gpios\"\n");
		return -EINVAL;
	}

	e = devm_kzalloc(dev, struct_size(e, ch, n), GFP_KERNEL);
	if (!e)
		return -ENOMEM;
	e->nchan = n;
	mutex_init(&e->mutex);

	pins = devm_pinctrl_get_select_default(dev);
	if (IS_ERR(pins)) {
		dev_err(dev, "pinctrl \"default\": %ld\n", PTR_ERR(pins));
		return PTR_ERR(pins);
	}

	/*
	 * Every line is an input in mode 0. Unlike stock, which logs and skips
	 * a line it can't get, any failure fails the probe (as the spec
	 * recommends), so no channel is left unusable.
	 */
	for (i = 0; i < n; i++) {
		struct eaf_chan *c = &e->ch[i];

		c->gpio = devm_gpiod_get_index(dev, NULL, i, GPIOD_IN);
		if (IS_ERR(c->gpio)) {
			ret = PTR_ERR(c->gpio);
			if (ret != -EPROBE_DEFER)
				dev_err(dev, "channel %d: %d\n", i, ret);
			return ret;
		}
		spin_lock_init(&c->lock);
		hrtimer_init(&c->timer, CLOCK_MONOTONIC, HRTIMER_MODE_REL);
		c->timer.function = eaf_timer_fn;
		c->mode = EAF_MODE_INPUT;
	}
	platform_set_drvdata(pdev, e);

	/* Last, once every channel is ready: no node points at a failed probe. */
	e->misc.minor = MISC_DYNAMIC_MINOR;
	e->misc.name = "eaf-misc";
	e->misc.fops = &eaf_fops;
	e->misc.mode = 0666;
	e->misc.parent = dev;
	ret = misc_register(&e->misc);
	if (ret)
		return ret;
	dev_info(dev, "%d channels\n", n);
	return 0;
}

static int eaf_remove(struct platform_device *pdev)
{
	struct eaf *e = platform_get_drvdata(pdev);
	unsigned int i;

	misc_deregister(&e->misc);
	mutex_lock(&e->mutex);
	/* Every channel stopped (timer cancelled first) and made an input. */
	for (i = 0; i < e->nchan; i++)
		eaf_halt(&e->ch[i]);
	mutex_unlock(&e->mutex);
	mutex_destroy(&e->mutex);
	return 0;
}

static const struct of_device_id eaf_of_match[] = {
	{ .compatible = "zwo,eaf" },
	{ }
};
MODULE_DEVICE_TABLE(of, eaf_of_match);

static struct platform_driver eaf_driver = {
	.probe	= eaf_probe,
	.remove	= eaf_remove,
	.driver	= {
		.name			= "zwo-eaf",
		.of_match_table		= eaf_of_match,
		/* No sysfs unbind under an open fd. */
		.suppress_bind_attrs	= true,
	},
};
module_platform_driver(eaf_driver);

MODULE_DESCRIPTION("Focuser GPIO pulse generator (open replacement)");
MODULE_AUTHOR("seestar-os");
MODULE_LICENSE("GPL");
