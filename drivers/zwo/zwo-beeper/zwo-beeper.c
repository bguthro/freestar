// SPDX-License-Identifier: GPL-2.0
/*
 * zwo-beeper: open replacement for ZWO's PWM buzzer driver.
 *
 * One hardware PWM channel (the DT node's first "pwms" entry) drives a
 * buzzer. A ring is `counts` tones of `duration` ms at `freq` Hz and `duty`
 * %, with `intervals` ms of silence before every tone but the first. It runs
 * from a work item and can be stopped at any time. Userspace drives it
 * through ioctls on /dev/zwo-beeper (magic 'a') and through sysfs attributes
 * on the platform device (freq, duration, counts, intervals, duty, status).
 *
 * The module only registers a platform driver: with no matching device (the
 * S50 on firmware 7.75 has no beeper node) loading and unloading it touches
 * nothing and logs nothing.
 *
 * Written from docs/specs/drivers/zwo-beeper.md, seestar-os commit 24e6237,
 * and the rulings in docs/superpowers/plans/2026-12-03-open-zwo-beeper.md
 * (logic in beeper_logic.h). PWM API usage follows the public 4.19
 * drivers/input/misc/pwm-beeper.c. Clean room: no ZWO code.
 */
#include <linux/device.h>
#include <linux/err.h>
#include <linux/fs.h>
#include <linux/ioctl.h>
#include <linux/jiffies.h>
#include <linux/kernel.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/mod_devicetable.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/pwm.h>
#include <linux/slab.h>
#include <linux/spinlock.h>
#include <linux/sysfs.h>
#include <linux/uaccess.h>
#include <linux/wait.h>
#include <linux/workqueue.h>

#include "beeper_logic.h"

/* Spec "ioctls": magic 'a', every argument a u32. */
#define ZB_MAGIC		'a'
#define ZB_SET_FREQ		_IOW(ZB_MAGIC, 1, u32)
#define ZB_GET_FREQ		_IOR(ZB_MAGIC, 2, u32)
#define ZB_SET_DURATION		_IOW(ZB_MAGIC, 3, u32)
#define ZB_GET_DURATION		_IOR(ZB_MAGIC, 4, u32)
#define ZB_SET_COUNTS		_IOW(ZB_MAGIC, 5, u32)
#define ZB_GET_COUNTS		_IOR(ZB_MAGIC, 6, u32)
#define ZB_SET_INTERVALS	_IOW(ZB_MAGIC, 7, u32)
#define ZB_GET_INTERVALS	_IOR(ZB_MAGIC, 8, u32)
#define ZB_SET_DUTY		_IOW(ZB_MAGIC, 9, u32)
#define ZB_GET_DUTY		_IOR(ZB_MAGIC, 10, u32)
#define ZB_SET_STATUS		_IOW(ZB_MAGIC, 11, u32)
#define ZB_GET_STATUS		_IOR(ZB_MAGIC, 12, u32)

struct zb {
	struct device *dev;
	struct pwm_device *pwm;
	struct miscdevice misc;
	/* Serialises ioctls, sysfs and remove; guards cfg and dying. */
	struct mutex mutex;
	struct beeper_cfg cfg;	/* the settings; a ring copies them */
	bool dying;		/* remove has begun: no new ring */
	/* Guards ring: shared by the work item and start/stop/status. */
	spinlock_t lock;
	struct beeper_ring ring;
	wait_queue_head_t wq;	/* stop wakes the tone and interval waits */
	struct work_struct work;
};

static bool zb_stopped(struct zb *b)
{
	unsigned long flags;
	bool stopped;

	spin_lock_irqsave(&b->lock, flags);
	stopped = b->ring.stopped;
	spin_unlock_irqrestore(&b->lock, flags);
	return stopped;
}

/*
 * Wait ms, or until stopped. 0 ms means no wait (ruling). Interruptible, as
 * stock's waits (spec): a kworker gets no signals, so only stop ends it
 * early, but the sleep doesn't count as uninterruptible (load average).
 */
static void zb_wait(struct zb *b, u32 ms)
{
	if (ms)
		wait_event_interruptible_timeout(b->wq, zb_stopped(b),
						 msecs_to_jiffies(ms));
}

/*
 * PWM on for one tone. Uses the PWM's current polarity (normal after probe)
 * and, for duty above 100, its current duty (spec).
 */
static int zb_tone_on(struct zb *b, const struct beeper_cfg *cfg)
{
	struct pwm_state st;

	pwm_get_state(b->pwm, &st);
	st.period = beeper_period_ns(cfg->freq);
	st.duty_cycle = beeper_duty_ns(st.period, cfg->duty, st.duty_cycle);
	st.enabled = true;
	return pwm_apply_state(b->pwm, &st);
}

