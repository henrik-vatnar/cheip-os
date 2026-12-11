// SPDX-License-Identifier: GPL-3.0-or-later
// camera-record LENS ROTATION audio|silent OUTPUT. Stdout uses camera-preview's
// RGB8 protocol. SIGINT closes the camera, drains Venus and finalizes the MP4.
#include <errno.h>
#include <fcntl.h>
#include <glib-unix.h>
#include <gst/app/gstappsrc.h>
#include <gst/allocators/gstdmabuf.h>
#include <gst/gst.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <spawn.h>
#include <sys/wait.h>
#include <unistd.h>
#include "camera-buffer.h"

static GMainLoop *loop;
static GstElement *mux, *capture, *encoded, *mic, *raw;
static GAsyncQueue *stamps;
static GPid camera, encoder;
static int encoder_in = -1, encoder_out = -1;
static GstBuffer *first_frame;
static gboolean complete;
static gboolean stopping;
static unsigned frames;
static GstAllocator *dma_allocator;
static int camera_socket = -1;

static gboolean read_exact(int fd, void *dst, size_t n)
{
    char *p = dst;
    while (n) {
        ssize_t got = read(fd, p, n);
        if (got < 0 && errno == EINTR)
            continue;
        if (got <= 0)
            return FALSE;
        p += got;
        n -= got;
    }
    return TRUE;
}

// The camera and encoder tools use private libraries. Preserve their
// normal library search paths and never inherit their libraries into Cheip.
static void child_setup(gpointer unused)
{
    (void)unused;
    prctl(PR_SET_PDEATHSIG, SIGKILL);
}

static gboolean spawn(char **argv, GPid *pid, int *in, int *out, GError **error)
{
    return g_spawn_async_with_pipes(NULL, argv, NULL,
        G_SPAWN_DO_NOT_REAP_CHILD | G_SPAWN_CLOEXEC_PIPES, child_setup, NULL,
        pid, in, out, NULL, error);
}

static char *encoder_node(void)
{
    GDir *dir = g_dir_open("/sys/class/video4linux", 0, NULL);
    if (!dir)
        return NULL;
    const char *node;
    char *dev = NULL;
    while ((node = g_dir_read_name(dir))) {
        g_autofree char *path = g_build_filename("/sys/class/video4linux", node, "name", NULL);
        g_autofree char *name = NULL;
        if (g_file_get_contents(path, &name, NULL, NULL) &&
            !strcmp(g_strchomp(name), "qcom-venus-encoder")) {
            dev = g_build_filename("/dev", node, NULL);
            break;
        }
    }
    g_dir_close(dir);
    return dev;
}

// cam writes a packed image, often split over many pipe reads. Hand the
// converter one contiguous buffer and timestamp it against the audio clock.
static void return_camera_buffer(gpointer data)
{
    uint32_t index = GPOINTER_TO_UINT(data) - 1;
    (void)send(camera_socket, &index, sizeof(index), MSG_NOSIGNAL);
}

// The viewfinder sends the very same capture buffer independently to Cheip
// and to this encoder input. Return only this consumer's lease when the last
// GStreamer reference to the memory goes away.
static GstBuffer *read_dma_frame(void)
{
    struct CameraBuffer h;
    struct iovec io = { &h, sizeof(h) };
    union { struct cmsghdr align; char bytes[CMSG_SPACE(sizeof(int))]; } control;
    struct msghdr msg = { .msg_iov = &io, .msg_iovlen = 1, .msg_control = control.bytes,
                          .msg_controllen = sizeof(control.bytes) };
    ssize_t n;
    do n = recvmsg(camera_socket, &msg, MSG_CMSG_CLOEXEC); while (n < 0 && errno == EINTR);
    if (n <= 0) return NULL;
    struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
    if (!c || c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS ||
        c->cmsg_len != CMSG_LEN(sizeof(int))) return NULL;
    int fd;
    memcpy(&fd, CMSG_DATA(c), sizeof(fd));
    if (n != sizeof(h) || msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC) || h.magic != CAMERA_BUFFER_MAGIC ||
        h.width != 640 || h.visible_width != 640 || h.height != 480 || h.stride != 640 * 4 || h.offset) {
        close(fd);
        return NULL;
    }
    GstMemory *memory = gst_dmabuf_allocator_alloc(dma_allocator, fd, h.stride * h.height);
    gst_mini_object_set_qdata(GST_MINI_OBJECT(memory), g_quark_from_static_string("camera-lease"),
                              GUINT_TO_POINTER(h.index + 1), return_camera_buffer);
    GstBuffer *buf = gst_buffer_new();
    gst_buffer_append_memory(buf, memory);
    GST_BUFFER_PTS(buf) = ((uint64_t)h.timestamp_high << 32) | h.timestamp_low;
    return buf;
}

