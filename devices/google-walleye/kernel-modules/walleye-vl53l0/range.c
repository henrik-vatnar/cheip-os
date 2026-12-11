// SPDX-License-Identifier: GPL-2.0-only
#include <linux/delay.h>
#include <linux/gpio/consumer.h>
#include <linux/i2c.h>
#include <linux/iio/iio.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/regulator/consumer.h>
#include <linux/unaligned.h>
#include "vl53l0_api.h"

VL53L0_Error VL53L0_WriteMulti(VL53L0_DEV dev, u8 index, u8 *bytes, u32 count)
{
	return regmap_bulk_write(dev->map, index, bytes, count) ?
		VL53L0_ERROR_CONTROL_INTERFACE : VL53L0_ERROR_NONE;
}

VL53L0_Error VL53L0_ReadMulti(VL53L0_DEV dev, u8 index, u8 *bytes, u32 count)
{
	return regmap_bulk_read(dev->map, index, bytes, count) ?
		VL53L0_ERROR_CONTROL_INTERFACE : VL53L0_ERROR_NONE;
}

VL53L0_Error VL53L0_WrByte(VL53L0_DEV dev, u8 index, u8 value)
{
	return VL53L0_WriteMulti(dev, index, &value, 1);
}

VL53L0_Error VL53L0_RdByte(VL53L0_DEV dev, u8 index, u8 *value)
{
	return VL53L0_ReadMulti(dev, index, value, 1);
}

VL53L0_Error VL53L0_WrWord(VL53L0_DEV dev, u8 index, u16 value)
{
	__be16 encoded = cpu_to_be16(value);

	return VL53L0_WriteMulti(dev, index, (u8 *)&encoded, sizeof(encoded));
}

VL53L0_Error VL53L0_RdWord(VL53L0_DEV dev, u8 index, u16 *value)
{
	__be16 encoded;
	int ret = VL53L0_ReadMulti(dev, index, (u8 *)&encoded, sizeof(encoded));

	if (!ret)
		*value = be16_to_cpu(encoded);
	return ret;
}

VL53L0_Error VL53L0_WrDWord(VL53L0_DEV dev, u8 index, u32 value)
{
	__be32 encoded = cpu_to_be32(value);

	return VL53L0_WriteMulti(dev, index, (u8 *)&encoded, sizeof(encoded));
}

VL53L0_Error VL53L0_RdDWord(VL53L0_DEV dev, u8 index, u32 *value)
{
	__be32 encoded;
	int ret = VL53L0_ReadMulti(dev, index, (u8 *)&encoded, sizeof(encoded));

	if (!ret)
		*value = be32_to_cpu(encoded);
	return ret;
}

VL53L0_Error VL53L0_UpdateByte(VL53L0_DEV dev, u8 index, u8 keep, u8 set)
{
	return regmap_update_bits(dev->map, index, (u8)~keep | set, set) ?
		VL53L0_ERROR_CONTROL_INTERFACE : VL53L0_ERROR_NONE;
}

VL53L0_Error VL53L0_PollingDelay(VL53L0_DEV dev)
{
	usleep_range(1000, 2000);
	return 0;
}

static int range_init(VL53L0_DEV dev)
{
	struct device_node *np;
	const u8 *cal;
	u8 vhv, phase, aperture;
	u32 count;
	u16 xtalk;
	int size, ret;

	ret = VL53L0_DataInit(dev);
	if (!ret)
		ret = VL53L0_StaticInit(dev);
	if (!ret)
		ret = VL53L0_PerformRefCalibration(dev, &vhv, &phase);
	if (ret)
		return ret;
	np = of_find_node_by_path("/calibration_data");
	cal = of_get_property(np, "gyro_flash", &size);
	if (cal && size >= 108 && cal[101] <= 1 && cal[102] > 0 && cal[102] <= 48)
		ret = VL53L0_SetReferenceSpads(dev, cal[102], cal[101]);
	else
		ret = VL53L0_PerformRefSpadManagement(dev, &count, &aperture);
	if (cal && size >= 108 && !ret) {
		if (cal[103])
			ret = VL53L0_SetOffsetCalibrationDataMicroMeter(dev, (s8)cal[103] * 1000);
		xtalk = get_unaligned_le16(cal + 106);
		if (!ret && xtalk)
			ret = VL53L0_SetXTalkCompensationRateMegaCps(dev, xtalk);
		if (!ret && xtalk)
			ret = VL53L0_SetXTalkCompensationEnable(dev, 1);
	}
	of_node_put(np);
	if (!ret)
		ret = VL53L0_SetWrapAroundCheckEnable(dev, 1);
	return ret;
}

