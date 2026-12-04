// SPDX-License-Identifier: GPL-2.0
/*
 * ak09915: open IIO driver for the S50's AKM-compatible 3-axis magnetometer
 * (I2C, chip ID 0x48 0x0e).
 *
 * The chip is used only in single-measurement mode. A raw read starts one
 * measurement, polls for data-ready and returns one axis. The triggered
 * buffer runs from the driver's own hrtimer trigger ("<name>-hrtimer<id>"),
 * which probe makes the device's current trigger: each tick starts a
 * measurement, waits 4.5-5 ms, and pushes the 8 bytes read from HXL as they
 * are, followed by a CLOCK_BOOTTIME timestamp plus 4.5 ms. No IRQ, GPIO or
 * regulator is used, and only the "mount-matrix" DT property is read.
 *
 * Written from docs/specs/drivers/ak09915.md, seestar-os commit e33e2ea,
 * the plan docs/superpowers/plans/2026-12-04-open-ak09915.md, and the
 * rulings in docs/validation/open-drivers.md (logic in ak09915_logic.h). IIO
 * API usage follows the public 4.19 IIO core and headers (Firefly v2.2.5e).
 * Clean room: no ZWO code.
 */
#include <linux/delay.h>
#include <linux/device.h>
#include <linux/hrtimer.h>
#include <linux/i2c.h>
#include <linux/interrupt.h>
#include <linux/kernel.h>
#include <linux/ktime.h>
#include <linux/module.h>
#include <linux/mod_devicetable.h>
#include <linux/mutex.h>
#include <linux/pm.h>
#include <linux/spinlock.h>
#include <linux/timekeeping.h>
#include <linux/iio/buffer.h>
#include <linux/iio/iio.h>
#include <linux/iio/sysfs.h>
#include <linux/iio/trigger.h>
#include <linux/iio/trigger_consumer.h>
#include <linux/iio/triggered_buffer.h>

#include "ak09915_logic.h"

struct ak09915_data {
	struct i2c_client *client;
	struct iio_trigger *trig;
	struct iio_mount_matrix orientation;
	/* Serialises every CNTL2 write and data read. */
	struct mutex lock;
	/* Guards period_ns, which the hrtimer callback reads. */
	spinlock_t period_lock;
	u32 period_ns;
	struct hrtimer timer;
	/* The trigger is on (set-state); changed under the buffer's mlock. */
	bool trig_on;
	/* Adds SDR to every CNTL2 write; never set in this build (spec). */
	bool low_noise;
	/* The buffered record: 8 data bytes, then the s64 timestamp. */
	u8 scan[AK09915_SCAN_LEN] __aligned(8);
};

static u32 ak09915_period(struct ak09915_data *data)
{
	unsigned long flags;
	u32 p;

	spin_lock_irqsave(&data->period_lock, flags);
	p = data->period_ns;
	spin_unlock_irqrestore(&data->period_lock, flags);
	return p;
}

/* Write a mode to CNTL2; power-down is followed by 100-200 us. */
static int ak09915_set_mode(struct ak09915_data *data, u8 mode)
{
	struct i2c_client *client = data->client;
	int ret;

	ret = i2c_smbus_write_byte_data(client, AK09915_REG_CNTL2,
					ak09915_cntl2(mode, data->low_noise));
	if (ret < 0) {
		dev_err(&client->dev, "set mode error\n");
		return ret;
	}
	if (mode == AK09915_MODE_POWERDOWN)
		usleep_range(100, 200);
	return 0;
}

