// SPDX-License-Identifier: GPL-2.0-only
/* Pixel 2 modem boot data. Layout from HTC's wahoo htc_radio_smem driver. */
#include <linux/io.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/slab.h>
#include <linux/soc/qcom/smem.h>

#define SMEM_ID_VENDOR0		134
#define HTC_RADIO_SMEM_VERSION	0x20170119

struct walleye_radio_info {
	__le32 version;
	__le32 size;
	__le32 pid;
	__le32 run_mode;
	u8 rom_version[16];
	u8 sku_id[48];
	__le32 factory_reset;
	__le32 debug_flags;
	u8 reserved[1960];
};

static_assert(sizeof(struct walleye_radio_info) == 2048);

static int walleye_read_radio_info(struct device_node *np,
				   struct walleye_radio_info *info)
{
	u32 pid, flags, mode, reset;

	if (of_property_read_u32(np, "htc_smem_pid", &pid) ||
	    of_property_read_u32(np, "htc_smem_radio_dbg_flag", &flags) ||
	    of_property_read_u32(np, "htc_smem_app_run_mode", &mode) ||
	    of_property_read_u32(np, "htc_smem_factory_reset", &reset))
		return -EINVAL;
	/* Only a normal consumer boot is supported. */
	if (mode || reset)
		return -EOPNOTSUPP;
	if (of_property_count_u8_elems(np, "htc_rom_ver") != sizeof(info->rom_version) ||
	    of_property_count_u8_elems(np, "sku_id") != sizeof(info->sku_id) ||
	    of_property_read_u8_array(np, "htc_rom_ver", info->rom_version,
				      sizeof(info->rom_version)) ||
	    of_property_read_u8_array(np, "sku_id", info->sku_id, sizeof(info->sku_id)))
		return -EINVAL;

	info->version = cpu_to_le32(HTC_RADIO_SMEM_VERSION);
	info->size = cpu_to_le32(sizeof(*info));
	info->pid = cpu_to_le32(pid);
	info->debug_flags = cpu_to_le32(flags);
	return 0;
}

static int walleye_radio_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct walleye_radio_info *info;
	struct device_node *np;
	void *shared;
	size_t size;
	int ret;

	if (!of_machine_is_compatible("google,walleye"))
		return -ENODEV;
	info = devm_kzalloc(dev, sizeof(*info), GFP_KERNEL);
	if (!info)
		return -ENOMEM;
	np = of_find_node_by_path("/chosen/radio");
	if (!np)
		return dev_err_probe(dev, -ENOENT, "missing bootloader radio data\n");
	ret = walleye_read_radio_info(np, info);
	of_node_put(np);
	if (ret)
		return dev_err_probe(dev, ret, "invalid bootloader radio data\n");

	ret = qcom_smem_alloc(QCOM_SMEM_HOST_ANY, SMEM_ID_VENDOR0, sizeof(*info));
	if (ret && ret != -EEXIST)
		return dev_err_probe(dev, ret, "cannot allocate radio SMEM\n");
	shared = qcom_smem_get(QCOM_SMEM_HOST_ANY, SMEM_ID_VENDOR0, &size);
	if (IS_ERR(shared))
		return dev_err_probe(dev, PTR_ERR(shared), "cannot map radio SMEM\n");
	if (size != sizeof(*info))
		return dev_err_probe(dev, -EINVAL, "unexpected radio SMEM size: %zu\n", size);
	memcpy_toio((void __iomem *)shared, info, sizeof(*info));
	wmb();
	dev_info(dev, "published normal-boot radio board data\n");
	return 0;
}

static const struct of_device_id walleye_radio_match[] = {
	{ .compatible = "htc,htc_radio_smem" },
	{}
};
MODULE_DEVICE_TABLE(of, walleye_radio_match);

static struct platform_driver walleye_radio_driver = {
	.probe = walleye_radio_probe,
	.driver = {
		.name = "walleye-radio-smem",
		.of_match_table = walleye_radio_match,
	},
};
module_platform_driver(walleye_radio_driver);

MODULE_DESCRIPTION("Google Pixel 2 modem board data");
MODULE_LICENSE("GPL");