/* The ring, in process context: one beeper_ring_next() step at a time. */
static void zb_work(struct work_struct *w)
{
	struct zb *b = container_of(w, struct zb, work);
	struct beeper_cfg cfg;
	unsigned long flags;
	enum beeper_act act;
	u32 ms;
	int ret;

	for (;;) {
		spin_lock_irqsave(&b->lock, flags);
		act = beeper_ring_next(&b->ring, &ms);
		cfg = b->ring.cfg;
		spin_unlock_irqrestore(&b->lock, flags);

		if (act == BEEPER_ACT_DONE)
			break;
		if (act == BEEPER_ACT_WAIT) {
			zb_wait(b, ms);
			continue;
		}
		ret = zb_tone_on(b, &cfg);
		if (ret) {
			/* The ring ends; the status returns to Unused. */
			dev_warn_ratelimited(b->dev, "tone: %d\n", ret);
			spin_lock_irqsave(&b->lock, flags);
			beeper_ring_stop(&b->ring);
			spin_unlock_irqrestore(&b->lock, flags);
			pwm_disable(b->pwm);
			break;
		}
		zb_wait(b, ms);
		pwm_disable(b->pwm);
	}
}

/*
 * Start a ring (only when Unused): 0, or -EBUSY when busy. Counts 0 rings
 * nothing and the status stays Unused. Caller holds b->mutex.
 */
static int zb_start(struct zb *b)
{
	unsigned long flags;
	int ret;

	if (b->dying)
		return -ENODEV;
	spin_lock_irqsave(&b->lock, flags);
	ret = beeper_ring_begin(&b->ring, &b->cfg);
	spin_unlock_irqrestore(&b->lock, flags);
	if (ret < 0)
		return ret;
	if (ret)
		queue_work(system_long_wq, &b->work);
	return 0;
}

/*
 * Stop at once: wake any tone or interval wait, wait for the work item to
 * finish, PWM off. The status is Unused when this returns. Stop while Unused
 * does nothing. Caller holds b->mutex (the work item never takes it).
 */
static void zb_stop(struct zb *b)
{
	unsigned long flags;
	bool busy;

	spin_lock_irqsave(&b->lock, flags);
	busy = beeper_ring_stop(&b->ring);
	spin_unlock_irqrestore(&b->lock, flags);
	if (!busy)
		return;
	wake_up(&b->wq);
	cancel_work_sync(&b->work);
	pwm_disable(b->pwm);
}

/*
 * Before the sysfs group or the device goes (remove, or a failed probe after
 * the group exists): no ring can start any more, any ring is stopped, and the
 * work item has returned. A ring that ended by itself is already Unused, so
 * zb_stop skips the wait, but its work item may still be returning.
 */
static void zb_quiesce(struct zb *b)
{
	mutex_lock(&b->mutex);
	b->dying = true;
	zb_stop(b);
	mutex_unlock(&b->mutex);
	cancel_work_sync(&b->work);
}

static u32 zb_status(struct zb *b)
{
	unsigned long flags;
	u32 s;

	spin_lock_irqsave(&b->lock, flags);
	s = b->ring.status;
	spin_unlock_irqrestore(&b->lock, flags);
	return s;
}

/* Caller holds b->mutex. */
static long zb_do_ioctl(struct zb *b, unsigned int cmd, u32 __user *up)
{
	u32 v;
	int ret;

	switch (cmd) {
	case ZB_GET_FREQ:
		return put_user(b->cfg.freq, up);
	case ZB_GET_DURATION:
		return put_user(b->cfg.duration, up);
	case ZB_GET_COUNTS:
		return put_user(b->cfg.counts, up);
	case ZB_GET_INTERVALS:
		return put_user(b->cfg.intervals, up);
	case ZB_GET_DUTY:
		return put_user(b->cfg.duty, up);
	case ZB_GET_STATUS:
		return put_user(zb_status(b), up);
	case ZB_SET_FREQ:
	case ZB_SET_DURATION:
	case ZB_SET_COUNTS:
	case ZB_SET_INTERVALS:
	case ZB_SET_DUTY:
	case ZB_SET_STATUS:
		break;
	default:
		dev_dbg(b->dev, "%u is not a zwo-beeper command\n", cmd);
		return -EINVAL;
	}

	/* A fault copying in is -EFAULT (ruling; stock takes 0). */
	if (get_user(v, up))
		return -EFAULT;
	dev_dbg(b->dev, "ioctl %u: got %u\n", _IOC_NR(cmd), v);

	switch (cmd) {
	case ZB_SET_FREQ:
		if (!beeper_freq_valid(v))
			return -EINVAL;
		b->cfg.freq = v;
		return 0;
	case ZB_SET_DURATION:
		b->cfg.duration = v;
		return 0;
	case ZB_SET_COUNTS:
		b->cfg.counts = v;
		return 0;
	case ZB_SET_INTERVALS:
		b->cfg.intervals = v;
		return 0;
	case ZB_SET_DUTY:
		b->cfg.duty = v;	/* not validated (spec) */
		return 0;
	default:	/* ZB_SET_STATUS */
		if (v == BEEPER_CMD_STOP) {
			zb_stop(b);
			return 0;
		}
		if (v != BEEPER_CMD_START)
			return -EINVAL;
		ret = zb_start(b);
		return ret == -EBUSY ? -EINVAL : ret;	/* busy: -EINVAL */
	}
}

