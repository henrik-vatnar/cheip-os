//! The local viewfinder helper leases a linear XBGR camera buffer until the
//! compositor and (for front photos) the shutter have both finished with it.
use crate::camera_preview::Frame;
use gst::glib::translate::IntoGlib;
use gstreamer as gst;
use gstreamer_allocators::{prelude::DmaBufAllocatorExtManual, DmaBufAllocator};
use gstreamer_video::{VideoCropMeta, VideoFormat, VideoFrameFlags, VideoMeta};
use smithay::reexports::rustix::net::{
    recvmsg, send, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendFlags,
};
use std::fs::File;
use std::io::{self, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

struct Lease {
    socket: Arc<OwnedFd>,
    index: u32,
}

pub(crate) fn receive(socket: &Arc<OwnedFd>) -> io::Result<Frame> {
    let mut header = [0u8; 40];
    let mut space = [MaybeUninit::uninit(); 64];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let msg = recvmsg(
        &**socket,
        &mut [IoSliceMut::new(&mut header)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )?;
    if msg.bytes == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let invalid = || io::Error::other("Invalid camera DMA buffer");
    let fd = control
        .drain()
        .find_map(|c| match c {
            RecvAncillaryMessage::ScmRights(mut fds) => fds.next(),
            _ => None,
        })
        .ok_or_else(invalid)?;
    let field = |i: usize| u32::from_ne_bytes(header[i * 4..i * 4 + 4].try_into().unwrap());
    let (width, height, stride, offset) = (field(1), field(2), field(3), field(4));
    if msg.bytes != header.len()
        || msg
            .flags
            .intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC)
        || field(0) != 0x31464243
        || width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > 16_000_000
        || stride < width * 4
        || !matches!(field(6), 0 | 90 | 180 | 270)
        || field(9) == 0
        || field(9) > width
        || (width - field(9)) % 2 != 0
    {
        return Err(invalid());
    }
    let file = File::from(fd);
    let bytes = u64::from(offset) + u64::from(stride) * u64::from(height);
    if bytes > 128 * 1024 * 1024 || file.metadata()?.len() < bytes {
        return Err(invalid());
    }
    let timestamp = Duration::from_nanos((u64::from(field(7)) << 32) | u64::from(field(8)));
    let now = Instant::now();
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let age = Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32).saturating_sub(timestamp);
    let captured = now.checked_sub(age).ok_or_else(invalid)?;
    gst::init().map_err(io::Error::other)?;
    static ALLOCATOR: OnceLock<DmaBufAllocator> = OnceLock::new();
    let allocator = ALLOCATOR.get_or_init(DmaBufAllocator::new);
    let lease = Box::new(Lease {
        socket: socket.clone(),
        index: field(5),
    });
    // Transfer ownership of the validated fd to GstMemory, and return the
    // producer's slot only when the last reference to that memory goes away.
    let memory =
        unsafe { allocator.alloc_dmabuf(file, bytes as usize) }.map_err(io::Error::other)?;
    unsafe extern "C" fn release(ptr: gst::glib::ffi::gpointer) {
        drop(unsafe { Box::from_raw(ptr.cast::<Lease>()) });
    }
    unsafe {
        gst::ffi::gst_mini_object_set_qdata(
            memory.as_mut_ptr().cast(),
            gst::glib::Quark::from_str("cheip-camera-lease").into_glib(),
            Box::into_raw(lease).cast(),
            Some(release),
        );
    }
    let mut buffer = gst::Buffer::new();
    let b = buffer.get_mut().unwrap();
    b.append_memory(memory);
    VideoMeta::add_full(
        b,
        VideoFrameFlags::empty(),
        VideoFormat::Rgbx,
        width,
        height,
        &[offset as usize],
        &[stride as i32],
    )
    .map_err(io::Error::other)?;
    let visible = field(9);
    VideoCropMeta::add(b, ((width - visible) / 2, 0, visible, height));
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "RGBx")
        .field("width", width as i32)
        .field("height", height as i32)
        .build();
    Frame::from_sample(
        &gst::Sample::builder().buffer(&buffer).caps(&caps).build(),
        field(6),
        captured,
    )
    .ok_or_else(invalid)
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = send(
            &*self.socket,
            &self.index.to_ne_bytes(),
            SendFlags::NOSIGNAL | SendFlags::DONTWAIT,
        );
    }
}
