use crate::{AppWindow, HelperCam};
use image::{imageops, RgbImage};
use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const HELPER: &str = "/usr/libexec/cheip/camera-preview";
const REAR_STILL: &str = "/usr/libexec/cheip/camera-still-back";
const RECORD: &str = "/usr/libexec/cheip/camera-record";
const VIEWFINDER: &str = "/usr/libexec/cheip/camera-viewfinder";

enum Pixels {
    Rgb(SharedPixelBuffer<Rgb8Pixel>),
    Camera(crate::camera_dmabuf::Buffer),
}

impl Pixels {
    fn snapshot(&self) -> io::Result<RgbImage> {
        match self {
            Self::Rgb(p) => Ok(RgbImage::from_raw(p.width(), p.height(), p.as_bytes().to_vec()).unwrap()),
            Self::Camera(buffer) => buffer.snapshot(),
        }
    }
}

struct Frame {
    pixels: Pixels,
    clockwise: u32,
    time: Instant,
}

struct Presented {
    frame: Arc<Frame>,
    degrees: u32,
    texture: Option<crate::ctl_wl::gpu::Tex>,
}

impl Drop for Presented {
    fn drop(&mut self) {
        if let Some(tex) = self.texture.take() {
            crate::ctl_wl::gpu::release_camera_texture(tex);
        }
    }
}

// A slow compositor skips old frames rather than queuing camera buffers.
#[derive(Default)]
struct Feed {
    frame: Option<Arc<Frame>>,
    error: Option<String>,
    saved: Option<String>,
    rear_still: bool,
    stopping: bool,
}
type Session = Arc<Mutex<Feed>>;

fn stream_ended(feed: &Session, error: io::Error) {
    let mut feed = feed.lock().unwrap();
    feed.frame = None;
    if !feed.stopping {
        eprintln!("camera: preview stream ended: {error}");
        feed.error = Some("Camera stream stopped".into());
    }
}

fn read_header(input: &mut impl BufRead) -> io::Result<(u32, u32, u32)> {
    let mut header = String::new();
    input.take(64).read_line(&mut header)?;
    let fields: Vec<_> = header.split_whitespace().collect();
    let invalid = || io::Error::other("Invalid camera stream format");
    let ["RGB8", w, h, degrees] = fields[..] else { return Err(invalid()) };
    let width: u32 = w.parse().map_err(|_| invalid())?;
    let height: u32 = h.parse().map_err(|_| invalid())?;
    let clockwise: u32 = degrees.parse().map_err(|_| invalid())?;
    if !header.ends_with('\n') || width == 0 || height == 0 ||
        u64::from(width) * u64::from(height) > 16_000_000 || !matches!(clockwise, 0 | 90 | 180 | 270) {
        return Err(invalid());
    }
    Ok((width, height, clockwise))
}

fn read_frames(pipe: impl Read, feed: &Session) -> io::Result<()> {
    let mut input = BufReader::new(pipe);
    let (width, height, clockwise) = read_header(&mut input)?;
    loop {
        // Drain complete frames at camera speed. Only the newest one is
        // presented, and the renderer can share its unrotated pixels.
        let mut pixels = SharedPixelBuffer::new(width, height);
        input.read_exact(pixels.make_mut_bytes())?;
        feed.lock().unwrap().frame = Some(Arc::new(Frame { pixels: Pixels::Rgb(pixels), clockwise, time: Instant::now() }));
    }
}

struct Preview {
    child: Child,
    reader: std::thread::JoinHandle<()>,
    movie: Option<(PathBuf, PathBuf)>,
    feed: Session,
    lens: String,
}

fn camera_socket() -> io::Result<(Arc<OwnedFd>, Stdio)> {
    use smithay::reexports::rustix::net::{socketpair, AddressFamily, SocketFlags, SocketType};
    let (socket, helper) = socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, SocketFlags::CLOEXEC, None)?;
    Ok((Arc::new(socket), Stdio::from(helper)))
}

fn read_buffers(socket: Arc<OwnedFd>, mut buffer: crate::camera_dmabuf::Buffer, feed: &Session) -> io::Result<()> {
    loop {
        feed.lock().unwrap().frame = Some(Arc::new(Frame {
            clockwise: buffer.clockwise, time: buffer.captured, pixels: Pixels::Camera(buffer),
        }));
        buffer = crate::camera_dmabuf::Buffer::receive(&socket)?;
    }
}