/* One single measurement; *val gets the axis at the channel's address. */
static int ak09915_measure_axis(struct ak09915_data *data, u32 address,
				int *val)
{
	struct device *dev = &data->client->dev;
	int ret, i;

	ret = ak09915_set_mode(data, AK09915_MODE_SINGLE);
	if (ret)
		return ret;

	for (i = 0; i < AK09915_RAW_POLLS; i++) {
		msleep_interruptible(AK09915_RAW_POLL_MS);
		ret = i2c_smbus_read_byte_data(data->client, AK09915_REG_ST1);
		if (ret < 0) {
			dev_err(dev, "Error in reading ST1\n");
			return ret;
		}
		if (ak09915_drdy(ret))
			break;
	}
	if (i == AK09915_RAW_POLLS) {
		dev_err(dev, "conversion timeout happened\n");
		return -EIO;
	}

	ret = i2c_smbus_read_word_data(data->client,
				       ak09915_axis_reg(address));
	if (ret < 0) {
		dev_err(dev, "Read axis data fails\n");
		return ret;
	}
	*val = ak09915_raw_value(ret);

	/* Reading ST2 ends the data read; its value is not checked here. */
	ret = i2c_smbus_read_byte_data(data->client, AK09915_REG_ST2);
	if (ret < 0) {
		dev_err(dev, "Read st2 reg fails\n");
		return ret;
	}
	return 0;
}

static int ak09915_read_raw(struct iio_dev *indio_dev,
			    struct iio_chan_spec const *chan,
			    int *val, int *val2, long mask)
{
	struct ak09915_data *data = iio_priv(indio_dev);
	int ret;

	switch (mask) {
	case IIO_CHAN_INFO_RAW:
		mutex_lock(&indio_dev->mlock);
		if (iio_buffer_enabled(indio_dev)) {
			mutex_unlock(&indio_dev->mlock);
			return -EBUSY;
		}
		mutex_lock(&data->lock);
		ret = ak09915_measure_axis(data, chan->address, val);
		mutex_unlock(&data->lock);
		mutex_unlock(&indio_dev->mlock);
		return ret ? ret : IIO_VAL_INT;
	case IIO_CHAN_INFO_SCALE:
		*val = AK09915_SCALE_INT;
		*val2 = AK09915_SCALE_MICRO;
		return IIO_VAL_INT_PLUS_MICRO;
	default:
		return -EINVAL;
	}
}

static const struct iio_mount_matrix *
ak09915_get_mount_matrix(const struct iio_dev *indio_dev,
			 const struct iio_chan_spec *chan)
{
	struct ak09915_data *data = iio_priv(indio_dev);

	return &data->orientation;
}

static const struct iio_chan_spec_ext_info ak09915_ext_info[] = {
	IIO_MOUNT_MATRIX(IIO_SHARED_BY_DIR, ak09915_get_mount_matrix),
	{ }
};

#define AK09915_MAGN_CHANNEL(axis, index) {				\
	.type = IIO_MAGN,						\
	.modified = 1,							\
	.channel2 = IIO_MOD_##axis,					\
	.address = index,						\
	.scan_index = index,						\
	.scan_type = {							\
		.sign = 's',						\
		.realbits = 16,						\
		.storagebits = 16,					\
		.shift = 0,						\
		.endianness = IIO_LE,					\
	},								\
	.info_mask_separate = BIT(IIO_CHAN_INFO_RAW) |			\
			      BIT(IIO_CHAN_INFO_SCALE),			\
	.ext_info = ak09915_ext_info,					\
}

static const struct iio_chan_spec ak09915_channels[] = {
	AK09915_MAGN_CHANNEL(X, 0),
	AK09915_MAGN_CHANNEL(Y, 1),
	AK09915_MAGN_CHANNEL(Z, 2),
	IIO_CHAN_SOFT_TIMESTAMP(3),
};

static ssize_t ak09915_sampling_frequency_show(struct device *dev,
					       struct device_attribute *attr,
					       char *buf)
{
	struct ak09915_data *data = iio_priv(dev_to_iio_dev(dev));

	return sprintf(buf, "%u\n", ak09915_freq(ak09915_period(data)));
}

