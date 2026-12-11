// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include <stdint.h>

// Local SOCK_SEQPACKET + SCM_RIGHTS. A receiver returns index as one packet
// after finishing with the buffer. Pixel layout is linear DRM_FORMAT_XBGR8888.
#define CAMERA_BUFFER_MAGIC UINT32_C(0x31464243)
struct CameraBuffer {
    uint32_t magic, width, height, stride, offset, index, clockwise;
    uint32_t timestamp_high, timestamp_low, visible_width;
};
