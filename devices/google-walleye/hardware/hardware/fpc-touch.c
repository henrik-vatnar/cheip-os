/* Walleye FPC1075 presence test. The signed app owns the SPI controller.
 * Run after loading fpctzappfingerprint, with the board's TLMM gpiochip.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <linux/gpio.h>
#include <linux/tee.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

enum sensor_command {
	INIT = 0, WAIT_FINGER_DOWN_SETUP = 3, IDLE = 5
};
enum { BLOCK = 64, PAGE_BYTES = 4096, IRQ_LINE = 86, RESET_LINE = 128 };

struct page {
	uint32_t *words;
	int id;
};

struct reader {
	int fd;
	uint32_t session;
	struct page message, body;
};

static void fail(const char *what)
{
	perror(what);
	exit(1);
}

static struct page alloc_page(int fd)
{
	struct tee_ioctl_shm_alloc_data alloc = { .size = PAGE_BYTES };
	int memfd = ioctl(fd, TEE_IOC_SHM_ALLOC, &alloc);
	if (memfd < 0)
		fail("TEE_IOC_SHM_ALLOC");
	void *map = mmap(NULL, PAGE_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, memfd, 0);
	close(memfd);
	if (map == MAP_FAILED)
		fail("mmap shared buffer");
	return (struct page){ .words = map, .id = alloc.id };
}

static struct reader open_reader(void)
{
	static const char name[] = "fpctzappfingerprint";
	struct reader r = { .fd = open("/dev/tee0", O_RDWR | O_CLOEXEC) };
	struct tee_ioctl_version_data version;
	if (r.fd < 0 || ioctl(r.fd, TEE_IOC_VERSION, &version) < 0)
		fail("open TEE client");
	if (version.impl_id != 5) {
		fputs("Expected QSEECom on /dev/tee0\n", stderr);
		exit(1);
	}
	r.message = alloc_page(r.fd);
	r.body = alloc_page(r.fd);
	memcpy(r.message.words, name, sizeof(name));
	uint8_t storage[sizeof(struct tee_ioctl_open_session_arg) + sizeof(struct tee_ioctl_param)]
		__attribute__((aligned(8))) = {0};
	struct tee_ioctl_open_session_arg *request = (void *)storage;
	request->num_params = 1;
	request->params[0] = (struct tee_ioctl_param){
		.attr = TEE_IOCTL_PARAM_ATTR_TYPE_MEMREF_INPUT, .b = sizeof(name), .c = r.message.id
	};
	struct tee_ioctl_buf_data buf = { .buf_ptr = (uintptr_t)storage, .buf_len = sizeof(storage) };
	if (ioctl(r.fd, TEE_IOC_OPEN_SESSION, &buf) < 0)
		fail("attach fingerprint reader");
	if (request->ret) {
		fprintf(stderr, "Attach returned %u\n", request->ret);
		exit(1);
	}
	r.session = request->session;
	return r;
}

/* The Pixel HAL uses two 64-byte blocks and a page-rounded sensor request.
 * The TEE driver fills the 4-byte shared-buffer reference at byte 4.
 */
static int transfer(struct reader *r, const char *stage)
{
	uint8_t storage[sizeof(struct tee_ioctl_invoke_arg) + 4 * sizeof(struct tee_ioctl_param)]
		__attribute__((aligned(8))) = {0};
	struct tee_ioctl_invoke_arg *request = (void *)storage;
	request->session = r->session;
	request->num_params = 4;
	const struct tee_ioctl_param params[] = {
			{ .attr = TEE_IOCTL_PARAM_ATTR_TYPE_MEMREF_INPUT, .b = BLOCK, .c = r->message.id },
			{ .attr = TEE_IOCTL_PARAM_ATTR_TYPE_MEMREF_OUTPUT, .a = BLOCK, .b = BLOCK, .c = r->message.id },
			{ .attr = TEE_IOCTL_PARAM_ATTR_TYPE_VALUE_INPUT, .a = 4, .b = 4 },
			{ .attr = TEE_IOCTL_PARAM_ATTR_TYPE_MEMREF_INOUT, .b = PAGE_BYTES, .c = r->body.id },
	};
	memcpy(request->params, params, sizeof(params));
	struct tee_ioctl_buf_data buf = { .buf_ptr = (uintptr_t)storage, .buf_len = sizeof(storage) };
	memset(r->message.words, 0, 2 * BLOCK);
	r->message.words[0] = PAGE_BYTES;
	if (ioctl(r->fd, TEE_IOC_INVOKE, &buf) < 0) {
		perror(stage);
		return -1;
	}
	int32_t outer = r->message.words[BLOCK / sizeof(uint32_t)];
	int32_t status = r->body.words[2];
	printf("stage=%s tee=%u transfer=%d sensor=%d\n", stage, request->ret, outer, status);
	return request->ret || outer || status ? -1 : 0;
}