static ssize_t ak09915_sampling_frequency_store(struct device *dev,
						struct device_attribute *attr,
						const char *buf, size_t count)
{
	struct iio_dev *indio_dev = dev_to_iio_dev(dev);
	struct ak09915_data *data = iio_priv(indio_dev);
	unsigned long flags;
	u32 hz = 0, period;
	bool restart;
	int ret;

	ret = ak09915_freq_parse(kstrtouint(buf, 10, &hz), hz, &period);
	if (ret)
		return ret;

	mutex_lock(&indio_dev->mlock);
	/* Only a timer this driver started is stopped and restarted. */
	restart = iio_buffer_enabled(indio_dev) && data->trig_on;
	if (restart)
		hrtimer_cancel(&data->timer);
	spin_lock_irqsave(&data->period_lock, flags);
	data->period_ns = period;
	spin_unlock_irqrestore(&data->period_lock, flags);
	if (restart)
		hrtimer_start(&data->timer, ns_to_ktime(period),
			      HRTIMER_MODE_REL);
	mutex_unlock(&indio_dev->mlock);
	return count;
}

static ssize_t ak09915_reg_dump_show(struct device *dev,
				     struct device_attribute *attr, char *buf)
{
	struct iio_dev *indio_dev = dev_to_iio_dev(dev);
	struct ak09915_data *data = iio_priv(indio_dev);
	ssize_t len = 0;
	int i, ret;
	u8 v;

	mutex_lock(&indio_dev->mlock);
	if (iio_buffer_enabled(indio_dev)) {
		len = -EBUSY;
		goto out;
	}
	for (i = 0; i < AK09915_NUM_DUMP_REGS; i++) {
		ret = i2c_smbus_read_i2c_block_data(data->client,
						    ak09915_dump_regs[i], 1,
						    &v);
		if (ret != 1) {
			dev_err(&data->client->dev, "error reading reg\n");
			len = ret < 0 ? ret : -EIO;
			goto out;
		}
		len += sprintf(buf + len, AK09915_DUMP_FMT,
			       ak09915_dump_regs[i], v);
	}
out:
	mutex_unlock(&indio_dev->mlock);
	return len;
}

static IIO_DEV_ATTR_SAMP_FREQ(0644, ak09915_sampling_frequency_show,
			      ak09915_sampling_frequency_store);
static IIO_DEVICE_ATTR(debug_reg_dump, 0444, ak09915_reg_dump_show, NULL, 0);

static struct attribute *ak09915_attributes[] = {
	&iio_dev_attr_sampling_frequency.dev_attr.attr,
	&iio_dev_attr_debug_reg_dump.dev_attr.attr,
	NULL
};

static const struct attribute_group ak09915_attribute_group = {
	.attrs = ak09915_attributes,
};

static const struct iio_info ak09915_info = {
	.read_raw = ak09915_read_raw,
	.attrs = &ak09915_attribute_group,
};

/* The trigger's tick: one period from now (no catch-up), then poll. */
static enum hrtimer_restart ak09915_hrtimer_fn(struct hrtimer *timer)
{
	struct ak09915_data *data = container_of(timer, struct ak09915_data,
						 timer);

	hrtimer_forward_now(timer, ns_to_ktime(ak09915_period(data)));
	iio_trigger_poll(data->trig);
	return HRTIMER_RESTART;
}

static void ak09915_trig_start(struct ak09915_data *data)
{
	hrtimer_start(&data->timer, ns_to_ktime(ak09915_period(data)),
		      HRTIMER_MODE_REL);
}

/* Stop the timer, then power down; a mode-write error is only logged. */
static void ak09915_trig_stop(struct ak09915_data *data)
{
	hrtimer_cancel(&data->timer);
	mutex_lock(&data->lock);
	ak09915_set_mode(data, AK09915_MODE_POWERDOWN);
	mutex_unlock(&data->lock);
}

static int ak09915_trig_set_state(struct iio_trigger *trig, bool state)
{
	struct iio_dev *indio_dev = iio_trigger_get_drvdata(trig);
	struct ak09915_data *data = iio_priv(indio_dev);

	data->trig_on = state;
	if (state)
		ak09915_trig_start(data);
	else
		ak09915_trig_stop(data);
	return 0;
}

