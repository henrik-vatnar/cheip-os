// SPDX-License-Identifier: MIT
// Pixel 2 DMIC1 sometimes starts with advancing PCM pointers but constant samples.
#include <alsa/asoundlib.h>
#include <alsa/pcm_external.h>
#include <errno.h>
#include <poll.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/epoll.h>
#include <unistd.h>

enum { RATE = 48000, SETTLE = RATE / 8, CHECK_END = RATE / 4, MAX_RETRIES = 2 };

struct mic {
	snd_pcm_ioplug_t io;
	snd_pcm_t *source;
	snd_pcm_uframes_t position, boundary;
	uint8_t *ring;
	unsigned int frame_bytes;
	unsigned int seen, retries;
	uint8_t reference[3];
	bool checking;
};

static int open_source(struct mic *m)
{
	// Keep the app's poll descriptor valid when replacing the hardware handle.
	struct pollfd pfd;
	int r = snd_pcm_open(&m->source, "hw:GooglePixel2,1", SND_PCM_STREAM_CAPTURE,
			     SND_PCM_NONBLOCK);
	if (r < 0)
		return r;
	r = snd_pcm_poll_descriptors(m->source, &pfd, 1);
	if (r == 1) {
		struct epoll_event event = { .events = EPOLLIN, .data.fd = pfd.fd };
		if (epoll_ctl(m->io.poll_fd, EPOLL_CTL_ADD, pfd.fd, &event) == 0)
			return 0;
		r = -errno;
	}
	snd_pcm_close(m->source);
	m->source = NULL;
	return r < 0 ? r : -EINVAL;
}

static int configure(struct mic *m)
{
	snd_pcm_hw_params_t *p;
	snd_pcm_hw_params_alloca(&p);
	snd_pcm_uframes_t period = m->io.period_size;
	snd_pcm_uframes_t buffer = m->io.buffer_size;
	int r;
	if (!m->source && (r = open_source(m)) < 0)
		return r;
	r = snd_pcm_hw_params_any(m->source, p);
	if (r >= 0)
		r = snd_pcm_hw_params_set_access(m->source, p, SND_PCM_ACCESS_RW_INTERLEAVED);
	if (r >= 0)
		r = snd_pcm_hw_params_set_format(m->source, p, m->io.format);
	if (r >= 0)
		r = snd_pcm_hw_params_set_channels(m->source, p, 1);
	if (r >= 0)
		r = snd_pcm_hw_params_set_rate(m->source, p, RATE, 0);
	// Hardware periods are in multiples of 480 frames; 24-bit samples
	// occupy four bytes. The application's ring can have different periods.
	if (r >= 0)
		r = snd_pcm_hw_params_set_period_size_near(m->source, p, &period, NULL);
	if (r >= 0)
		r = snd_pcm_hw_params_set_buffer_size_near(m->source, p, &buffer);
	if (r < 0)
		return r;
	return snd_pcm_hw_params(m->source, p);
}

static int mic_hw_params(snd_pcm_ioplug_t *io, snd_pcm_hw_params_t *unused)
{
	(void)unused;
	return configure(io->private_data);
}

static int mic_hw_free(snd_pcm_ioplug_t *io)
{
	struct mic *m = io->private_data;
	return m->source ? snd_pcm_hw_free(m->source) : 0;
}

static int mic_sw_params(snd_pcm_ioplug_t *io, snd_pcm_sw_params_t *p)
{
	struct mic *m = io->private_data;
	return snd_pcm_sw_params_get_boundary(p, &m->boundary);
}

static int mic_prepare(snd_pcm_ioplug_t *io)
{
	struct mic *m = io->private_data;
	m->position = m->seen = m->retries = 0;
	m->checking = true;
	if (!m->source || snd_pcm_state(m->source) == SND_PCM_STATE_OPEN)
		return configure(m);
	snd_pcm_drop(m->source);
	return snd_pcm_prepare(m->source);
}

static int mic_start(snd_pcm_ioplug_t *io)
{
	struct mic *m = io->private_data;
	const snd_pcm_channel_area_t *areas = snd_pcm_ioplug_mmap_areas(io);
	m->frame_bytes = snd_pcm_format_physical_width(io->format) / 8;
	if (!areas || areas[0].first || areas[0].step != m->frame_bytes * 8 || !m->boundary)
		return -EINVAL;
	m->ring = areas[0].addr;
	return snd_pcm_start(m->source);
}

static int mic_stop(snd_pcm_ioplug_t *io)
{
	struct mic *m = io->private_data;
	return m->source ? snd_pcm_drop(m->source) : 0;
}

static int mic_pause(snd_pcm_ioplug_t *io, int enable)
{
	struct mic *m = io->private_data;
	return m->source ? snd_pcm_pause(m->source, enable) : -ENODEV;
}

