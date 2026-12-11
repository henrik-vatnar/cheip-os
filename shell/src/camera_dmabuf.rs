//! The local viewfinder helper leases a linear XBGR camera buffer until the
//! compositor and (for front photos) the shutter have both finished with it.
use crate::ctl_wl::gpu;
use smithay::reexports::rustix::net::{
    recvmsg, send, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendFlags,
};
use std::fs::File;
use std::io::{self, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) struct Buffer {
    fd: OwnedFd,
    socket: Arc<OwnedFd>,
    index: u32,
    width: u32,
    height: u32,
    visible_width: u32,
    stride: u32,
    offset: u32,
    pub clockwise: u32,
    pub captured: Instant,
}

impl Buffer {
    pub fn receive(socket: &Arc<OwnedFd>) -> io::Result<Self> {
        let mut header = [0u8; 40];
        let mut space = [MaybeUninit::uninit(); 64];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let msg = recvmsg(&**socket, &mut [IoSliceMut::new(&mut header)], &mut control, RecvFlags::CMSG_CLOEXEC)?;
        if msg.bytes == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
        let invalid = || io::Error::other("Invalid camera DMA buffer");
        let fd = control.drain().find_map(|c| match c {
            RecvAncillaryMessage::ScmRights(mut fds) => fds.next(),
            _ => None,
        }).ok_or_else(invalid)?;
        let field = |i: usize| u32::from_ne_bytes(header[i*4..i*4+4].try_into().unwrap());
        let (width, height, stride, offset) = (field(1), field(2), field(3), field(4));
        if msg.bytes != header.len() || msg.flags.intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC) ||
            field(0) != 0x31464243 || width == 0 || height == 0 ||
            u64::from(width) * u64::from(height) > 16_000_000 || stride < width * 4 ||
            !matches!(field(6), 0 | 90 | 180 | 270) || field(9) == 0 || field(9) > width ||
            (width - field(9)) % 2 != 0 {
            return Err(invalid());
        }
        let file = File::from(fd);
        let bytes = u64::from(offset) + u64::from(stride) * u64::from(height);
        if bytes > 128 * 1024 * 1024 || file.metadata()?.len() < bytes { return Err(invalid()); }
        let timestamp = Duration::from_nanos((u64::from(field(7)) << 32) | u64::from(field(8)));
        let now = Instant::now();
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } < 0 { return Err(io::Error::last_os_error()); }
        let age = Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32).saturating_sub(timestamp);
        let captured = now.checked_sub(age).ok_or_else(invalid)?;
        Ok(Self { fd: file.into(), socket: socket.clone(), index: field(5), width, height, stride, offset,
                  clockwise: field(6), captured, visible_width: field(9) })
    }

    pub fn inset(&self) -> u32 { (self.width - self.visible_width) / 2 }

    pub fn texture(&self) -> Option<(slint::Image, gpu::Tex)> {
        let tex = gpu::import(self.width as i32, self.height as i32, u32::from_le_bytes(*b"XB24"),
                              0, &self.fd, self.offset, self.stride)?;
        let image = unsafe {
            slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(tex.tex, (self.width, self.height).into()).build()
        };
        Some((image, tex))
    }

    /// Snapshot only for a still or a renderer without EGL import.
    pub fn snapshot(&self) -> io::Result<image::RgbImage> {
        let len = self.offset as usize + self.stride as usize * self.height as usize;
        let fd = self.fd.as_raw_fd();
        let mut rgb = image::RgbImage::new(self.visible_width, self.height);
        unsafe {
            let ptr = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, 0);
            if ptr == libc::MAP_FAILED { return Err(io::Error::last_os_error()); }
            // linux/dma-buf.h: DMA_BUF_IOCTL_SYNC, READ, END|READ.
            let sync = |flags: u64| -> io::Result<()> {
                if libc::ioctl(fd, 0x40086200, &flags) < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
            };
            let result = sync(1).and_then(|()| {
                let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len);
                let rows = bytes[self.offset as usize..].chunks_exact(self.stride as usize);
                for (src, dst) in rows.zip(rgb.as_mut().chunks_exact_mut(self.visible_width as usize * 3)) {
                    for (pixel, out) in src[self.inset() as usize * 4..].chunks_exact(4).zip(dst.chunks_exact_mut(3)) {
                        out.copy_from_slice(&pixel[..3]);
                    }
                }
                sync(5)
            });
            libc::munmap(ptr, len);
            result?;
        }
        Ok(rgb)
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let _ = send(&*self.socket, &self.index.to_ne_bytes(), SendFlags::NOSIGNAL | SendFlags::DONTWAIT);
    }
}
