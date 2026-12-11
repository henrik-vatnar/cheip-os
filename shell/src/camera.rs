//! Camera: libcamera through GStreamer (libcamerasrc). The phone's sensors
//! come from the device tree (each one says where it faces and how it is
//! turned on the board). The viewfinder rotates in the renderer; photos and
//! recordings are turned upright when they are saved.
//!
//! Preview: packed RGB(A/x) frames to an appsink, retaining the capture buffer.
//! Photo: the preview stops, the camera runs once more at the sensor's full
//! size for a few frames (the exposure settles), the last one is saved as
//! JPEG in ~/Pictures.
//! Video: the same preview with a second branch to H.264 + AAC in MP4, in
//! ~/Videos.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct CamInfo {
    /// libcamera's camera id: the sensor's device tree path
    pub id: String,
    pub front: bool,
    /// Degrees clockwise the picture needs to stand upright on the phone
    pub rotation: u32,
    /// "imx363", "s5k3m3"... from the compatible
    pub model: String,
    /// Largest frame the sensor gives (0 when unknown)
    pub max: (u32, u32),
}

impl CamInfo {
    /// Rear lenses by what they are, as a zoom label
    pub fn lens_label(&self) -> &'static str {
        match self.model.as_str() {
            "s5k3m3" => "0.5×",
            _ => "1×",
        }
    }
    /// Megapixels of a photo
    pub fn mp(&self) -> u32 {
        ((self.max.0 as u64 * self.max.1 as u64 + 500_000) / 1_000_000) as u32
    }
}

/// Sensors from the V4L2 subdevices that carry a device tree "orientation"
/// (the camera sensors; the camss blocks have none). Rear first, the main
/// lens before the others.
pub fn list() -> Vec<CamInfo> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir("/sys/class/video4linux") else { return out };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("v4l-subdev") {
            continue;
        }
        let Ok(node) = std::fs::canonicalize(e.path().join("device/of_node")) else { continue };
        let Some(orient) = read_u32(&node.join("orientation")) else { continue };
        let node_s = node.to_string_lossy().to_string();
        let Some(i) = node_s.find("/devicetree/base/") else { continue };
        let id = format!("/base/{}", &node_s[i + "/devicetree/base/".len()..]);
        let model = std::fs::read(node.join("compatible"))
            .ok()
            .and_then(|c| c.split(|b| *b == 0).next().map(|s| String::from_utf8_lossy(s).to_string()))
            .map(|c| c.rsplit(',').next().unwrap_or("").to_string())
            .unwrap_or_default();
        let max = max_size(&Path::new("/dev").join(&name)).unwrap_or((0, 0));
        out.push(CamInfo { id, front: orient == 0, rotation: read_u32(&node.join("rotation")).unwrap_or(0) % 360, model, max });
    }
    let rank = |c: &CamInfo| (c.front, c.lens_label() != "1×", c.id.clone());
    out.sort_by_key(rank);
    out
}

/// A big-endian u32 device tree property
fn read_u32(p: &Path) -> Option<u32> {
    let b = std::fs::read(p).ok()?;
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}