static long zb_ioctl(struct file *f, unsigned int cmd, unsigned long arg)
{
	/* misc_open sets private_data to the miscdevice. */
	struct zb *b = container_of(f->private_data, struct zb, misc);
	long ret;

	mutex_lock(&b->mutex);
	ret = zb_do_ioctl(b, cmd, (u32 __user *)arg);
	mutex_unlock(&b->mutex);
	return ret;
}

/* No open/release, read or write: the file binds to the one beeper. */
static const struct file_operations zb_fops = {
	.owner		= THIS_MODULE,
	.unlocked_ioctl	= zb_ioctl,
	.llseek		= noop_llseek,
};

/* sysfs: decimal numeric attributes, freq limited to 20-20000. */
static ssize_t zb_show_u32(struct device *dev, char *buf, size_t off)
{
	struct zb *b = dev_get_drvdata(dev);
	u32 v;

	mutex_lock(&b->mutex);
	v = *(u32 *)((char *)&b->cfg + off);
	mutex_unlock(&b->mutex);
	return sprintf(buf, "%u\n", v);
}

static ssize_t zb_store_u32(struct device *dev, const char *buf, size_t count,
			    size_t off, bool is_freq)
{
	struct zb *b = dev_get_drvdata(dev);
	u32 v;
	int ret;

	ret = kstrtou32(buf, 10, &v);
	if (ret)
		return ret;
	if (is_freq && !beeper_freq_valid(v))
		return -EINVAL;
	mutex_lock(&b->mutex);
	*(u32 *)((char *)&b->cfg + off) = v;
	mutex_unlock(&b->mutex);
	return count;
}

#define ZB_ATTR_U32(name, is_freq)					\
static ssize_t name##_show(struct device *dev,				\
			   struct device_attribute *attr, char *buf)	\
{									\
	return zb_show_u32(dev, buf, offsetof(struct beeper_cfg, name)); \
}									\
static ssize_t name##_store(struct device *dev,				\
			    struct device_attribute *attr,		\
			    const char *buf, size_t count)		\
{									\
	return zb_store_u32(dev, buf, count,				\
			    offsetof(struct beeper_cfg, name), is_freq); \
}									\
static DEVICE_ATTR_RW(name)

ZB_ATTR_U32(freq, true);
ZB_ATTR_U32(duration, false);
ZB_ATTR_U32(counts, false);
ZB_ATTR_U32(intervals, false);
ZB_ATTR_U32(duty, false);

static ssize_t status_show(struct device *dev, struct device_attribute *attr,
			   char *buf)
{
	struct zb *b = dev_get_drvdata(dev);
	const char *name = beeper_status_name(zb_status(b));

	if (!name)
		return -EINVAL;		/* not reachable */
	return sprintf(buf, "%s\n", name);
}

/* "start" or "stop"; start while busy gives -EBUSY (spec). */
static ssize_t status_store(struct device *dev, struct device_attribute *attr,
			    const char *buf, size_t count)
{
	struct zb *b = dev_get_drvdata(dev);
	int cmd = beeper_cmd_parse(buf);
	int ret = 0;

	if (cmd < 0)
		return cmd;
	mutex_lock(&b->mutex);
	if (cmd == BEEPER_CMD_START)
		ret = zb_start(b);
	else
		zb_stop(b);
	mutex_unlock(&b->mutex);
	return ret ? ret : count;
}
static DEVICE_ATTR_RW(status);

static struct attribute *zb_attrs[] = {
	&dev_attr_freq.attr,
	&dev_attr_duration.attr,
	&dev_attr_counts.attr,
	&dev_attr_intervals.attr,
	&dev_attr_duty.attr,
	&dev_attr_status.attr,
	NULL,
};

static const struct attribute_group zb_group = {
	.attrs = zb_attrs,
};