static int sensor(struct reader *r, enum sensor_command command, const char *stage)
{
	memset(r->body.words, 0, PAGE_BYTES);
	r->body.words[0] = 10;
	r->body.words[1] = command;
	return transfer(r, stage);
}

/* The Pixel's preEnroll and postEnroll both request a fresh challenge.
 * Check the lifecycle without enrolling, printing a nonce, or persisting it. */
static int rotate_challenge(struct reader *r, const char *stage, uint64_t *nonce)
{
	memset(r->body.words, 0, PAGE_BYTES);
	r->body.words[0] = 3;
	r->body.words[1] = 2;
	if (transfer(r, stage))
		return -1;
	memcpy(nonce, r->body.words + 4, sizeof(*nonce));
	memset(r->body.words, 0, PAGE_BYTES);
	return 0;
}

static int check_challenge(struct reader *r)
{
	uint64_t first, next;
	if (rotate_challenge(r, "pre-enroll", &first) ||
	    rotate_challenge(r, "post-enroll", &next))
		return 1;
	if (!first || !next || first == next) {
		fputs("Expected two distinct nonzero enrollment challenges\n", stderr);
		return 1;
	}
	puts("event=challenge-rotated");
	return 0;
}

/* Enumeration on a fresh, RAM-only signed-app instance. Do not expose IDs
 * from a populated store until a Cheip user namespace has been selected. */
static int check_empty_store(struct reader *r)
{
	memset(r->body.words, 0, PAGE_BYTES);
	r->body.words[0] = 11;
	r->body.words[1] = 7;
	r->body.words[3] = 5; /* number of slots supplied by the Pixel HAL */
	if (transfer(r, "enumerate"))
		return 1;
	if (r->body.words[3] != 0) {
		fputs("Cannot list a populated fingerprint store without a selected user\n", stderr);
		return 1;
	}
	puts("event=empty-template-store");
	return 0;
}

static int request_line(int chip, unsigned offset, uint64_t flags)
{
	struct gpio_v2_line_request req = {
		.offsets = { offset }, .consumer = "walleye-fpc-touch", .num_lines = 1,
		.config.flags = flags,
	};
	if (ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &req) < 0)
		fail("request FPC GPIO");
	return req.fd;
}

static int irq_level(int irq)
{
	struct gpio_v2_line_values v = { .mask = 1 };
	if (ioctl(irq, GPIO_V2_LINE_GET_VALUES_IOCTL, &v) < 0)
		fail("read IRQ");
	return v.bits & 1;
}

static int edge_pending(int irq, int ms)
{
	struct pollfd p = { .fd = irq, .events = POLLIN };
	int rc = poll(&p, 1, ms);
	if (rc < 0 || (rc && !(p.revents & POLLIN)))
		fail("wait for GPIO event");
	return rc;
}

static struct gpio_v2_line_event read_edge(int irq)
{
	struct gpio_v2_line_event event;
	if (read(irq, &event, sizeof(event)) != sizeof(event))
		fail("read GPIO edge");
	return event;
}

