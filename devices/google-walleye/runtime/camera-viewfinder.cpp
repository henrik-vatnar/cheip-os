// SPDX-License-Identifier: GPL-3.0-or-later
// Send the software ISP's linear camera buffers to the compositor. One local
// SOCK_SEQPACKET message = ten native uint32_t fields and one SCM_RIGHTS fd.
// The client returns the buffer index only after its last use.
#include <libcamera/libcamera.h>
#include <libcamera/formats.h>
#include "camera-buffer.h"
#include <array>
#include <cerrno>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <signal.h>
#include <poll.h>
#include <sys/signalfd.h>
#include <sys/socket.h>
#include <unistd.h>

using namespace libcamera;

// Adreno 540 can't import the ISP's 6560-byte rows at width 1640. Request
// a wider centered sensor window; Cheip clips 12 pixels off either side.
class Viewfinder {
public:
    explicit Viewfinder(bool movie)
        : width_(movie ? 640 : 1664), height_(movie ? 480 : 922),
          visibleWidth_(movie ? 640 : 1640), consumers_(movie ? 2 : 1)
    {
    }

    bool run(Camera *camera, int signals)
    {
        camera_ = camera;
        auto config = camera->generateConfiguration({ StreamRole::Viewfinder });
        if (!config || config->empty()) return false;
        auto &cfg = config->at(0);
        cfg.size = { width_, height_ };
        cfg.pixelFormat = formats::XBGR8888;
        cfg.bufferCount = consumers_ == 2 ? 6 : 4;
        if (config->validate() == CameraConfiguration::Invalid ||
            cfg.size != Size(width_, height_) || cfg.pixelFormat != formats::XBGR8888 ||
            camera->configure(config.get()) < 0) return false;
        FrameBufferAllocator allocator(camera->shared_from_this());
        stream_ = cfg.stream();
        stride_ = cfg.stride;
        if (allocator.allocate(stream_) < 0) return false;
        const auto &buffers = allocator.buffers(stream_);
        if (buffers.size() != cfg.bufferCount) return false;
        slots_.resize(buffers.size());
        for (size_t i = 0; i < buffers.size(); ++i) {
            if (buffers[i]->planes().size() != 1) return false;
            slots_[i].request = camera->createRequest(i);
            if (!slots_[i].request || slots_[i].request->addBuffer(stream_, buffers[i].get()) < 0)
                return false;
        }
        camera->requestCompleted.connect(this, &Viewfinder::complete);
        if (camera->start() < 0) return false;
        bool ok = true;
        {
            std::lock_guard lock(mutex_);
            ok = queueAvailable();
        }
        pollfd fds[] = { { signals, POLLIN, 0 }, { STDIN_FILENO, POLLIN, 0 }, { STDOUT_FILENO, POLLIN, 0 } };
        while (ok) {
            if (poll(fds, consumers_ + 1, -1) < 0) {
                if (errno == EINTR) continue;
                ok = false;
                break;
            }
            if (fds[0].revents) break;
            for (unsigned n = 0; n < consumers_; ++n) {
                if (!fds[n+1].revents) continue;
                uint32_t index;
                if (recv(fds[n+1].fd, &index, sizeof(index), MSG_TRUNC) != sizeof(index)) {
                    ok = false;
                    break;
                }
                std::lock_guard lock(mutex_);
                if (index >= slots_.size() || !(slots_[index].held & (1u << n))) {
                    ok = false;
                    break;
                }
                slots_[index].held &= ~(1u << n);
                --held_[n];
                if (!queueAvailable()) { ok = false; break; }
            }
        }
        {
            std::unique_lock lock(mutex_);
            stopped_ = true;
            drained_.wait_for(lock, std::chrono::seconds(1), [this] { return !inFlight_; });
        }
        camera->stop();
        camera->requestCompleted.disconnect(this);
        for (auto &slot : slots_) slot.request.reset();
        return ok;
    }

private:
    bool queueAvailable()
    {
        // Keep enough storage for both consumers without queuing that many
        // sensor requests ahead of what is currently visible.
        for (auto &slot : slots_) {
            if (inFlight_ >= 2) break;
            if (slot.queued || slot.held) continue;
            if (slot.request->status() != Request::RequestPending)
                slot.request->reuse(Request::ReuseBuffers);
            if (camera_->queueRequest(slot.request.get()) < 0) return false;
            slot.queued = true;
            ++inFlight_;
        }
        return true;
    }