static const struct iio_trigger_ops ak09915_trigger_ops = {
	.set_trigger_state = ak09915_trig_set_state,
};

/* Top half: the sample's time, from CLOCK_BOOTTIME. */
static irqreturn_t ak09915_store_time(int irq, void *p)
{
	struct iio_poll_func *pf = p;

	pf->timestamp = ktime_get_boot_ns();
	return IRQ_WAKE_THREAD;
}

/* Bottom half: one buffered sample, or none (silently if not ready). */
static irqreturn_t ak09915_trigger_handler(int irq, void *p)
{
	struct iio_poll_func *pf = p;
	struct iio_dev *indio_dev = pf->indio_dev;
	struct ak09915_data *data = iio_priv(indio_dev);
	struct device *dev = &data->client->dev;
	int ret;

	mutex_lock(&data->lock);
	if (ak09915_set_mode(data, AK09915_MODE_SINGLE))
		goto done;
	usleep_range(4500, 5000);

	ret = i2c_smbus_read_byte_data(data->client, AK09915_REG_ST1);
	if (ret < 0) {
		dev_err(dev, "status read error %d\n", ret);
		goto done;
	}
	if (!ak09915_drdy(ret))
		goto done;

	ret = i2c_smbus_read_i2c_block_data(data->client, AK09915_REG_HXL,
					    AK09915_DATA_LEN, data->scan);
	if (ret != AK09915_DATA_LEN) {
		dev_err(dev, "data read error %d\n", ret < 0 ? ret : -EIO);
		goto done;
	}
	if (ak09915_overflow(data->scan[AK09915_DATA_LEN - 1]))
		dev_info(dev, "sensor overflow\n");

	ak09915_scan_fill(data->scan, data->scan, pf->timestamp);
	iio_push_to_buffers(indio_dev, data->scan);
done:
	mutex_unlock(&data->lock);
	iio_trigger_notify_done(indio_dev->trig);
	return IRQ_HANDLED;
}

static int ak09915_probe(struct i2c_client *client,
			 const struct i2c_device_id *id)
{
	struct device *dev = &client->dev;
	struct ak09915_data *data;
	struct iio_dev *indio_dev;
	struct iio_trigger *trig;
	u8 wia[2];
	int ret;

	indio_dev = iio_device_alloc(sizeof(*data));
	if (!indio_dev)
		return -ENOMEM;
	data = iio_priv(indio_dev);
	data->client = client;
	i2c_set_clientdata(client, indio_dev);
	indio_dev->dev.parent = dev;
	indio_dev->name = id ? id->name : client->name;
	indio_dev->channels = ak09915_channels;
	indio_dev->num_channels = ARRAY_SIZE(ak09915_channels);
	indio_dev->info = &ak09915_info;

	ret = i2c_smbus_read_i2c_block_data(client, AK09915_REG_WIA1,
					    sizeof(wia), wia);
	if (ret != sizeof(wia)) {
		dev_err(dev, "error reading WIA\n");
		ret = ret < 0 ? ret : -EIO;
		goto err_free;
	}
	dev_err(dev, "WIA %02x %02x\n", wia[0], wia[1]);
	if (!ak09915_wia_ok(wia[0], wia[1])) {
		dev_err(dev, "device ak09915 not found\n");
		ret = -ENODEV;
		goto err_free;
	}

	mutex_init(&data->lock);
	spin_lock_init(&data->period_lock);
	hrtimer_init(&data->timer, CLOCK_MONOTONIC, HRTIMER_MODE_REL);
	data->timer.function = ak09915_hrtimer_fn;
	data->period_ns = AK09915_DEFAULT_PERIOD_NS;

	ret = of_iio_read_mount_matrix(dev, "mount-matrix",
				       &data->orientation);
	if (ret)
		goto err_free;

	ret = iio_triggered_buffer_setup(indio_dev, ak09915_store_time,
					 ak09915_trigger_handler, NULL);
	if (ret) {
		dev_err(dev, "iio triggered buffer error %d\n", ret);
		goto err_free;
	}

	trig = iio_trigger_alloc("%s-hrtimer%d", indio_dev->name,
				 indio_dev->id);
	if (!trig) {
		dev_err(dev, "iio trigger alloc error\n");
		ret = -ENOMEM;
		goto err_buffer;
	}
	trig->dev.parent = dev;
	trig->ops = &ak09915_trigger_ops;
	iio_trigger_set_drvdata(trig, indio_dev);
	ret = iio_trigger_register(trig);
	if (ret) {
		dev_err(dev, "iio trigger register error %d\n", ret);
		goto err_trig_free;
	}
	data->trig = trig;
	/* The current trigger from the start; freeing the device drops it. */
	indio_dev->trig = iio_trigger_get(trig);

	ret = iio_device_register(indio_dev);
	if (ret) {
		dev_err(dev, "iio device register error %d\n", ret);
		goto err_trig_unregister;
	}
	return 0;

err_trig_unregister:
	iio_trigger_unregister(trig);
err_trig_free:
	iio_trigger_free(trig);
err_buffer:
	iio_triggered_buffer_cleanup(indio_dev);
err_free:
	iio_device_free(indio_dev);
	return ret;
}