fn start_viewfinder(lens: &str, feed: Session) -> io::Result<Preview> {
    use crate::camera_dmabuf::Buffer;
    let (socket, helper) = camera_socket()?;
    let mut child = Command::new(VIEWFINDER).arg(lens).stdin(helper).stdout(Stdio::null()).spawn()?;
    // Confirm the device/format works before switching away from the RGB helper.
    let mut pollfd = libc::pollfd { fd: socket.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let first = if unsafe { libc::poll(&mut pollfd, 1, 4500) } > 0 {
        Buffer::receive(&socket)
    } else { Err(io::ErrorKind::TimedOut.into()) };
    let first = match first {
        Ok(buffer) => buffer,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let target = feed.clone();
    let reader = std::thread::spawn(move || {
        if let Err(error) = read_buffers(socket, first, &target) {
            stream_ended(&target, error);
        }
    });
    Ok(Preview { child, reader, movie: None, feed, lens: lens.into() })
}

fn start(lens: &str, feed: Session, record: Option<(u32, bool, mpsc::Sender<Request>)>) -> io::Result<Preview> {
    // stop() joined the previous reader before this session can be reused.
    feed.lock().unwrap().stopping = false;
    if record.is_none() && Path::new(VIEWFINDER).is_file() {
        match start_viewfinder(lens, feed.clone()) {
            Ok(preview) => return Ok(preview),
            Err(e) => eprintln!("camera: shared-buffer viewfinder unavailable: {e}"),
        }
    }
    let mut cmd = Command::new(if record.is_some() { RECORD } else { HELPER });
    cmd.arg(lens).stdin(Stdio::null()).stdout(Stdio::piped());
    let socket = if record.is_some() && Path::new(VIEWFINDER).is_file() {
        let (socket, helper) = camera_socket()?;
        cmd.stdin(helper).stdout(Stdio::null());
        Some(socket)
    } else { None };
    let movie = if let Some((rotation, mic, _)) = &record {
        let path = crate::camera::new_path("Videos", "VID", "mp4");
        let pending = path.with_file_name(format!(".{}.partial", path.file_name().unwrap().to_string_lossy()));
        OpenOptions::new().write(true).create_new(true).mode(0o600).open(&pending)?;
        cmd.arg(rotation.to_string()).arg(if *mic { "audio" } else { "silent" }).arg(&pending);
        if socket.is_some() { cmd.arg("--dma-preview"); }
        Some((pending, path))
    } else { None };
    let mut child = cmd.spawn().inspect_err(|_| {
        if let Some((pending, _)) = &movie { let _ = fs::remove_file(pending); }
    })?;
    let pipe = child.stdout.take();
    let reader_feed = feed.clone();
    let ended = record.map(|(_, _, tx)| (tx, child.id()));
    let reader = std::thread::spawn(move || {
        let result = match socket {
            Some(socket) => crate::camera_dmabuf::Buffer::receive(&socket)
                .and_then(|first| read_buffers(socket, first, &reader_feed)),
            None => read_frames(pipe.unwrap(), &reader_feed),
        };
        if let Err(e) = result {
            stream_ended(&reader_feed, e);
        }
        if let Some((tx, pid)) = ended { let _ = tx.send(Request::Ended(pid)); }
    });
    Ok(Preview { child, reader, movie, feed, lens: lens.into() })
}

fn stop(preview: Preview) {
    let Preview { mut child, reader, movie, feed, .. } = preview;
    // Closing this stream is part of handing the sensor to the next helper.
    feed.lock().unwrap().stopping = true;
    // A movie needs time to drain the encoder and write the MP4 index.
    if matches!(child.try_wait(), Ok(None)) { unsafe { libc::kill(child.id() as i32, libc::SIGINT); } }
    for _ in 0..if movie.is_some() { 500 } else { 100 } {
        if matches!(child.try_wait(), Ok(Some(_))) { break; }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !matches!(child.try_wait(), Ok(Some(_))) { let _ = child.kill(); }
    let status = child.wait();
    let _ = reader.join();
    if let Some((pending, path)) = movie {
        let saved = status.and_then(|s| {
            if !s.success() { return Err(io::Error::other("encoder did not finish")); }
            fs::File::open(&pending)?.sync_all()?;
            fs::hard_link(&pending, path)
        });
        let _ = fs::remove_file(pending);
        feed.lock().unwrap().saved = Some(match saved {
            Ok(()) => "Saved to Videos".into(),
            Err(e) => format!("Couldn't save video: {e}"),
        });
    }
}

fn rotate(image: &RgbImage, clockwise: u32) -> RgbImage {
    match clockwise {
        90 => imageops::rotate90(image),
        180 => imageops::rotate180(image),
        270 => imageops::rotate270(image),
        _ => image.clone(),
    }
}

fn save_photo(frame: &RgbImage, clockwise: u32, dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    fs::create_dir_all(dir)?;
    let stem = chrono::Local::now().format("IMG_%Y%m%d_%H%M%S_%f").to_string();
    let path = dir.join(format!("{stem}.jpg"));
    let pending = dir.join(format!(".{stem}.partial"));
    let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&pending)?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let rgb = rotate(frame, clockwise);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&rgb)?;
        out.flush()?;
        out.sync_all()?;
        fs::hard_link(&pending, &path)?; // publish the complete JPEG without overwriting any file
        Ok(())
    })();
    fs::remove_file(pending)?;
    result?;
    Ok(path)
}