/// The largest frame size the sensor lists on its pad 0
#[cfg(feature = "native")]
fn max_size(dev: &Path) -> Option<(u32, u32)> {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    #[derive(Default)]
    struct CodeEnum {
        index: u32,
        pad: u32,
        code: u32,
        which: u32,
        flags: u32,
        stream: u32,
        reserved: [u32; 6],
    }
    #[repr(C)]
    #[derive(Default)]
    struct SizeEnum {
        index: u32,
        pad: u32,
        code: u32,
        min_width: u32,
        max_width: u32,
        min_height: u32,
        max_height: u32,
        which: u32,
        stream: u32,
        reserved: [u32; 7],
    }
    // _IOWR('V', 2, struct v4l2_subdev_mbus_code_enum), _IOWR('V', 74, struct v4l2_subdev_frame_size_enum)
    const ENUM_CODE: u32 = (3 << 30) | ((std::mem::size_of::<CodeEnum>() as u32) << 16) | (0x56 << 8) | 2;
    const ENUM_SIZE: u32 = (3 << 30) | ((std::mem::size_of::<SizeEnum>() as u32) << 16) | (0x56 << 8) | 74;
    const WHICH_ACTIVE: u32 = 1;
    let f = std::fs::File::open(dev).ok()?;
    let mut best = (0u32, 0u32);
    for ci in 0..16 {
        let mut c = CodeEnum { index: ci, which: WHICH_ACTIVE, ..Default::default() };
        // SAFETY: the struct matches the kernel's layout for this ioctl
        if unsafe { libc::ioctl(f.as_raw_fd(), ENUM_CODE as _, &mut c) } != 0 {
            break;
        }
        for si in 0..16 {
            let mut s = SizeEnum { index: si, code: c.code, which: WHICH_ACTIVE, ..Default::default() };
            // SAFETY: as above
            if unsafe { libc::ioctl(f.as_raw_fd(), ENUM_SIZE as _, &mut s) } != 0 {
                break;
            }
            if s.max_width as u64 * s.max_height as u64 > best.0 as u64 * best.1 as u64 {
                best = (s.max_width, s.max_height);
            }
        }
    }
    (best.0 > 0).then_some(best)
}

#[cfg(not(feature = "native"))]
fn max_size(_dev: &Path) -> Option<(u32, u32)> {
    None
}

/// videoflip method for `deg` clockwise, then a left-right mirror
pub fn flip_method(deg: u32, mirror: bool) -> &'static str {
    match (deg % 360, mirror) {
        (0, false) => "none",
        (90, false) => "clockwise",
        (180, false) => "rotate-180",
        (270, false) => "counterclockwise",
        (0, true) => "horizontal-flip",
        (90, true) => "upper-left-diagonal",
        (180, true) => "vertical-flip",
        _ => "upper-right-diagonal",
    }
}