static gboolean start_dma_camera(char *lens, GError **error)
{
    int sockets[2];
    if (socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, sockets) < 0) {
        g_set_error_literal(error, G_SPAWN_ERROR, G_SPAWN_ERROR_FAILED, strerror(errno));
        return FALSE;
    }
    char *args[] = { "/usr/libexec/cheip/camera-viewfinder", lens, "video", NULL };
    posix_spawn_file_actions_t actions;
    int rc = posix_spawn_file_actions_init(&actions);
    if (!rc) {
        rc = posix_spawn_file_actions_adddup2(&actions, sockets[1], STDOUT_FILENO);
        extern char **environ;
        if (!rc) rc = posix_spawn(&camera, args[0], &actions, NULL, args, environ);
        posix_spawn_file_actions_destroy(&actions);
    }
    close(sockets[1]);
    if (rc) {
        close(sockets[0]);
        g_set_error_literal(error, G_SPAWN_ERROR, G_SPAWN_ERROR_FAILED, strerror(rc));
        return FALSE;
    }
    camera_socket = sockets[0];
    dma_allocator = gst_dmabuf_allocator_new();
    return TRUE;
}

static GstBuffer *read_frame(int fd)
{
    if (dma_allocator) return read_dma_frame();
    GstBuffer *buf = gst_buffer_new_allocate(NULL, 640 * 480 * 3, NULL);
    GstMapInfo map;
    gst_buffer_map(buf, &map, GST_MAP_WRITE);
    gboolean ok = read_exact(fd, map.data, map.size);
    gst_buffer_unmap(buf, &map);
    if (ok) return buf;
    gst_buffer_unref(buf);
    return NULL;
}

static gpointer read_camera(gpointer data)
{
    int fd = GPOINTER_TO_INT(data);
    for (GstBuffer *buf = first_frame; buf; buf = read_frame(fd)) {
        GstClockTime running = gst_element_get_current_running_time(mux);
        if (dma_allocator && GST_CLOCK_TIME_IS_VALID(running)) {
            // Convert the camera's monotonic timestamp into the microphone /
            // mux running-time domain, including time already spent queued.
            GstClockTime now = (GstClockTime)g_get_monotonic_time() * GST_USECOND;
            GstClockTime captured = GST_BUFFER_PTS(buf);
            if (captured <= now) running -= MIN(running, now - captured);
        }
        GST_BUFFER_PTS(buf) = running;
        if (gst_app_src_push_buffer(GST_APP_SRC(raw), buf) != GST_FLOW_OK)
            break;
    }
    gst_app_src_end_of_stream(GST_APP_SRC(raw));
    return NULL;
}

static GstPadProbeReturn encoder_time(GstPad *pad, GstPadProbeInfo *info, gpointer data)
{
    (void)pad; (void)data;
    GstClockTime *pts = g_new(GstClockTime, 1);
    *pts = GST_BUFFER_PTS(GST_PAD_PROBE_INFO_BUFFER(info));
    g_async_queue_push(stamps, pts);
    return GST_PAD_PROBE_OK;
}

static void probe(const char *element, const char *pad_name, GstPadProbeCallback callback)
{
    GstElement *e = gst_bin_get_by_name(GST_BIN(capture), element);
    GstPad *pad = gst_element_get_static_pad(e, pad_name);
    gst_pad_add_probe(pad, GST_PAD_PROBE_TYPE_BUFFER, callback, NULL, NULL);
    gst_object_unref(pad);
    gst_object_unref(e);
}

static gpointer collect(gpointer unused)
{
    (void)unused;
    // v4l2-ctl --stream-to-hdr supplies one length-prefixed capture buffer
    // per access unit. With B frames disabled, timestamps are in input order.
    uint32_t header[2];
    while (read_exact(encoder_out, header, sizeof(header))) {
        unsigned size = GUINT32_FROM_BE(header[1]);
        if (memcmp(header, "rdhV", 4) || !size || size > 8 * 1024 * 1024)
            break;
        g_autofree GstClockTime *pts = g_async_queue_try_pop(stamps);
        if (!pts)
            break;
        GstBuffer *buf = gst_buffer_new_allocate(NULL, size, NULL);
        GstMapInfo map;
        gst_buffer_map(buf, &map, GST_MAP_WRITE);
        gboolean ok = read_exact(encoder_out, map.data, size);
        gst_buffer_unmap(buf, &map);
        if (!ok) {
            gst_buffer_unref(buf);
            break;
        }
        GST_BUFFER_PTS(buf) = GST_BUFFER_DTS(buf) = *pts;
        if (gst_app_src_push_buffer(GST_APP_SRC(encoded), buf) != GST_FLOW_OK)
            break;
        frames++;
    }
    close(encoder_out);
    gst_app_src_end_of_stream(GST_APP_SRC(encoded));
    return NULL;
}

