use crate::{AppWindow, HelperCam};
use image::{imageops, RgbImage};
use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const HELPER: &str = "/usr/libexec/cheip/camera-preview";

struct Frame {
    full: RgbImage,
    small: RgbImage,
    clockwise: u32,
    time: Instant,
}

// A slow compositor skips old frames rather than queuing camera buffers.
#[derive(Default)]
struct Feed {
    frame: Option<Arc<Frame>>,
    error: Option<String>,
    saved: Option<String>,
}
type Session = Arc<Mutex<Feed>>;

fn read_frames(pipe: impl Read, feed: &Session) -> io::Result<()> {
    let mut input = BufReader::new(pipe);
    let mut header = String::new();
    (&mut input).take(64).read_line(&mut header)?;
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
    loop {
        let mut full = RgbImage::new(width, height);
        input.read_exact(full.as_mut())?;
        let scale = width.max(height).div_ceil(640);
        let small = imageops::resize(&full, (width / scale).max(1), (height / scale).max(1), imageops::FilterType::Nearest);
        feed.lock().unwrap().frame = Some(Arc::new(Frame { full, small, clockwise, time: Instant::now() }));
        std::thread::sleep(Duration::from_millis(70));
    }
}

fn start(lens: &str, feed: Session) -> io::Result<Child> {
    let mut child = Command::new(HELPER).arg(lens).stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let pipe = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        if let Err(e) = read_frames(pipe, &feed) {
            eprintln!("camera: {e}");
            let mut feed = feed.lock().unwrap();
            feed.frame = None;
            feed.error = Some("Camera stream stopped".into());
        }
    });
    Ok(child)
}

fn stop(mut child: Child) {
    // cam handles SIGINT by stopping requests and releasing the camera.
    unsafe { libc::kill(child.id() as i32, libc::SIGINT); }
    for _ in 0..25 {
        if matches!(child.try_wait(), Ok(Some(_))) { return; }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn rotate(image: &RgbImage, clockwise: u32) -> RgbImage {
    match clockwise {
        90 => imageops::rotate90(image),
        180 => imageops::rotate180(image),
        270 => imageops::rotate270(image),
        _ => image.clone(),
    }
}

fn save_photo(frame: &Frame, clockwise: u32, dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    fs::create_dir_all(dir)?;
    let stem = chrono::Local::now().format("IMG_%Y%m%d_%H%M%S_%f").to_string();
    let path = dir.join(format!("{stem}.jpg"));
    let pending = dir.join(format!(".{stem}.partial"));
    let mut out = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&pending)?;
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let rgb = rotate(&frame.full, clockwise);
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

pub(crate) fn available() -> bool {
    Path::new(HELPER).is_file()
}

pub(crate) fn wire(ui: &AppWindow) {
    let cam = ui.global::<HelperCam>();
    cam.set_available(true);
    let (tx, rx) = mpsc::channel::<Option<(String, Session)>>();
    std::thread::spawn(move || {
        let mut child = None;
        for request in rx {
            if let Some(previous) = child.take() { stop(previous); }
            if let Some((lens, feed)) = request {
                match start(&lens, feed.clone()) {
                    Ok(next) => child = Some(next),
                    Err(e) => feed.lock().unwrap().error = Some(format!("Couldn't start camera: {e}")),
                }
            }
        }
        if let Some(last) = child { stop(last); }
    });

    let current = Rc::new(RefCell::new(None::<Session>));
    let displayed = Rc::new(RefCell::new(None::<(Arc<Frame>, u32)>));
    let weak = ui.as_weak();
    let session = current.clone();
    let picture = displayed.clone();
    cam.on_select(move |lens| {
        let Some(ui) = weak.upgrade() else { return };
        let cam = ui.global::<HelperCam>();
        picture.borrow_mut().take();
        cam.set_ready(false);
        cam.set_preview(Image::default());
        cam.set_saving(false);
        cam.set_message("Opening camera…".into());
        let allowed = crate::perms::allowed("camera", "cam");
        if !allowed {
            cam.set_message(crate::i18n::tr("The camera is turned off for this app in Settings > Apps").into());
        }
        let feed = (!lens.is_empty() && allowed).then(Session::default);
        *session.borrow_mut() = feed.clone();
        let _ = tx.send(feed.map(|feed| (lens.to_string(), feed)));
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
            cam.set_saving(false);
            cam.set_message(msg.into());
        }
        if let Some(error) = &feed.error {
            picture.borrow_mut().take();
            cam.set_ready(false);
            cam.set_message(error.as_str().into());
            return;
        }
        let Some(frame) = feed.frame.clone() else { return };
        drop(feed);
        if frame.time.elapsed() > Duration::from_secs(2) {
            picture.borrow_mut().take();
            cam.set_ready(false);
            cam.set_message("Waiting for camera…".into());
            return;
        }
        let degrees = (frame.clockwise + 360 - crate::ctl_rotate::current()) % 360;
        if picture.borrow().as_ref().is_some_and(|(f, d)| Arc::ptr_eq(f, &frame) && *d == degrees) { return; }
        let rgb = rotate(&frame.small, degrees);
        let pixels = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(rgb.as_raw(), rgb.width(), rgb.height());
        cam.set_preview(Image::from_rgb8(pixels));
        if !cam.get_ready() { cam.set_message("".into()); }
        cam.set_ready(true);
        *picture.borrow_mut() = Some((frame, degrees));
    });
    let weak = ui.as_weak();
    cam.on_capture(move || {
        let Some(ui) = weak.upgrade() else { return };
        let cam = ui.global::<HelperCam>();
        let Some((frame, degrees)) = displayed.borrow().clone() else { return };
        let Some(feed) = current.borrow().clone() else { return };
        if cam.get_saving() || frame.time.elapsed() > Duration::from_secs(2) { return; }
        cam.set_saving(true);
        cam.set_message("Saving…".into());
        std::thread::spawn(move || {
            let dir = crate::files::home().join("Pictures/Camera");
            let result = match save_photo(&frame, degrees, &dir) {
                Ok(_) => "Saved to Pictures/Camera".into(),
                Err(e) => format!("Couldn't save photo: {e}"),
            };
            feed.lock().unwrap().saved = Some(result);
        });
    });
}