/// ~/Pictures/IMG_20261207_153012.jpg (a _2, _3... when taken in the same second)
pub fn new_path(dir: &str, prefix: &str, ext: &str) -> PathBuf {
    let d = crate::files::home().join(dir);
    let _ = std::fs::create_dir_all(&d);
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let mut p = d.join(format!("{prefix}_{stamp}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = d.join(format!("{prefix}_{stamp}_{n}.{ext}"));
        n += 1;
    }
    p
}

/// The newest photo or video the camera saved, for the thumbnail
pub fn latest() -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for (dir, pre) in [("Pictures", "IMG_"), ("Videos", "VID_")] {
        let Ok(rd) = std::fs::read_dir(crate::files::home().join(dir)) else { continue };
        for e in rd.flatten() {
            if !e.file_name().to_string_lossy().starts_with(pre) {
                continue;
            }
            let Ok(t) = e.metadata().and_then(|m| m.modified()) else { continue };
            if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                best = Some((t, e.path()));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// The torch/flash LED (white:flash on the G8X), with its top brightness
pub fn torch_led() -> Option<(PathBuf, u32)> {
    let rd = std::fs::read_dir("/sys/class/leds").ok()?;
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if n.contains("flash") || n.contains("torch") {
            let max = std::fs::read_to_string(e.path().join("max_brightness")).ok()?.trim().parse().ok()?;
            return Some((e.path(), max));
        }
    }
    None
}

pub fn set_torch(on: bool) {
    if let Some((p, max)) = torch_led() {
        let _ = std::fs::write(p.join("brightness"), if on { max.to_string() } else { "0".into() });
    }
}

/// The middle of a frame at 16:9 (the sensor gives 4:3): the long side
/// stays, the short one is cut
pub fn crop_16_9(w: u32, h: u32, rgba: Vec<u8>) -> (u32, u32, Vec<u8>) {
    let Some(img) = image::RgbaImage::from_raw(w, h, rgba.clone()) else { return (w, h, rgba) };
    let (nw, nh) = if w >= h { (w, (w * 9 / 16).min(h)) } else { ((h * 9 / 16).min(w), h) };
    if nw == w && nh == h {
        return (w, h, rgba);
    }
    let cut = image::imageops::crop_imm(&img, (w - nw) / 2, (h - nh) / 2, nw, nh).to_image();
    (nw, nh, cut.into_raw())
}

/// Turn a captured RGBA frame upright and save it as JPEG; gives back a
/// small RGBA thumbnail of it
pub fn save_jpeg(w: u32, h: u32, rgba: Vec<u8>, rot: u32, dst: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("bad frame")?;
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    let rgb = match rot % 360 {
        90 => image::imageops::rotate90(&rgb),
        180 => image::imageops::rotate180(&rgb),
        270 => image::imageops::rotate270(&rgb),
        _ => rgb,
    };
    let tmp = dst.with_extension("part");
    let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let mut wr = std::io::BufWriter::new(f);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut wr, 92).encode_image(&rgb).map_err(|e| e.to_string())?;
    drop(wr);
    std::fs::rename(&tmp, dst).map_err(|e| e.to_string())?;
    let t = image::DynamicImage::ImageRgb8(rgb).thumbnail(160, 160).to_rgba8();
    Ok((t.width(), t.height(), t.into_raw()))
}

#[cfg(feature = "native")]
pub use real::{Preview, Rec, Still};

#[cfg(feature = "native")]
mod real {
    use super::{flip_method, CamInfo};
    use crate::camera_preview::{Frame, Latest};
    use crate::media;
    use gstreamer as gst;
    use gstreamer::prelude::*;
    use gstreamer_app as gst_app;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn make(name: &str) -> Result<gst::Element, String> {
        gst::ElementFactory::make(name).build().map_err(|_| format!("GStreamer element {name} missing"))
    }

    fn source(cam: &CamInfo) -> Result<gst::Element, String> {
        let src = make("libcamerasrc")?;
        src.set_property("camera-name", &cam.id);
        Ok(src)
    }

    fn rgba_caps(w: u32, h: u32) -> gst::Caps {
        gst::Caps::builder("video/x-raw").field("format", "RGBA").field("width", w as i32).field("height", h as i32).build()
    }

    fn appsink<F>(on_sample: F) -> gst_app::AppSink
    where
        F: Fn(&gst::Sample) + Send + Sync + 'static,
    {
        let sink = gst_app::AppSink::builder()
            .max_buffers(1)
            .drop(true)
            .sync(false)
            .enable_last_sample(false)
            .build();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |s| {
                    let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    on_sample(&sample);
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        sink
    }

    /// The running camera: preview only, or preview and recording
    pub struct Preview {
        pipe: gst::Pipeline,
        pub recording: bool,
        started: Instant,
    }

    pub struct Rec<'a> {
        pub path: &'a Path,
        /// Degrees clockwise for the file
        pub rot: u32,
        pub audio: bool,
    }

    impl Preview {
        /// `rot` clockwise and `mirror` for the screen; with `rec`, the file
        /// gets its own turned (never mirrored) copy of the frames
        pub fn start<F>(cam: &CamInfo, rot: u32, mirror: bool, rec: Option<Rec>, on_frame: F) -> Result<Self, String>
        where
            F: Fn(u32, u32, Vec<u8>) + Send + Sync + 'static,
        {
            if !media::gst_ready() {
                return Err("GStreamer not available".into());
            }
            let sink = appsink(move |sample| {
                if let Some((w, h, rgba)) = media::sample_rgba(sample) { on_frame(w, h, rgba); }
            });
            Self::pipeline(cam, rec, sink, Some(flip_method(rot, mirror)))
        }

        pub(crate) fn viewfinder(cam: &CamInfo, rot: u32, rec: Option<Rec>, frames: &Latest) -> Result<Self, String> {
            if !media::gst_ready() { return Err("GStreamer not available".into()); }
            let publish = frames.publisher();
            let sink = appsink(move |sample| {
                if let Some(frame) = Frame::from_sample(sample, rot, Instant::now()) {
                    publish(frame);
                }
            });
            // libcamerasrc copies padded frames into system memory unless the
            // sink agrees to read the producer's per-buffer plane layout.
            sink.static_pad("sink").unwrap().add_probe(gst::PadProbeType::QUERY_DOWNSTREAM, |_, probe| {
                if let Some(gst::QueryViewMut::Allocation(query)) = probe.query_mut().map(|q| q.view_mut()) {
                    query.add_allocation_meta::<gstreamer_video::VideoMeta>(None);
                    query.add_allocation_meta::<gstreamer_video::VideoCropMeta>(None);
                    return gst::PadProbeReturn::Handled;
                }
                gst::PadProbeReturn::Ok
            });
            Self::pipeline(cam, rec, sink, None)
        }

        fn pipeline(cam: &CamInfo, rec: Option<Rec>, sink: gst_app::AppSink, cpu_flip: Option<&str>) -> Result<Self, String> {
            let pipe = gst::Pipeline::new();
            let src = source(cam)?;
            let caps = make("capsfilter")?;
            let mut formats = rgba_caps(1280, 960);
            if cpu_flip.is_none() {
                formats.make_mut().structure_mut(0).unwrap().set("format", gst::List::new(["RGBA", "RGBx"]));
            }
            caps.set_property("caps", formats);
            pipe.add_many([&src, &caps, sink.upcast_ref()]).map_err(|e| e.to_string())?;
            let display = if let Some(method) = cpu_flip {
                let flip = make("videoflip")?;
                flip.set_property_from_str("method", method);
                pipe.add(&flip).map_err(|e| e.to_string())?;
                flip.link(&sink).map_err(|e| e.to_string())?;
                flip
            } else { sink.upcast() };
            let recording = rec.is_some();
            if let Some(r) = rec {
                let tee = make("tee")?;
                let q1 = make("queue")?;
                q1.set_property_from_str("leaky", "downstream");
                q1.set_property("max-size-buffers", 2u32);
                let q2 = make("queue")?;
                q2.set_property("max-size-time", 2_000_000_000u64);
                q2.set_property("max-size-buffers", 0u32);
                q2.set_property("max-size-bytes", 0u32);
                let vflip = make("videoflip")?;
                vflip.set_property_from_str("method", flip_method(r.rot, false));
                let conv = make("videoconvert")?;
                let i420 = make("capsfilter")?;
                i420.set_property("caps", gst::Caps::builder("video/x-raw").field("format", "I420").build());
                let enc = make("openh264enc")?;
                enc.set_property("bitrate", 8_000_000u32);
                enc.set_property_from_str("complexity", "low");
                let parse = make("h264parse")?;
                let mux = make("mp4mux")?;
                let file = make("filesink")?;
                file.set_property("location", r.path.to_string_lossy().to_string());
                pipe.add_many([&tee, &q1, &q2, &vflip, &conv, &i420, &enc, &parse, &mux, &file]).map_err(|e| e.to_string())?;
                gst::Element::link_many([&src, &caps, &tee]).map_err(|e| e.to_string())?;
                gst::Element::link_many([&tee, &q1, &display]).map_err(|e| e.to_string())?;
                gst::Element::link_many([&tee, &q2, &vflip, &conv, &i420, &enc, &parse, &mux]).map_err(|e| e.to_string())?;
                mux.link(&file).map_err(|e| e.to_string())?;
                if r.audio {
                    let asrc = make("alsasrc")?;
                    let aconv = make("audioconvert")?;
                    let ares = make("audioresample")?;
                    let acaps = make("capsfilter")?;
                    acaps.set_property("caps", gst::Caps::builder("audio/x-raw").field("rate", 48000i32).field("channels", 1i32).build());
                    let aq = make("queue")?;
                    let aenc = make("fdkaacenc").or_else(|_| make("avenc_aac"))?;
                    pipe.add_many([&asrc, &aconv, &ares, &acaps, &aq, &aenc]).map_err(|e| e.to_string())?;
                    gst::Element::link_many([&asrc, &aconv, &ares, &acaps, &aq, &aenc, &mux]).map_err(|e| e.to_string())?;
                }
            } else {
                gst::Element::link_many([&src, &caps, &display]).map_err(|e| e.to_string())?;
            }
            pipe.set_state(gst::State::Playing).map_err(|e| format!("camera did not start: {e}"))?;
            Ok(Preview { pipe, recording, started: Instant::now() })
        }

        pub fn elapsed(&self) -> Duration {
            self.started.elapsed()
        }

        /// The first error on the bus, if any
        pub fn error(&self) -> Option<String> {
            let bus = self.pipe.bus()?;
            while let Some(msg) = bus.pop() {
                if let gst::MessageView::Error(e) = msg.view() {
                    return Some(format!("{} ({})", e.error(), e.debug().map(|d| d.to_string()).unwrap_or_default()));
                }
            }
            None
        }

        /// End the file cleanly (the muxer writes its index on EOS), then stop
        pub fn finish(self) {
            if self.recording {
                self.pipe.send_event(gst::event::Eos::new());
                if let Some(bus) = self.pipe.bus() {
                    let _ = bus.timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos, gst::MessageType::Error]);
                }
            }
            let _ = self.pipe.set_state(gst::State::Null);
        }
    }

    impl Drop for Preview {
        fn drop(&mut self) {
            let _ = self.pipe.set_state(gst::State::Null);
        }
    }

    /// One full-size frame, after `settle` frames for the exposure
    pub struct Still;

    impl Still {
        pub fn grab(cam: &CamInfo, settle: u32) -> Result<(u32, u32, Vec<u8>), String> {
            if !media::gst_ready() {
                return Err("GStreamer not available".into());
            }
            let (mw, mh) = if cam.max.0 > 0 { cam.max } else { (1280, 960) };
            // the software ISP leaves a few columns out at the edge: try the
            // sensor's size less 8, then smaller steps
            let mut last_err = String::new();
            for (w, h) in [((mw - 8) & !3, mh & !1), ((mw - 16) & !3, (mh - 8) & !1), (mw / 2 & !3, mh / 2 & !1)] {
                match Self::try_size(cam, w, h, settle) {
                    Ok(f) => return Ok(f),
                    Err(e) => last_err = e,
                }
            }
            Err(last_err)
        }

        fn try_size(cam: &CamInfo, w: u32, h: u32, settle: u32) -> Result<(u32, u32, Vec<u8>), String> {
            let pipe = gst::Pipeline::new();
            let src = source(cam)?;
            let caps = make("capsfilter")?;
            caps.set_property("caps", rgba_caps(w, h));
            let sink = gst_app::AppSink::builder().max_buffers(2).drop(true).sync(false).build();
            pipe.add_many([&src, &caps, sink.upcast_ref()]).map_err(|e| e.to_string())?;
            gst::Element::link_many([&src, &caps, sink.upcast_ref()]).map_err(|e| e.to_string())?;
            let stop = |p: &gst::Pipeline| {
                let _ = p.set_state(gst::State::Null);
            };
            if pipe.set_state(gst::State::Playing).is_err() {
                stop(&pipe);
                return Err(format!("{w}x{h}: did not start"));
            }
            let t0 = Instant::now();
            let mut n = 0;
            let mut got = None;
            while t0.elapsed() < Duration::from_secs(4) {
                if let Some(bus) = pipe.bus() {
                    while let Some(msg) = bus.pop() {
                        if let gst::MessageView::Error(e) = msg.view() {
                            stop(&pipe);
                            return Err(format!("{w}x{h}: {}", e.error()));
                        }
                    }
                }
                if let Some(s) = sink.try_pull_sample(gst::ClockTime::from_mseconds(200)) {
                    n += 1;
                    got = Some(s);
                    if n > settle {
                        break;
                    }
                }
            }
            let frame = got.as_ref().and_then(media::sample_rgba);
            stop(&pipe);
            frame.ok_or_else(|| format!("{w}x{h}: no frame"))
        }
    }
}