static gboolean message(GstBus *bus, GstMessage *msg, gpointer pipeline)
{
    (void)bus;
    if (GST_MESSAGE_TYPE(msg) == GST_MESSAGE_ERROR) {
        GError *error = NULL;
        gchar *debug = NULL;
        gst_message_parse_error(msg, &error, &debug);
        g_printerr("camera-record: %s: %s (%s)\n", GST_OBJECT_NAME(msg->src),
                   error->message, debug ? debug : "");
        g_clear_error(&error);
        g_free(debug);
        g_main_loop_quit(loop);
    } else if (GST_MESSAGE_TYPE(msg) == GST_MESSAGE_EOS) {
        if (pipeline == capture) {
            if (encoder_in >= 0) {
                close(encoder_in);
                encoder_in = -1;
            }
            if (mic && !stopping)
                gst_element_send_event(mic, gst_event_new_eos());
        } else {
            complete = TRUE;
            g_main_loop_quit(loop);
        }
    }
    return G_SOURCE_CONTINUE;
}

static void watch(GstElement *pipeline)
{
    GstBus *bus = gst_element_get_bus(pipeline);
    gst_bus_add_watch(bus, message, pipeline);
    gst_object_unref(bus);
}

static gboolean close_camera(gpointer unused)
{
    (void)unused;
    // cam can be blocked writing an RGB frame. Closing its output also
    // gives the capture pipeline EOS when the normal interrupt didn't.
    if (camera) kill(camera, SIGKILL);
    return G_SOURCE_REMOVE;
}

static gboolean stop_camera(gpointer unused)
{
    (void)unused;
    if (!stopping) {
        stopping = TRUE;
        g_printerr("camera-record: stopping capture\n");
        if (camera) kill(camera, SIGINT);
        g_timeout_add(600, close_camera, NULL);
        gst_app_src_end_of_stream(GST_APP_SRC(raw));
        if (mic) gst_element_send_event(mic, gst_event_new_eos());
    }
    return G_SOURCE_CONTINUE;
}