static int ak09915_remove(struct i2c_client *client)
{
	struct iio_dev *indio_dev = i2c_get_clientdata(client);
	struct ak09915_data *data = iio_priv(indio_dev);

	/* Unregistering disables a running buffer: the trigger stops. */
	iio_device_unregister(indio_dev);
	iio_trigger_unregister(data->trig);
	iio_trigger_free(data->trig);
	iio_triggered_buffer_cleanup(indio_dev);
	iio_device_free(indio_dev);
	return 0;
}

static int __maybe_unused ak09915_suspend(struct device *dev)
{
	struct iio_dev *indio_dev = i2c_get_clientdata(to_i2c_client(dev));
	struct ak09915_data *data = iio_priv(indio_dev);

	mutex_lock(&indio_dev->mlock);
	if (iio_buffer_enabled(indio_dev) && data->trig_on)
		ak09915_trig_stop(data);
	mutex_unlock(&indio_dev->mlock);
	return 0;
}

static int __maybe_unused ak09915_resume(struct device *dev)
{
	struct iio_dev *indio_dev = i2c_get_clientdata(to_i2c_client(dev));
	struct ak09915_data *data = iio_priv(indio_dev);

	mutex_lock(&indio_dev->mlock);
	if (iio_buffer_enabled(indio_dev) && data->trig_on)
		ak09915_trig_start(data);
	mutex_unlock(&indio_dev->mlock);
	return 0;
}

/* The same pair in the system-sleep and runtime slots (spec). */
static UNIVERSAL_DEV_PM_OPS(ak09915_pm_ops, ak09915_suspend, ak09915_resume,
			    NULL);

static const struct i2c_device_id ak09915_id[] = {
	{ "ak09915", 0 },
	{ }
};
MODULE_DEVICE_TABLE(i2c, ak09915_id);

static const struct of_device_id ak09915_of_match[] = {
	{ .compatible = "asahi-kasei,ak09915" },
	{ }
};
MODULE_DEVICE_TABLE(of, ak09915_of_match);

static struct i2c_driver ak09915_driver = {
	.driver = {
		.name = "ak09915",
		.of_match_table = ak09915_of_match,
		.pm = &ak09915_pm_ops,
	},
	.probe = ak09915_probe,
	.remove = ak09915_remove,
	.id_table = ak09915_id,
};
module_i2c_driver(ak09915_driver);

MODULE_DESCRIPTION("AK09915 Compass driver");
MODULE_AUTHOR("seestar-os");
MODULE_LICENSE("GPL");
