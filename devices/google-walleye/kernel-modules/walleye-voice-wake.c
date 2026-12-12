// SPDX-License-Identifier: GPL-2.0-only
/* Pixel 2 RAM trial: let a mobile-terminated QMI call wake s2idle. */
#include <linux/device.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/pm_wakeup.h>
#include <linux/slab.h>
#include <linux/soc/qcom/qmi.h>
#include <linux/soc/qcom/qrtr.h>

#define VOICE_INDICATION_REGISTER	0x0003
#define VOICE_ALL_CALL_STATUS		0x002e
#define VOICE_CALL_INCOMING		0x02
#define VOICE_CALL_WAITING		0x07
#define VOICE_MOBILE_TERMINATED		0x02
#define MAX_CALLS			32

struct voice_listener {
	struct qmi_handle qmi;
	struct qrtr_device *service;
};

/* Call Information TLV from VOICE All Call Status; ignore optional TLVs. */
struct voice_call {
	u8 id, state, type, direction, mode, multipart, als;
};

struct call_info {
	u32 count;
	struct voice_call calls[MAX_CALLS];
};

static const struct qmi_elem_info call_fields[] = {
	{ .data_type = QMI_UNSIGNED_1_BYTE, .elem_len = sizeof(struct voice_call),
	  .elem_size = sizeof(u8), .array_type = STATIC_ARRAY },
	{}
};

static const struct qmi_elem_info call_info_fields[] = {
	{ .data_type = QMI_DATA_LEN, .elem_len = 1, .elem_size = sizeof(u8),
	  .tlv_type = 0x01, .offset = offsetof(struct call_info, count) },
	{ .data_type = QMI_STRUCT, .elem_len = MAX_CALLS,
	  .elem_size = sizeof(struct voice_call), .array_type = VAR_LEN_ARRAY,
	  .tlv_type = 0x01, .offset = offsetof(struct call_info, calls),
	  .ei_array = call_fields },
	{}
};

static void call_status(struct qmi_handle *qmi, struct sockaddr_qrtr *sender,
			struct qmi_txn *txn, const void *decoded)
{
	struct voice_listener *listener = container_of(qmi, struct voice_listener, qmi);
	struct qrtr_device *service = listener->service;
	const struct call_info *info = decoded;
	unsigned int i;

	if (sender->sq_node != service->node || sender->sq_port != service->port)
		return;

	for (i = 0; i < info->count; i++) {
		const struct voice_call *call = &info->calls[i];

		/* Only mobile-terminated calls, either incoming or waiting. */
		if (call->direction == VOICE_MOBILE_TERMINATED &&
		    (call->state == VOICE_CALL_INCOMING || call->state == VOICE_CALL_WAITING) &&
		    device_may_wakeup(&service->dev)) {
			pm_wakeup_dev_event(&service->dev, 1500, true);
			dev_info_ratelimited(&service->dev, "incoming call requested wake\n");
			break;
		}
	}
}

static const struct qmi_msg_handler handlers[] = {
	{ .type = QMI_INDICATION, .msg_id = VOICE_ALL_CALL_STATUS,
	  .ei = call_info_fields, .decoded_size = sizeof(struct call_info),
	  .fn = call_status },
	{}
};

/* Register a separate receive-only client, leaving ModemManager subscribed. */
static const struct qmi_elem_info notify_request[] = {
	{ .data_type = QMI_UNSIGNED_1_BYTE, .elem_len = 1,
	  .elem_size = sizeof(u8), .tlv_type = 0x13 },
	{}
};

static const struct qmi_elem_info notify_response[] = {
	{ .data_type = QMI_STRUCT, .elem_len = 1,
	  .elem_size = sizeof(struct qmi_response_type_v01), .tlv_type = 0x02,
	  .ei_array = qmi_response_type_v01_ei },
	{}
};

static int voice_probe(struct qrtr_device *service)
{
	struct device *dev = &service->dev;
	struct sockaddr_qrtr server = { .sq_family = AF_QIPCRTR,
		.sq_node = service->node, .sq_port = service->port };
	struct qmi_response_type_v01 response = { .result = QMI_RESULT_FAILURE_V01 };
	struct voice_listener *listener;
	struct qmi_txn txn;
	const u8 enable = 1;
	int ret;

	if (!of_machine_is_compatible("google,walleye"))
		return -ENODEV;
	listener = devm_kzalloc(dev, sizeof(*listener), GFP_KERNEL);
	if (!listener)
		return -ENOMEM;
	listener->service = service;
	ret = qmi_handle_init(&listener->qmi, 4096, NULL, handlers);
	if (ret)
		return ret;
	ret = qmi_txn_init(&listener->qmi, &txn, notify_response, &response);
	if (ret)
		goto release;
	ret = qmi_send_request(&listener->qmi, &server, &txn, VOICE_INDICATION_REGISTER,
			       4, notify_request, &enable);
	if (ret < 0) {
		qmi_txn_cancel(&txn);
		goto release;
	}
	ret = qmi_txn_wait(&txn, msecs_to_jiffies(3000));
	if (ret < 0)
		goto release;
	if (response.result != QMI_RESULT_SUCCESS_V01) {
		dev_err(dev, "call notification registration rejected: %u\n", response.error);
		ret = -EREMOTEIO;
		goto release;
	}
	ret = device_init_wakeup(dev, true);
	if (ret)
		goto release;
	dev_set_drvdata(dev, listener);
	dev_info(dev, "registered for call notifications\n");
	return 0;
release:
	qmi_handle_release(&listener->qmi);
	return ret;
}

static void voice_remove(struct qrtr_device *service)
{
	struct voice_listener *listener = dev_get_drvdata(&service->dev);

	qmi_handle_release(&listener->qmi);
	device_init_wakeup(&service->dev, false);
}

static const struct qrtr_device_id voice_ids[] = {
	{ .service = 9, .instance = QRTR_INSTANCE_CONST(2, 0) },
	{}
};

static struct qrtr_driver voice_driver = {
	.probe = voice_probe,
	.remove = voice_remove,
	.id_table = voice_ids,
	.driver.name = "walleye-voice-wake",
};
module_qrtr_driver(voice_driver);

MODULE_IMPORT_NS("QRTR");
MODULE_DESCRIPTION("Pixel 2 diagnostic QMI incoming call wake listener");
MODULE_LICENSE("GPL");
