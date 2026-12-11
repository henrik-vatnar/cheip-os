// SPDX-License-Identifier: GPL-2.0-only
#include <linux/init.h>
#include <linux/module.h>
#include <linux/of.h>

extern const u8 __dtbo_links_begin[], __dtbo_links_end[];

static int __init walleye_voice_board_init(void)
{
	struct device_node *node;
	int id = 0, ret;

	if (!of_machine_is_compatible("google,walleye"))
		return -ENODEV;
	node = of_find_compatible_node(NULL, NULL, "qcom,q6voice-dais");
	if (node) {
		of_node_put(node);
		return 0;
	}

	ret = of_overlay_fdt_apply(__dtbo_links_begin,
				   __dtbo_links_end - __dtbo_links_begin,
				   &id, NULL);
	if (ret && id > 0)
		of_overlay_remove(&id);
	return ret;
}
module_init(walleye_voice_board_init);

/* The APR and sound drivers retain these nodes until reboot. */
MODULE_DESCRIPTION("Voice links for the pinned Pixel 2 device tree");
MODULE_LICENSE("GPL");
