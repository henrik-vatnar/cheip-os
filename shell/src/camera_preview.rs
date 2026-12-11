//! Latest-frame presentation for both libcamerasrc and device camera helpers.
//! Keeping the GstBuffer alive keeps its capture slot out of the producer's pool.
use crate::{ctl_wl::gpu, CameraCrop};
use gstreamer as gst;
use gstreamer_allocators::DmaBufMemory;
use gstreamer_video::{VideoCropMeta, VideoFormat, VideoInfo, VideoMeta};
use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::io;
use std::os::fd::BorrowedFd;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Default)]
pub(crate) struct Latest(Arc<Mutex<Option<Arc<Frame>>>>);

impl Latest {
    pub fn publish(&self, frame: Frame) {
        *self.0.lock().unwrap() = Some(Arc::new(frame));
    }
    pub fn get(&self) -> Option<Arc<Frame>> {
        self.0.lock().unwrap().clone()
    }
    pub fn clear(&self) {
        self.0.lock().unwrap().take();
    }

    // A pipeline may deliver a final callback as it is stopping. The
    // callback must not keep its own capture pool's last GstBuffer alive.
    pub fn publisher(&self) -> impl Fn(Frame) + Send + Sync + 'static {
        let slot = Arc::downgrade(&self.0);
        move |frame| {
            if let Some(slot) = slot.upgrade() {
                *slot.lock().unwrap() = Some(Arc::new(frame));
            }
        }
    }
}

pub(crate) struct Frame {
    pixels: Pixels,
    pub clockwise: u32,
    pub time: Instant,
}

enum Pixels {
    Rgb(SharedPixelBuffer<Rgb8Pixel>),
    Packed(Packed),
}

struct Packed {
    buffer: gst::Buffer,
    format: VideoFormat,
    width: u32,
    height: u32,
    offset: usize,
    stride: i32,
    crop: CameraCrop,
}

impl Frame {
    pub fn rgb(pixels: SharedPixelBuffer<Rgb8Pixel>, clockwise: u32) -> Self {
        Self {
            pixels: Pixels::Rgb(pixels),
            clockwise,
            time: Instant::now(),
        }
    }

    pub fn from_sample(sample: &gst::Sample, clockwise: u32, time: Instant) -> Option<Self> {
        let buffer = sample.buffer()?;
        let info = VideoInfo::from_caps(sample.caps()?).ok()?;
        let (width, height, format) = (info.width(), info.height(), info.format());
        if !matches!(format, VideoFormat::Rgba | VideoFormat::Rgbx) {
            return None;
        }
        let (offset, stride) = if let Some(meta) = buffer.meta::<VideoMeta>() {
            if meta.format() != format || meta.width() != width || meta.height() != height {
                return None;
            }
            (*meta.offset().first()?, *meta.stride().first()?)
        } else {
            (info.offset()[0], info.stride()[0])
        };
        let (x, y, w, h) = buffer
            .meta::<VideoCropMeta>()
            .map(|m| m.rect())
            .unwrap_or((0, 0, width, height));
        if w == 0
            || h == 0
            || x.checked_add(w)? > width
            || y.checked_add(h)? > height
            || u64::from(width) * u64::from(height) > 32_000_000
            || stride.unsigned_abs() < width * 4
        {
            return None;
        }
        let last = (offset as i64).checked_add(i64::from(height - 1) * i64::from(stride))?;
        if last < 0 || offset.max(last as usize).checked_add(width as usize * 4)? > buffer.size() {
            return None;
        }
        let crop = CameraCrop {
            x: x as i32,
            y: y as i32,
            w: w as i32,
            h: h as i32,
        };
        let packed = Packed {
            buffer: buffer.to_owned(),
            format,
            width,
            height,
            offset,
            stride,
            crop,
        };
        Some(Self {
            pixels: Pixels::Packed(packed),
            clockwise,
            time,
        })
    }

    pub fn snapshot(&self) -> io::Result<image::RgbImage> {
        match &self.pixels {
            Pixels::Rgb(p) => {
                Ok(
                    image::RgbImage::from_raw(p.width(), p.height(), p.as_bytes().to_vec())
                        .unwrap(),
                )
            }
            Pixels::Packed(p) => {
                let rgba = p.copy_rgba()?;
                Ok(image::RgbImage::from_fn(
                    rgba.width(),
                    rgba.height(),
                    |x, y| {
                        let pixel = rgba.as_slice()[(y * rgba.width() + x) as usize];
                        image::Rgb([pixel.r, pixel.g, pixel.b])
                    },
                ))
            }
        }
    }
}