static bool flat_start(struct mic *m, const uint8_t *samples, snd_pcm_uframes_t n)
{
	if (!m->checking)
		return false;
	size_t width = snd_pcm_format_width(m->io.format) / 8;
	for (snd_pcm_uframes_t i = 0; i < n; i++, m->seen++, samples += m->frame_bytes) {
		if (m->seen == SETTLE)
			memcpy(m->reference, samples, width);
		else if (m->seen > SETTLE && memcmp(samples, m->reference, width)) {
			m->checking = false;
			return false;
		}
		if (m->seen + 1 == CHECK_END) {
			m->seen = 0;
			m->checking = ++m->retries < MAX_RETRIES;
			return true;
		}
	}
	return false;
}

static snd_pcm_sframes_t mic_pointer(snd_pcm_ioplug_t *io)
{
	struct mic *m = io->private_data;
	if (io->state != SND_PCM_STATE_RUNNING)
		return m->position;
	if (!m->source)
		return -ENODEV;
	snd_pcm_sframes_t ready = snd_pcm_avail_update(m->source);
	if (ready < 0)
		return ready;
	snd_pcm_uframes_t pending = snd_pcm_ioplug_avail(io, m->position, io->appl_ptr);
	if (pending > io->buffer_size || (snd_pcm_uframes_t)ready > io->buffer_size - pending)
		return -EPIPE;
	// Pull into ALSA's application ring, preserving every available sample.
	while (ready > 0) {
		snd_pcm_uframes_t offset = m->position % io->buffer_size;
		snd_pcm_uframes_t count = io->buffer_size - offset;
		if (count > (snd_pcm_uframes_t)ready)
			count = ready;
		uint8_t *dst = m->ring + offset * m->frame_bytes;
		snd_pcm_sframes_t n = snd_pcm_readi(m->source, dst, count);
		if (n == -EAGAIN || n == -EINTR || !n)
			break;
		if (n < 0)
			return n;
		m->position = (m->position + n) % m->boundary;
		ready -= n;
		if (flat_start(m, dst, n)) {
			snd_pcm_close(m->source);
			m->source = NULL;
			int r = configure(m);
			if (r < 0 || (r = snd_pcm_start(m->source)) < 0)
				return r;
			break;
		}
	}
	return m->position;
}

static int mic_close(snd_pcm_ioplug_t *io)
{
	struct mic *m = io->private_data;
	if (m->source)
		snd_pcm_close(m->source);
	close(io->poll_fd);
	free(m);
	return 0;
}

static const snd_pcm_ioplug_callback_t callbacks = {
	.start = mic_start, .stop = mic_stop, .pointer = mic_pointer, .pause = mic_pause,
	.hw_params = mic_hw_params, .hw_free = mic_hw_free, .sw_params = mic_sw_params,
	.prepare = mic_prepare, .close = mic_close,
};

SND_PCM_PLUGIN_DEFINE_FUNC(walleye_mic)
{
	(void)root;
	(void)conf;
	if (stream != SND_PCM_STREAM_CAPTURE)
		return -EINVAL;
	struct mic *m = calloc(1, sizeof(*m));
	if (!m)
		return -ENOMEM;
	m->io.poll_fd = epoll_create1(EPOLL_CLOEXEC);
	if (m->io.poll_fd < 0) {
		int err = -errno;
		free(m);
		return err;
	}
	m->io.version = SND_PCM_IOPLUG_VERSION;
	m->io.name = "Pixel 2 built-in microphone";
	m->io.flags = SND_PCM_IOPLUG_FLAG_MONOTONIC | SND_PCM_IOPLUG_FLAG_BOUNDARY_WA;
	m->io.poll_events = POLLIN;
	m->io.mmap_rw = 1;
	m->io.callback = &callbacks;
	m->io.private_data = m;
	int r = open_source(m);
	if (r >= 0)
		r = snd_pcm_ioplug_create(&m->io, name, stream, mode);
	if (r < 0) {
		mic_close(&m->io);
		return r;
	}
	static const unsigned int access[] = { SND_PCM_ACCESS_RW_INTERLEAVED,
					       SND_PCM_ACCESS_MMAP_INTERLEAVED };
	static const unsigned int formats[] = { SND_PCM_FORMAT_S16_LE, SND_PCM_FORMAT_S24_LE };
	// Q6ASM capture: multiples of 480 frames, at most 4096 bytes per period.
	static const unsigned int bytes[] = { 960, 1920, 2880, 3840 };
	r = snd_pcm_ioplug_set_param_list(&m->io, SND_PCM_IOPLUG_HW_ACCESS, 2, access);
	if (r >= 0)
		r = snd_pcm_ioplug_set_param_list(&m->io, SND_PCM_IOPLUG_HW_FORMAT, 2, formats);
	if (r >= 0)
		r = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_CHANNELS, 1, 1);
	if (r >= 0)
		r = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_RATE, RATE, RATE);
	if (r >= 0)
		r = snd_pcm_ioplug_set_param_list(&m->io, SND_PCM_IOPLUG_HW_PERIOD_BYTES, 4, bytes);
	if (r >= 0)
		r = snd_pcm_ioplug_set_param_minmax(&m->io, SND_PCM_IOPLUG_HW_PERIODS, 2, 8);
	if (r < 0) {
		snd_pcm_ioplug_delete(&m->io);
		return r;
	}
	*pcmp = m->io.pcm;
	return 0;
}

SND_PCM_PLUGIN_SYMBOL(walleye_mic)