static int zb_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct pwm_state st;
	struct zb *b;
	u32 hz = 0;
	int ret;

	/* The spec's ioctl table. */
	BUILD_BUG_ON(ZB_SET_FREQ != 0x40046101 || ZB_GET_FREQ != 0x80046102);
	BUILD_BUG_ON(ZB_SET_DURATION != 0x40046103 ||
		     ZB_GET_DURATION != 0x80046104);
	BUILD_BUG_ON(ZB_SET_COUNTS != 0x40046105 || ZB_GET_COUNTS != 0x80046106);
	BUILD_BUG_ON(ZB_SET_INTERVALS != 0x40046107 ||
		     ZB_GET_INTERVALS != 0x80046108);
	BUILD_BUG_ON(ZB_SET_DUTY != 0x40046109 || ZB_GET_DUTY != 0x8004610A);
	BUILD_BUG_ON(ZB_SET_STATUS != 0x4004610B ||
		     ZB_GET_STATUS != 0x8004610C);

	b = devm_kzalloc(dev, sizeof(*b), GFP_KERNEL);
	if (!b)
		return -ENOMEM;
	b->dev = dev;

	b->pwm = devm_pwm_get(dev, NULL);
	if (IS_ERR(b->pwm)) {
		ret = PTR_ERR(b->pwm);
		if (ret != -EPROBE_DEFER)
			dev_err(dev, "Failed to request PWM device: %d\n", ret);
		return ret;
	}

	/*
	 * Check the PWM with an enabled, 0 % duty, normal-polarity state, then
	 * switch it off (spec). Rings keep the normal polarity.
	 */
	pwm_init_state(b->pwm, &st);
	st.duty_cycle = 0;
	st.polarity = PWM_POLARITY_NORMAL;
	st.enabled = true;
	ret = pwm_apply_state(b->pwm, &st);
	if (ret) {
		dev_err(dev, "failed to apply initial PWM state: %d\n", ret);
		return ret;
	}
	pwm_disable(b->pwm);

	/* Defaults (spec); beeper-hz 0 or out of range gives 1000 (ruling). */
	ret = device_property_read_u32(dev, "beeper-hz", &hz);
	b->cfg.freq = beeper_dt_freq(ret, hz);
	if (!ret && b->cfg.freq != hz)
		dev_warn(dev, "beeper-hz %u out of range, using %u\n",
			 hz, b->cfg.freq);
	b->cfg.duration = BEEPER_DEFAULT_DURATION_MS;
	b->cfg.counts = BEEPER_DEFAULT_COUNTS;
	b->cfg.intervals = BEEPER_DEFAULT_INTERVALS_MS;
	b->cfg.duty = BEEPER_DEFAULT_DUTY;
	b->ring.status = BEEPER_UNUSED;

	mutex_init(&b->mutex);
	spin_lock_init(&b->lock);
	init_waitqueue_head(&b->wq);
	INIT_WORK(&b->work, zb_work);
	platform_set_drvdata(pdev, b);

	ret = sysfs_create_group(&dev->kobj, &zb_group);
	if (ret)
		goto err_mutex;

	/* Last, once everything is ready. 0666 as the other ZWO nodes. */
	b->misc.minor = MISC_DYNAMIC_MINOR;
	b->misc.name = "zwo-beeper";
	b->misc.fops = &zb_fops;
	b->misc.mode = 0666;
	b->misc.parent = dev;
	ret = misc_register(&b->misc);
	if (ret)
		goto err_group;
	return 0;

err_group:
	/* A "start" written to the group may have queued a ring. */
	zb_quiesce(b);
	sysfs_remove_group(&dev->kobj, &zb_group);
err_mutex:
	mutex_destroy(&b->mutex);
	return ret;
}

/* Stop any ring first, then remove the sysfs group and the device (spec). */
static int zb_remove(struct platform_device *pdev)
{
	struct zb *b = platform_get_drvdata(pdev);

	zb_quiesce(b);
	sysfs_remove_group(&pdev->dev.kobj, &zb_group);
	misc_deregister(&b->misc);
	mutex_destroy(&b->mutex);
	return 0;
}

/*
 * No MODULE_DEVICE_TABLE: like stock, the module has no OF modalias and is
 * loaded explicitly; the table still binds a "zwo-beeper" node once loaded.
 */
static const struct of_device_id zb_of_match[] = {
	{ .compatible = "zwo-beeper" },
	{ }
};

static struct platform_driver zb_driver = {
	.probe	= zb_probe,
	.remove	= zb_remove,
	.driver	= {
		.name			= "zwo-beeper",
		.of_match_table		= zb_of_match,
		/* No sysfs unbind under an open fd. */
		.suppress_bind_attrs	= true,
	},
};
module_platform_driver(zb_driver);

MODULE_DESCRIPTION("ZWO PWM beeper driver (open replacement)");
MODULE_AUTHOR("seestar-os");
MODULE_LICENSE("GPL");
MODULE_ALIAS("platform:zwo-beeper");