    bool offer(unsigned sink, const CameraBuffer &header, int fd)
    {
        iovec io = { const_cast<CameraBuffer *>(&header), sizeof(header) };
        alignas(cmsghdr) char control[CMSG_SPACE(sizeof(int))] = {};
        msghdr msg = {};
        msg.msg_iov = &io;
        msg.msg_iovlen = 1;
        msg.msg_control = control;
        msg.msg_controllen = sizeof(control);
        cmsghdr *c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), &fd, sizeof(fd));
        return sendmsg(sink, &msg, MSG_DONTWAIT | MSG_NOSIGNAL) == sizeof(header);
    }

    void complete(Request *request)
    {
        std::lock_guard lock(mutex_);
        uint32_t index = request->cookie();
        slots_[index].queued = false;
        if (!--inFlight_) drained_.notify_all();
        if (stopped_ || request->status() == Request::RequestCancelled) return;
        FrameBuffer *buffer = request->findBuffer(stream_);
        // When the compositor is slow, keep capturing instead of building a
        // display queue. Two buffers stay available to the camera at all times.
        if (buffer && buffer->metadata().status == FrameMetadata::FrameSuccess) {
            const auto &plane = buffer->planes()[0];
            const uint64_t captured = buffer->metadata().timestamp;
            CameraBuffer header = { CAMERA_BUFFER_MAGIC, width_, height_, stride_, plane.offset, index, 270,
                                    uint32_t(captured >> 32), uint32_t(captured), visibleWidth_ };
            // stdin is the compositor, stdout (in video mode) is the recorder.
            for (unsigned n = 0; n < consumers_; ++n) {
                if (held_[n] < 2 && offer(n, header, plane.fd.get())) {
                    slots_[index].held |= 1u << n;
                    ++held_[n];
                }
            }
        }
        if (!queueAvailable()) shutdown(STDIN_FILENO, SHUT_RDWR);
    }

    struct Slot {
        std::unique_ptr<Request> request;
        bool queued = false;
        unsigned held = 0;
    };
    Camera *camera_ = nullptr;
    Stream *stream_ = nullptr;
    uint32_t stride_ = 0;
    const unsigned width_, height_, visibleWidth_, consumers_;
    std::vector<Slot> slots_;
    std::mutex mutex_;
    std::condition_variable drained_;
    unsigned inFlight_ = 0;
    std::array<unsigned, 2> held_ = {};
    bool stopped_ = false;
};

int main(int argc, char **argv)
{
    if (argc != 2 && (argc != 3 || strcmp(argv[2], "video"))) return 2;
    const char *id;
    if (!strcmp(argv[1], "back")) id = "/base/soc@0/camera-control@ca0c000/i2c-bus@0/camera@1a";
    else if (!strcmp(argv[1], "front")) id = "/base/soc@0/camera-control@ca0c000/i2c-bus@1/camera@10";
    else return 2;
    sigset_t mask;
    sigemptyset(&mask);
    sigaddset(&mask, SIGINT);
    sigaddset(&mask, SIGTERM);
    if (sigprocmask(SIG_BLOCK, &mask, nullptr) < 0) return 1;
    int signals = signalfd(-1, &mask, SFD_CLOEXEC);
    if (signals < 0) return 1;
    CameraManager manager;
    if (manager.start() < 0) return 1;
    auto camera = manager.get(id);
    if (!camera || camera->acquire() < 0) return 1;
    bool ok = Viewfinder(argc == 3).run(camera.get(), signals);
    camera->release();
    return ok ? 0 : 1;
}