impl Packed {
    fn texture(&self) -> Option<gpu::Tex> {
        if self.buffer.n_memory() != 1 {
            return None;
        }
        let mem = self
            .buffer
            .peek_memory(0)
            .downcast_memory_ref::<DmaBufMemory>()?;
        // Plain video/x-raw RGB(A/x) caps describe a linear layout. DMA_DRM
        // and multi-plane formats are not negotiated by this viewfinder.
        let fourcc = if self.format == VideoFormat::Rgbx {
            *b"XB24"
        } else {
            *b"AB24"
        };
        let offset = mem.offset().checked_add(self.offset)?.try_into().ok()?;
        // The memory owns this descriptor throughout import and presentation.
        let fd = unsafe { BorrowedFd::borrow_raw(mem.fd()) };
        gpu::import(
            self.width as i32,
            self.height as i32,
            u32::from_le_bytes(fourcc),
            0,
            &fd,
            offset,
            self.stride.try_into().ok()?,
        )
    }

    fn copy_rgba(&self) -> io::Result<SharedPixelBuffer<Rgba8Pixel>> {
        let map = self.buffer.map_readable().map_err(io::Error::other)?;
        let mut out = SharedPixelBuffer::new(self.crop.w as u32, self.crop.h as u32);
        for (row, dst) in out
            .make_mut_bytes()
            .chunks_exact_mut(self.crop.w as usize * 4)
            .enumerate()
        {
            let start = self.offset as i64
                + (i64::from(self.crop.y) + row as i64) * i64::from(self.stride)
                + i64::from(self.crop.x) * 4;
            let src = map
                .get(start as usize..start as usize + dst.len())
                .ok_or(io::ErrorKind::InvalidData)?;
            dst.copy_from_slice(src);
            if self.format == VideoFormat::Rgbx {
                for alpha in dst.iter_mut().skip(3).step_by(4) {
                    *alpha = 255;
                }
            }
        }
        Ok(out)
    }
}

/// Replace the UI's image before dropping its previous Presented value.
pub(crate) struct Presented {
    pub frame: Arc<Frame>,
    pub degrees: u32,
    pub crop: CameraCrop,
    texture: Option<gpu::Tex>,
}

impl Presented {
    pub fn new(
        frame: Arc<Frame>,
        degrees: u32,
        previous: Option<&Self>,
    ) -> io::Result<(Image, Self)> {
        let texture = match &frame.pixels {
            Pixels::Packed(p) => p.texture(),
            Pixels::Rgb(_) => None,
        };
        let (image, crop) = match (&frame.pixels, &texture) {
            (Pixels::Packed(p), Some(tex)) => {
                if previous.is_none_or(|p| p.texture.is_none()) {
                    eprintln!("camera: shared preview importing camera DMA buffers on GPU");
                }
                let image = unsafe {
                    slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(
                        tex.tex,
                        (p.width, p.height).into(),
                    )
                    .build()
                };
                (image, p.crop.clone())
            }
            (Pixels::Packed(p), None) => (Image::from_rgba8(p.copy_rgba()?), CameraCrop::default()),
            (Pixels::Rgb(p), _) => (Image::from_rgb8(p.clone()), CameraCrop::default()),
        };
        Ok((
            image,
            Self {
                frame,
                degrees,
                crop,
                texture,
            },
        ))
    }
}

impl Drop for Presented {
    fn drop(&mut self) {
        if let Some(texture) = self.texture.take() {
            gpu::release_camera_texture(texture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gstreamer_video::VideoFrameFlags;

    #[test]
    fn system_memory_fallback_respects_plane_offset_stride_and_crop() {
        gst::init().unwrap();
        // Bottom-up RGBx, a 16-byte pitch, a non-zero plane offset, and
        // the first column outside the visible picture.
        let mut bytes = vec![0xee; 32];
        bytes[6..10].copy_from_slice(&[5, 6, 7, 0]);
        bytes[22..26].copy_from_slice(&[1, 2, 3, 0]);
        let mut buffer = gst::Buffer::from_mut_slice(bytes);
        let b = buffer.get_mut().unwrap();
        VideoMeta::add_full(
            b,
            VideoFrameFlags::empty(),
            VideoFormat::Rgbx,
            2,
            2,
            &[18],
            &[-16],
        )
        .unwrap();
        VideoCropMeta::add(b, (1, 0, 1, 2));
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "RGBx")
            .field("width", 2)
            .field("height", 2)
            .build();
        let sample = gst::Sample::builder().caps(&caps).buffer(&buffer).build();
        let frame = Frame::from_sample(&sample, 270, Instant::now()).unwrap();
        let Pixels::Packed(p) = &frame.pixels else {
            unreachable!()
        };
        assert!(p.texture().is_none());
        assert_eq!(
            p.copy_rgba().unwrap().as_bytes(),
            &[1, 2, 3, 255, 5, 6, 7, 255]
        );
    }
}