int main(int argc, char **argv)
{
    if ((argc != 5 && (argc != 6 || strcmp(argv[5], "--dma-preview"))) ||
        (strcmp(argv[1], "back") && strcmp(argv[1], "front")) ||
        (strcmp(argv[3], "silent") && strcmp(argv[3], "audio")))
        return 2;
    const char *flip;
    gboolean portrait = FALSE;
    if (!strcmp(argv[2], "90")) { flip = "clockwise"; portrait = TRUE; }
    else if (!strcmp(argv[2], "270")) { flip = "counterclockwise"; portrait = TRUE; }
    else if (!strcmp(argv[2], "180")) flip = "rotate-180";
    else if (!strcmp(argv[2], "0")) flip = "none";
    else return 2;

    gst_init(NULL, NULL);
    signal(SIGPIPE, SIG_IGN);
    g_unix_signal_add(SIGINT, stop_camera, NULL);
    g_autofree char *node = encoder_node();
    if (!node)
        return 1;
    GError *error = NULL;
    g_autofree char *mux_desc = NULL;
    g_autofree char *cap_desc = NULL;
    int rgb_fd = -1;
    char *cam[] = {"/usr/libexec/cheip/camera-preview", argv[1], "video", NULL};
    char header[sizeof("RGB8 640 480 270\n") - 1];
    if (argc == 6) {
        if (!start_dma_camera(argv[1], &error)) goto failed;
    } else {
        if (!spawn(cam, &camera, NULL, &rgb_fd, &error)) goto failed;
        if (!read_exact(rgb_fd, header, sizeof(header)) || memcmp(header, "RGB8 640 480 270\n", sizeof(header)))
            return 1;
    }
    // Start the microphone and movie clock only once the sensor is streaming.
    first_frame = read_frame(rgb_fd);
    if (!first_frame) return 1;
    unsigned w = portrait ? 480 : 640, h = portrait ? 640 : 480;
    char nv12[100], h264[100], crop[100];
    snprintf(nv12, sizeof(nv12), "--set-fmt-video-out=width=%u,height=%u,pixelformat=NV12", w, h);
    snprintf(h264, sizeof(h264), "--set-fmt-video=width=%u,height=%u,pixelformat=H264", w, h);
    snprintf(crop, sizeof(crop), "--set-selection-output=target=crop,width=%u,height=%u", w, h);
    char *ctl[] = {"/usr/bin/walleye-media", "v4l2-ctl", "-d", node, nv12, h264, crop,
        "--set-output-parm=30", "--set-ctrl=video_bitrate=2000000,video_b_frames=0",
        "--stream-out-mmap=8", "--stream-mmap=8", "--stream-from=-", "--stream-to-hdr=-", NULL};
    if (!spawn(ctl, &encoder, &encoder_in, &encoder_out, &error))
        goto failed;
    const char *audio = !strcmp(argv[3], "audio") ?
        " alsasrc name=mic provide-clock=false buffer-time=200000 ! queue max-size-time=5000000000 "
        "max-size-buffers=0 max-size-bytes=0 ! audioconvert ! audioresample "
        "! audio/x-raw,rate=48000,channels=1 ! fdkaacenc ! queue max-size-time=5000000000 ! m." : "";
    mux_desc = g_strdup_printf(
        "appsrc name=encoded format=time is-live=true caps=\"video/x-h264,stream-format=byte-stream,"
        "alignment=au,framerate=30/1\" ! h264parse ! queue ! mp4mux name=m ! filesink name=file "
        "async=false sync=false %s", audio);
    mux = gst_parse_launch(mux_desc, &error);
    if (error) goto failed;
    GstElement *file = gst_bin_get_by_name(GST_BIN(mux), "file");
    g_object_set(file, "location", argv[4], NULL);
    gst_object_unref(file);
    encoded = gst_bin_get_by_name(GST_BIN(mux), "encoded");
    mic = gst_bin_get_by_name(GST_BIN(mux), "mic");
    // Convert camera memory once, then rotate the smaller NV12 frame on the
    // encoder thread. Rotating the 32-bit input first costs ~10 fps on walleye.
    cap_desc = g_strdup_printf(
        "appsrc name=raw format=time is-live=true leaky-type=downstream max-buffers=1 max-bytes=0 "
        "caps=\"video/x-raw,format=%s,width=640,height=480,framerate=60/1\" "
        "! videorate name=rate drop-only=true skip-to-first=true ! video/x-raw,framerate=30/1 %s"
        "! videoconvert ! video/x-raw,format=NV12 ! queue max-size-buffers=1 ! videoflip method=%s "
        "! fdsink name=toencoder fd=%d async=false sync=false", dma_allocator ? "RGBx" : "RGB",
        dma_allocator ? "" : "! tee name=t t. ! queue leaky=downstream max-size-buffers=1 "
                             "! fdsink fd=1 async=false sync=false t. ! queue leaky=downstream max-size-buffers=1 ",
        flip, encoder_in);
    capture = gst_parse_launch(cap_desc, &error);
    if (error) goto failed;
    stamps = g_async_queue_new_full(g_free);
    loop = g_main_loop_new(NULL, FALSE);
    raw = gst_bin_get_by_name(GST_BIN(capture), "raw");
    probe("toencoder", "sink", encoder_time);
    watch(capture);
    watch(mux);
    if (!dma_allocator && write(STDOUT_FILENO, header, sizeof(header)) != sizeof(header)) return 1;
    if (gst_element_set_state(mux, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) return 1;
    GThread *reader = g_thread_new("venus-output", collect, NULL);
    if (gst_element_set_state(capture, GST_STATE_PLAYING) == GST_STATE_CHANGE_FAILURE) return 1;
    GThread *camera_reader = g_thread_new("camera-input", read_camera, GINT_TO_POINTER(rgb_fd));
    g_main_loop_run(loop);
    kill(camera, SIGKILL);
    if (!complete) kill(encoder, SIGKILL);
    GstElement *rate = gst_bin_get_by_name(GST_BIN(capture), "rate");
    guint64 received, dropped, duplicated;
    g_object_get(rate, "in", &received, "drop", &dropped, "duplicate", &duplicated, NULL);
    gst_object_unref(rate);
    g_printerr("camera-record: camera frames=%" G_GUINT64_FORMAT " rate drops=%" G_GUINT64_FORMAT
               " duplicates=%" G_GUINT64_FORMAT "\n", received, dropped, duplicated);
    gst_element_set_state(capture, GST_STATE_NULL);
    gst_element_set_state(mux, GST_STATE_NULL);
    if (encoder_in >= 0) close(encoder_in);
    g_thread_join(camera_reader);
    if (rgb_fd >= 0) close(rgb_fd);
    g_thread_join(reader);
    int status = 0;
    waitpid(camera, NULL, 0);
    waitpid(encoder, &status, 0);
    gboolean ok = complete && stopping && frames && !g_async_queue_length(stamps) &&
        WIFEXITED(status) && WEXITSTATUS(status) == 0;
    g_printerr("camera-record: %u encoded frames, %d pending, %s\n",
               frames, g_async_queue_length(stamps), ok ? "finalized" : "incomplete");
    return ok ? 0 : 1;
failed:
    g_printerr("camera-record: %s\n", error->message);
    return 1;
}