// A still helper owns the sensor only after the preview process has exited.
// It returns one frame using the same RGB8 layout as the preview helper.
fn rear_still(rotation: u32) -> Result<(), Box<dyn std::error::Error>> {
    let mut child = Command::new(REAR_STILL).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let frame = (|| -> io::Result<_> {
        let mut input = BufReader::new(child.stdout.take().unwrap());
        let (width, height, clockwise) = read_header(&mut input)?;
        let mut rgb = RgbImage::new(width, height);
        input.read_exact(rgb.as_mut())?;
        Ok((rgb, clockwise))
    })();
    if !child.wait()?.success() { return Err("Rear camera capture failed".into()); }
    let (rgb, clockwise) = frame?;
    save_photo(&rgb, (clockwise + 360 - rotation) % 360, &crate::files::home().join("Pictures/Camera"))?;
    Ok(())
}

enum Request {
    Preview(Option<(String, Session)>),
    RearStill(Session, u32),
    Record(String, Session, u32, bool, mpsc::Sender<Request>),
    Ended(u32),
}

pub(crate) fn available() -> bool {
    Path::new(HELPER).is_file()
}

pub(crate) fn wire(ui: &AppWindow) {
    let cam = ui.global::<HelperCam>();
    cam.set_available(true);
    cam.set_video_available(Path::new(RECORD).is_file());
    let (tx, rx) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        let mut child: Option<Preview> = None;
        for request in rx {
            let request = match request {
                Request::Ended(pid) => match &child {
                    Some(p) if p.child.id() == pid => Request::Preview(Some((p.lens.clone(), p.feed.clone()))),
                    _ => continue, // completion from a previous lens or session
                },
                other => other,
            };
            if let Some(previous) = child.take() { stop(previous); }
            let mut record = None;
            let next = match request {
                Request::Preview(next) => next,
                Request::Ended(_) => unreachable!(),
                Request::Record(lens, feed, rotation, mic, tx) => {
                    record = Some((rotation, mic, tx));
                    Some((lens, feed))
                }
                Request::RearStill(feed, rotation) => {
                    let result = rear_still(rotation);
                    let mut state = feed.lock().unwrap();
                    state.frame = None;
                    state.error = None;
                    state.saved = Some(match result {
                        Ok(()) => "Saved to Pictures/Camera".into(),
                        Err(e) => format!("Couldn't save photo: {e}"),
                    });
                    drop(state);
                    Some(("back".into(), feed))
                }
            };
            if let Some((lens, feed)) = next {
                feed.lock().unwrap().error = None;
                let recording = record.is_some();
                match start(&lens, feed.clone(), record) {
                    Ok(next) => child = Some(next),
                    Err(e) if recording => {
                        feed.lock().unwrap().saved = Some(format!("Couldn't record video: {e}"));
                        match start(&lens, feed.clone(), None) {
                            Ok(next) => child = Some(next),
                            Err(e) => feed.lock().unwrap().error = Some(format!("Couldn't start camera: {e}")),
                        }
                    }
                    Err(e) => feed.lock().unwrap().error = Some(format!("Couldn't start camera: {e}")),
                }
            }
        }
        if let Some(last) = child { stop(last); }
    });

    let current = Rc::new(RefCell::new(None::<Session>));
    let displayed = Rc::new(RefCell::new(None::<Presented>));
    let weak = ui.as_weak();
    let session = current.clone();
    let picture = displayed.clone();
    let select_tx = tx.clone();
    cam.on_select(move |lens| {
        let Some(ui) = weak.upgrade() else { return };
        let cam = ui.global::<HelperCam>();
        cam.set_ready(false);
        cam.set_preview(Image::default());
        picture.borrow_mut().take();
        cam.set_saving(false);
        cam.set_recording(false);
        cam.set_message("".into());
        let allowed = crate::perms::allowed("camera", "cam");
        if !allowed {
            cam.set_message(crate::i18n::tr("The camera is turned off for this app in Settings > Apps").into());
        }
        let feed = (!lens.is_empty() && allowed).then(|| Arc::new(Mutex::new(Feed {
            rear_still: lens == "back" && Path::new(REAR_STILL).is_file(),
            ..Feed::default()
        })));
        *session.borrow_mut() = feed.clone();
        let _ = select_tx.send(Request::Preview(feed.map(|feed| (lens.to_string(), feed))));
    });
    let weak = ui.as_weak();
    let session = current.clone();
    let picture = displayed.clone();
    cam.on_refresh(move || {
        let Some(ui) = weak.upgrade() else { return };
        let s = session.borrow();
        let Some(feed) = s.as_ref() else { return };
        let cam = ui.global::<HelperCam>();
        let mut feed = feed.lock().unwrap();
        if let Some(msg) = feed.saved.take() {
            cam.set_recording(false);
            cam.set_saving(false);
            cam.set_message(msg.into());
        }
        // The rear shutter released its viewfinder; a final old frame must
        // not reopen it during capture. Front snapshots keep their live view.
        if cam.get_saving() && !cam.get_ready() { return; }
        if let Some(error) = &feed.error {
            cam.set_preview(Image::default());
            picture.borrow_mut().take();
            cam.set_ready(false);
            cam.set_message(error.as_str().into());
            return;
        }
        let Some(frame) = feed.frame.clone() else { return };
        drop(feed);
        if frame.time.elapsed() > Duration::from_secs(2) {
            cam.set_preview(Image::default());
            picture.borrow_mut().take();
            cam.set_ready(false);
            return;
        }
        let degrees = (frame.clockwise + 360 - crate::ctl_rotate::current()) % 360;
        if picture.borrow().as_ref().is_some_and(|p| Arc::ptr_eq(&p.frame, &frame) && p.degrees == degrees) { return; }
        let (image, texture) = match &frame.pixels {
            Pixels::Rgb(pixels) => (Image::from_rgb8(pixels.clone()), None),
            Pixels::Camera(buffer) => match buffer.texture() {
                Some((image, tex)) => {
                    if picture.borrow().as_ref().is_none_or(|p| p.texture.is_none()) {
                        eprintln!("camera: presenting camera DMA buffers on GPU");
                    }
                    (image, Some(tex))
                }
                None => {
                    let Ok(rgb) = buffer.snapshot() else { return };
                    let pixels = SharedPixelBuffer::clone_from_slice(rgb.as_raw(), rgb.width(), rgb.height());
                    (Image::from_rgb8(pixels), None)
                }
            }
        };
        let inset = match (&frame.pixels, &texture) {
            (Pixels::Camera(buffer), Some(_)) => buffer.inset(),
            _ => 0,
        };
        cam.set_preview_inset(inset as i32);
        cam.set_preview_rotation(degrees as i32);
        cam.set_preview(image);
        cam.set_ready(true);
        *picture.borrow_mut() = Some(Presented { frame, degrees, texture });
    });
    let weak = ui.as_weak();
    cam.on_capture(move || {
        let Some(ui) = weak.upgrade() else { return };
        let cam = ui.global::<HelperCam>();
        let Some(feed) = current.borrow().clone() else { return };
        let lens = if cam.get_front() { "front" } else { "back" };
        if cam.get_recording() {
            cam.set_recording(false);
            cam.set_saving(true);
            cam.set_message("Saving video…".into());
            let _ = tx.send(Request::Preview(Some((lens.into(), feed))));
            return;
        }
        let Some((frame, degrees)) = displayed.borrow().as_ref().map(|p| (p.frame.clone(), p.degrees)) else { return };
        if cam.get_saving() || frame.time.elapsed() > Duration::from_secs(2) { return; }
        if cam.get_video_mode() && cam.get_video_available() {
            cam.set_recording(true);
            cam.set_message("Recording…".into());
            let _ = tx.send(Request::Record(lens.into(), feed, degrees, crate::perms::allowed("camera", "mic"), tx.clone()));
            return;
        }
        cam.set_saving(true);
        if feed.lock().unwrap().rear_still {
            cam.set_ready(false);
            cam.set_preview(Image::default());
            displayed.borrow_mut().take();
            cam.set_message("Taking photo…".into());
            let _ = tx.send(Request::RearStill(feed, crate::ctl_rotate::current()));
            return;
        }
        cam.set_message("Saving…".into());
        std::thread::spawn(move || {
            let dir = crate::files::home().join("Pictures/Camera");
            let snapshot = frame.pixels.snapshot().map_err(Box::<dyn std::error::Error>::from);
            let result = match snapshot.and_then(|rgb| save_photo(&rgb, degrees, &dir)) {
                Ok(_) => "Saved to Pictures/Camera".into(),
                Err(e) => format!("Couldn't save photo: {e}"),
            };
            feed.lock().unwrap().saved = Some(result);
        });
    });
}