static int range_read(struct iio_dev *iio, const struct iio_chan_spec *chan,
		      int *val, int *val2, long info)
{
	VL53L0_DEV dev = iio_priv(iio);
	VL53L0_RangingMeasurementData_t result = {};
	int ret;

	if (info == IIO_CHAN_INFO_SCALE) {
		*val = 0;
		*val2 = 1000;
		return IIO_VAL_INT_PLUS_MICRO;
	}
	if (info != IIO_CHAN_INFO_RAW)
		return -EINVAL;
	mutex_lock(&dev->lock);
	ret = VL53L0_PerformSingleRangingMeasurement(dev, &result);
	mutex_unlock(&dev->lock);
	if (ret)
		return -EIO;
	if (result.RangeStatus) {
		dev_dbg(&iio->dev, "range status %u\n", result.RangeStatus);
		return -ENODATA;
	}
	*val = result.RangeMilliMeter;
	return IIO_VAL_INT;
}

static const struct iio_info range_info = { .read_raw = range_read };
static const struct iio_chan_spec channel = {
	.type = IIO_DISTANCE,
	.info_mask_separate = BIT(IIO_CHAN_INFO_RAW) | BIT(IIO_CHAN_INFO_SCALE),
};
static const struct regmap_config config = { .reg_bits = 8, .val_bits = 8 };

static void assert_reset(void *gpio)
{
	gpiod_set_value_cansleep(gpio, 1);
}

static int range_probe(struct i2c_client *client)
{
	struct device *dev = &client->dev;
	struct gpio_desc *reset;
	struct iio_dev *iio;
	VL53L0_DEV range;
	unsigned int id, rev;
	int ret;

	iio = devm_iio_device_alloc(dev, sizeof(*range));
	if (!iio)
		return -ENOMEM;
	range = iio_priv(iio);
	mutex_init(&range->lock);
	range->map = devm_regmap_init_i2c(client, &config);
	if (IS_ERR(range->map))
		return PTR_ERR(range->map);
	reset = devm_gpiod_get(dev, "reset", GPIOD_OUT_HIGH);
	if (IS_ERR(reset))
		return dev_err_probe(dev, PTR_ERR(reset), "XSHUT\n");
	ret = devm_regulator_get_enable(dev, "vio");
	if (!ret)
		ret = devm_regulator_get_enable(dev, "vdd");
	if (ret)
		return dev_err_probe(dev, ret, "range supplies\n");
	gpiod_set_value_cansleep(reset, 0);
	ret = devm_add_action_or_reset(dev, assert_reset, reset);
	if (ret)
		return ret;
	usleep_range(3200, 5000);
	ret = regmap_read(range->map, 0xc0, &id);
	if (!ret)
		ret = regmap_read(range->map, 0xc2, &rev);
	if (ret)
		return ret;
	if (id != 0xee || rev >> 4 != 1)
		return dev_err_probe(dev, -ENODEV, "unsupported model/revision %02x/%02x\n", id, rev);
	ret = range_init(range);
	if (ret)
		return dev_err_probe(dev, -EIO, "ST initialization status %d\n", ret);
	iio->name = "walleye-vl53l0";
	iio->modes = INDIO_DIRECT_MODE;
	iio->info = &range_info;
	iio->channels = &channel;
	iio->num_channels = 1;
	return devm_iio_device_register(dev, iio);
}

static const struct of_device_id range_ids[] = {
	{ .compatible = "google,walleye-vl53l0" }, {}
};
MODULE_DEVICE_TABLE(of, range_ids);
static struct i2c_driver range_driver = {
	.driver = { .name = "walleye-vl53l0", .of_match_table = range_ids },
	.probe = range_probe,
};
module_i2c_driver(range_driver);
MODULE_LICENSE("GPL");