static uint64_t monotonic_ns(void)
{
	struct timespec ts;
	if (clock_gettime(CLOCK_MONOTONIC, &ts))
		fail("clock_gettime");
	return (uint64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static int wait_for_touch(struct reader *r, int irq)
{
	/* The stock capture loop has a preliminary IRQ wait. For a presence
	 * test, enter wait_finger_down_setup directly after sensor init. */
	if (sensor(r, WAIT_FINGER_DOWN_SETUP, "arm"))
		return 1;
	while (edge_pending(irq, 0)) {
		struct gpio_v2_line_event event = read_edge(irq);
		printf("event=setup-edge rising=%d monotonic_ns=%" PRIu64 "\n",
		       event.id == GPIO_V2_LINE_EVENT_RISING_EDGE, (uint64_t)event.timestamp_ns);
	}
	printf("event=post-setup irq=%d\n", irq_level(irq));
	if (irq_level(irq) || edge_pending(irq, 2500) || irq_level(irq)) {
		puts("IRQ not quiet after arming");
		return 1;
	}
	uint64_t ready = monotonic_ns();
	printf("event=armed irq=0 quiet_ms=2500 monotonic_ns=%" PRIu64 "\n", ready);
	if (!edge_pending(irq, 120000)) {
		puts("event=no-touch timeout_s=120");
		return 1;
	}
	struct gpio_v2_line_event event = read_edge(irq);
	printf("event=irq offset=%u rising=%d level=%d monotonic_ns=%" PRIu64 "\n",
	       event.offset, event.id == GPIO_V2_LINE_EVENT_RISING_EDGE, irq_level(irq),
	       (uint64_t)event.timestamp_ns);
	return !(event.offset == IRQ_LINE && event.id == GPIO_V2_LINE_EVENT_RISING_EDGE &&
		 event.timestamp_ns > ready);
}

static int touch_session(struct reader *r, const char *gpiochip)
{
	int chip = open(gpiochip, O_RDONLY | O_CLOEXEC);
	if (chip < 0)
		fail("open TLMM");
	int irq = request_line(chip, IRQ_LINE, GPIO_V2_LINE_FLAG_INPUT | GPIO_V2_LINE_FLAG_BIAS_PULL_DOWN |
			       GPIO_V2_LINE_FLAG_EDGE_RISING | GPIO_V2_LINE_FLAG_EDGE_FALLING);
	int reset = request_line(chip, RESET_LINE, GPIO_V2_LINE_FLAG_OUTPUT);
	struct gpio_v2_line_values released = { .mask = 1, .bits = 1 };
	usleep(6000);
	if (ioctl(reset, GPIO_V2_LINE_SET_VALUES_IOCTL, &released) < 0)
		fail("release reset");
	usleep(6000);
	printf("event=reset-released irq=%d\n", irq_level(irq));
	while (edge_pending(irq, 0))
		read_edge(irq);
	int rc = 1;
	if (!sensor(r, INIT, "init")) {
		printf("event=initialized irq=%d\n", irq_level(irq));
		rc = wait_for_touch(r, irq);
		if (sensor(r, IDLE, "return-idle"))
			rc = 1;
	}
	close(reset);
	close(irq);
	close(chip);
	return rc;
}

int main(int argc, char **argv)
{
	if (argc != 2) {
		fprintf(stderr, "usage: fpc-touch WALLEYE_TLMM_GPIOCHIP | --probe | --check-empty-store | --check-enroll-challenge\n");
		return 2;
	}
	setvbuf(stdout, NULL, _IOLBF, 0);
	struct reader r = open_reader();
	int rc = 0;
	if (!strcmp(argv[1], "--check-enroll-challenge"))
		rc = check_challenge(&r);
	else if (!strcmp(argv[1], "--check-empty-store"))
		rc = check_empty_store(&r);
	else if (strcmp(argv[1], "--probe"))
		rc = touch_session(&r, argv[1]);
	struct tee_ioctl_close_session_arg close_arg = { .session = r.session };
	if (ioctl(r.fd, TEE_IOC_CLOSE_SESSION, &close_arg) < 0)
		fail("close fingerprint session");
	munmap(r.message.words, PAGE_BYTES);
	munmap(r.body.words, PAGE_BYTES);
	close(r.fd);
	return rc;
}
