//! Camera app: the preview runs while the app is open and the screen on,
//! the shutter takes a photo or starts and stops a video, the buttons flip
//! between front and rear and step through the rear lenses.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::camera::{self, CamInfo, Preview, Rec, Still};
use crate::camera_preview::{Latest, Presented};
use crate::controller::ui_handle;
use crate::{AppWindow, Cam, Shell};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

/// A photo is being taken: the preview stays off until the frame is in
static CAPTURING: AtomicBool = AtomicBool::new(false);
/// The microphone works in recordings (off after one failed)
static REC_AUDIO: AtomicBool = AtomicBool::new(true);

#[derive(Default)]
struct St {
    cams: Vec<CamInfo>,
    idx: usize,
    /// The rear lens to go back to from the front camera
    rear: usize,
    preview: Option<Preview>,
    frames: Latest,
    shown: Option<Presented>,
    /// Screen rotation the preview was started for
    ui_rot: u32,
    retry_at: Option<Instant>,
    rec_path: Option<PathBuf>,
    rec_audio: bool,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

fn image(w: u32, h: u32, data: &[u8]) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(data, w, h))
}

fn refresh() {
    let Some(ui) = ui_handle() else { return };
    ST.with(|st| {
        let mut s = st.borrow_mut();
        if s.preview.is_none() { return; }
        let Some(frame) = s.frames.get() else { return };
        if s.shown.as_ref().is_some_and(|p| std::sync::Arc::ptr_eq(&frame, &p.frame)) { return; }
        let degrees = frame.clockwise;
        let Ok((image, shown)) = Presented::new(frame, degrees, s.shown.as_ref()) else { return };
        let c = ui.global::<Cam>();
        c.set_frame_rotation(degrees as i32);
        c.set_frame_mirror(c.get_front());
        c.set_frame_crop(shown.crop.clone());
        c.set_frame(image);
        c.set_live(true);
        s.shown = Some(shown);
    });
}

/// Clockwise degrees for photos and videos: the sensor's turn, less the
/// screen's when the phone is held on its side
fn total_rot(cam: &CamInfo, ui_rot: u32) -> u32 {
    (cam.rotation + 360 - ui_rot % 360) % 360
}

fn push_labels(ui: &AppWindow, s: &St) {
    let c = ui.global::<Cam>();
    let Some(cam) = s.cams.get(s.idx) else { return };
    let mp = cam.mp();
    c.set_label(if mp > 0 { format!("{mp} MP · 4:3").into() } else { "4:3".into() });
    c.set_front(cam.front);
    let rears = s.cams.iter().filter(|c| !c.front).count();
    c.set_lens(if !cam.front && rears > 1 { cam.lens_label().into() } else { "".into() });
    // every lens on the side in use, as pills over the picture
    let side: Vec<usize> = (0..s.cams.len()).filter(|&i| s.cams[i].front == cam.front).collect();
    let labels: Vec<slint::SharedString> = side.iter().map(|&i| s.cams[i].lens_label().into()).collect();
    c.set_lens_cur(side.iter().position(|&i| i == s.idx).unwrap_or(0) as i32);
    c.set_lenses(slint::ModelRc::new(slint::VecModel::from(labels)));
    c.set_can_flip(s.cams.iter().any(|c| c.front) && rears > 0);
    c.set_has_flash(!cam.front && camera::torch_led().is_some());
}

fn clear_frame(ui: &AppWindow, s: &mut St) {
    let c = ui.global::<Cam>();
    c.set_live(false);
    c.set_frame(Image::default());
    s.shown = None;
    // A late callback from a previous session can only write its own slot.
    s.frames = Latest::default();
}

fn stop_preview(ui: &AppWindow, s: &mut St) {
    clear_frame(ui, s);
    if let Some(p) = s.preview.take() {
        p.finish();
    }
}

/// Leaving the app or switching camera: a recording ends and is kept
fn stop_all(ui: &AppWindow, s: &mut St) {
    if s.preview.as_ref().is_some_and(|p| p.recording) {
        stop_recording(ui, s);
    }
    stop_preview(ui, s);
    camera::set_torch(false);
    ui.global::<Cam>().set_live(false);
}

fn start_preview(ui: &AppWindow, s: &mut St) {
    let Some(cam) = s.cams.get(s.idx).cloned() else { return };
    // Settings > Apps > Camera: the camera itself can be turned off
    if !crate::perms::allowed("camera", "cam") {
        ui.global::<Cam>().set_message(crate::i18n::tr("The camera is turned off for this app in Settings > Apps").into());
        s.retry_at = Some(Instant::now() + Duration::from_secs(3));
        return;
    }
    s.ui_rot = crate::ctl_rotate::current();
    let rot = total_rot(&cam, s.ui_rot);
    match Preview::viewfinder(&cam, rot, None, &s.frames) {
        Ok(p) => {
            s.preview = Some(p);
            s.retry_at = None;
            let c = ui.global::<Cam>();
            c.set_message("".into());
            if c.get_flash() == 2 && !cam.front {
                camera::set_torch(true);
            }
        }
        Err(e) => {
            eprintln!("camera: {e}");
            ui.global::<Cam>().set_message(format!("Camera not ready: {e}").into());
            s.retry_at = Some(Instant::now() + Duration::from_secs(3));
        }
    }
}

fn start_recording(ui: &AppWindow, s: &mut St) {
    let Some(cam) = s.cams.get(s.idx).cloned() else { return };
    stop_preview(ui, s);
    let path = camera::new_path("Videos", "VID", "mp4");
    s.ui_rot = crate::ctl_rotate::current();
    let rot = total_rot(&cam, s.ui_rot);
    let audio = REC_AUDIO.load(Ordering::Relaxed) && crate::perms::allowed("camera", "mic");
    let rec = Rec { path: &path, rot, audio };
    match Preview::viewfinder(&cam, rot, Some(rec), &s.frames) {
        Ok(p) => {
            eprintln!("camera: recording {} (audio {audio})", path.display());
            s.preview = Some(p);
            s.rec_path = Some(path);
            s.rec_audio = audio;
            let c = ui.global::<Cam>();
            c.set_recording(true);
            c.set_rec_time("0:00".into());
        }
        Err(e) => {
            eprintln!("camera: recording did not start: {e}");
            let _ = std::fs::remove_file(&path);
            if audio {
                // most likely the microphone: try again without it
                REC_AUDIO.store(false, Ordering::Relaxed);
                start_recording(ui, s);
            } else {
                ui.global::<Cam>().set_message(crate::i18n::tr("Video recording is not available").into());
            }
        }
    }
}

fn stop_recording(ui: &AppWindow, s: &mut St) {
    let Some(p) = s.preview.take() else { return };
    let c = ui.global::<Cam>();
    c.set_recording(false);
    // A thumbnail outlives the capture session; don't retain a borrowed GL
    // texture (or a slot in the camera pool) for it.
    if let Some(shown) = &s.shown {
        if let Ok(rgb) = shown.frame.snapshot() {
            let thumb = image::DynamicImage::ImageRgb8(rgb).thumbnail(160, 160);
            let thumb = match shown.degrees {
                90 => thumb.rotate90(), 180 => thumb.rotate180(), 270 => thumb.rotate270(), _ => thumb,
            };
            let thumb = if c.get_front() { thumb.fliph() } else { thumb }.to_rgba8();
            c.set_last(image(thumb.width(), thumb.height(), thumb.as_raw()));
            c.set_has_last(true);
        }
    }
    clear_frame(ui, s);
    let path = s.rec_path.take();
    // closing the file takes a moment: off the interface thread, and the
    // preview waits until the camera is free again
    CAPTURING.store(true, Ordering::Release);
    std::thread::spawn(move || {
        p.finish();
        if let Some(path) = path {
            eprintln!("camera: saved {}", path.display());
        }
        CAPTURING.store(false, Ordering::Release);
    });
}

fn take_photo(ui: &AppWindow, s: &mut St) {
    let Some(cam) = s.cams.get(s.idx).cloned() else { return };
    let c = ui.global::<Cam>();
    if c.get_busy() {
        return;
    }
    c.set_busy(true);
    CAPTURING.store(true, Ordering::Release);
    stop_preview(ui, s);
    let rot = total_rot(&cam, crate::ctl_rotate::current());
    let wide = c.get_aspect() == 1;
    let flash = c.get_flash() == 1 && !cam.front;
    let torch = c.get_flash() == 2 && !cam.front;
    std::thread::spawn(move || {
        if flash {
            camera::set_torch(true);
        }
        let got = Still::grab(&cam, 8);
        if flash {
            camera::set_torch(false);
        }
        // the camera is free: the preview comes back while the photo is saved
        CAPTURING.store(false, Ordering::Release);
        let res = got.and_then(|(w, h, data)| {
            let path = camera::new_path("Pictures", "IMG", "jpg");
            let (w, h, data) = if wide { camera::crop_16_9(w, h, data) } else { (w, h, data) };
            camera::save_jpeg(w, h, data, rot, &path).map(|thumb| (path, thumb))
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_handle() else { return };
            let c = ui.global::<Cam>();
            c.set_busy(false);
            match res {
                Ok((path, (tw, th, td))) => {
                    eprintln!("camera: saved {}", path.display());
                    c.set_last(image(tw, th, &td));
                    c.set_has_last(true);
                }
                Err(e) => {
                    eprintln!("camera: photo failed: {e}");
                    c.set_message(crate::i18n::tr("The photo could not be taken").into());
                }
            }
            if torch {
                camera::set_torch(true);
            }
        });
    });
}

fn pref_i(key: &str) -> i32 {
    crate::controller::shared().and_then(|st| st.try_borrow().ok().and_then(|s| s.store.data.prefs.get(key).and_then(|v| v.parse().ok()))).unwrap_or(0)
}

fn set_pref_i(key: &str, v: i32) {
    if let Some(st) = crate::controller::shared() {
        if let Ok(mut st) = st.try_borrow_mut() {
            st.store.data.prefs.insert(key.into(), v.to_string());
            st.store.save();
        }
    }
}

thread_local! {
    static COUNT: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// The self-timer stops (a second tap on the shutter, leaving the app)
fn stop_countdown(ui: &AppWindow) {
    COUNT.with(|c| c.borrow_mut().take());
    ui.global::<Cam>().set_counting(0);
}

/// The self-timer: the seconds over the picture, then the photo
fn start_countdown(ui: &AppWindow, secs: i32) {
    ui.global::<Cam>().set_counting(secs);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
        let Some(ui) = ui_handle() else { return };
        let c = ui.global::<Cam>();
        let sh = ui.global::<Shell>();
        if !(sh.get_app_open() && sh.get_app_id() == "camera") {
            stop_countdown(&ui);
            return;
        }
        let left = c.get_counting() - 1;
        if left > 0 {
            c.set_counting(left);
            ui.global::<Shell>().invoke_haptic();
            return;
        }
        stop_countdown(&ui);
        ST.with(|st| take_photo(&ui, &mut st.borrow_mut()));
    });
    COUNT.with(|c| *c.borrow_mut() = Some(t));
}

/// Every 250 ms on the interface thread
fn tick() {
    let Some(ui) = ui_handle() else { return };
    let sh = ui.global::<Shell>();
    let c = ui.global::<Cam>();
    let want = c.get_available() && sh.get_app_open() && sh.get_app_id() == "camera" && !sh.get_screen_off();
    ST.with(|st| {
        let mut s = st.borrow_mut();
        if !want {
            if s.preview.is_some() || c.get_live() {
                stop_all(&ui, &mut s);
            }
            if c.get_review() && !sh.get_app_open() {
                c.set_review(false);
            }
            return;
        }
        if c.get_level() {
            match crate::ctl_rotate::roll_deg() {
                Some(r) => {
                    // a little smoothing: the sensor is read four times a second
                    c.set_roll(if c.get_roll_ok() { c.get_roll() * 0.4 + r * 0.6 } else { r });
                    c.set_roll_ok(true);
                }
                None => c.set_roll_ok(false),
            }
        }
        let running = s.preview.as_ref().map(|p| (p.error(), p.recording, p.elapsed()));
        if let Some((err, recording, elapsed)) = running {
            if let Some(e) = err {
                eprintln!("camera: {e}");
                let early = recording && s.rec_audio && elapsed < Duration::from_secs(3);
                if early {
                    // the microphone failed: the same video again without sound
                    REC_AUDIO.store(false, Ordering::Relaxed);
                    let path = s.rec_path.take();
                    clear_frame(&ui, &mut s);
                    s.preview.take();
                    if let Some(path) = path {
                        let _ = std::fs::remove_file(path);
                    }
                    start_recording(&ui, &mut s);
                } else {
                    if recording {
                        stop_recording(&ui, &mut s);
                    }
                    stop_preview(&ui, &mut s);
                    c.set_message(crate::i18n::tr("Camera stopped").into());
                    s.retry_at = Some(Instant::now() + Duration::from_secs(3));
                }
                return;
            }
            if recording {
                let t = elapsed.as_secs();
                c.set_rec_time(format!("{}:{:02}", t / 60, t % 60).into());
            } else if crate::ctl_rotate::current() != s.ui_rot {
                // the phone turned: the picture turns with it
                stop_preview(&ui, &mut s);
            }
            return;
        }
        if CAPTURING.load(Ordering::Acquire) || s.retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        start_preview(&ui, &mut s);
    });
}

fn switch_to(ui: &AppWindow, idx: usize) {
    ST.with(|st| {
        let mut s = st.borrow_mut();
        if idx == s.idx || idx >= s.cams.len() || s.preview.as_ref().is_some_and(|p| p.recording) {
            return;
        }
        stop_preview(ui, &mut s);
        camera::set_torch(false);
        s.idx = idx;
        if !s.cams[idx].front {
            s.rear = idx;
        }
        s.retry_at = None;
        ui.global::<Cam>().set_live(false);
        push_labels(ui, &s);
    });
}

/// `live`: on the phone (not the demo)
pub fn wire(ui: &AppWindow, live: bool) {
    let cams = if live { camera::list() } else { Vec::new() };
    for c in &cams {
        eprintln!("camera: {} {} {} rot {} max {:?}", c.id, c.model, if c.front { "front" } else { "rear" }, c.rotation, c.max);
    }
    let c = ui.global::<Cam>();
    c.set_available(!cams.is_empty());
    c.on_refresh(refresh);
    ST.with(|st| {
        let mut s = st.borrow_mut();
        s.cams = cams;
        push_labels(ui, &s);
    });
    if let Some(p) = camera::latest() {
        // the thumbnail of the newest photo, small, off the interface thread
        std::thread::spawn(move || {
            let Ok(img) = image::open(&p) else { return };
            let t = img.thumbnail(160, 160).to_rgba8();
            let (w, h) = (t.width(), t.height());
            let data = t.into_raw();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_handle() {
                    let c = ui.global::<Cam>();
                    c.set_last(image(w, h, &data));
                    c.set_has_last(true);
                }
            });
        });
    }

    c.on_shutter(|| {
        let Some(ui) = ui_handle() else { return };
        ST.with(|st| {
            let mut s = st.borrow_mut();
            if ui.global::<Cam>().get_mode() == 1 {
                if s.preview.as_ref().is_some_and(|p| p.recording) {
                    stop_recording(&ui, &mut s);
                } else if !CAPTURING.load(Ordering::Acquire) {
                    start_recording(&ui, &mut s);
                }
            } else {
                let c = ui.global::<Cam>();
                if c.get_counting() > 0 {
                    stop_countdown(&ui);
                } else if c.get_timer() > 0 && !c.get_busy() {
                    start_countdown(&ui, c.get_timer());
                } else {
                    take_photo(&ui, &mut s);
                }
            }
        });
    });
    c.set_timer(match pref_i("cam_timer") { 3 => 3, 10 => 10, _ => 0 });
    c.set_aspect(pref_i("cam_aspect").clamp(0, 1));
    c.set_grid(pref_i("cam_grid") == 1);
    c.set_level(pref_i("cam_level") == 1);
    c.on_timer_next(|| {
        let Some(ui) = ui_handle() else { return };
        let c = ui.global::<Cam>();
        let t = match c.get_timer() { 0 => 3, 3 => 10, _ => 0 };
        c.set_timer(t);
        set_pref_i("cam_timer", t);
    });
    c.on_aspect_next(|| {
        let Some(ui) = ui_handle() else { return };
        let c = ui.global::<Cam>();
        let a = 1 - c.get_aspect().clamp(0, 1);
        c.set_aspect(a);
        set_pref_i("cam_aspect", a);
    });
    c.on_grid_toggle(|| {
        let Some(ui) = ui_handle() else { return };
        let c = ui.global::<Cam>();
        let g = !c.get_grid();
        c.set_grid(g);
        set_pref_i("cam_grid", g as i32);
    });
    c.on_pick_lens(|i| {
        let Some(ui) = ui_handle() else { return };
        let next = ST.with(|st| {
            let s = st.borrow();
            let front = s.cams.get(s.idx)?.front;
            (0..s.cams.len()).filter(|&k| s.cams[k].front == front).nth(i.max(0) as usize)
        });
        if let Some(k) = next {
            switch_to(&ui, k);
        }
    });
    c.on_flip(|| {
        let Some(ui) = ui_handle() else { return };
        let next = ST.with(|st| {
            let s = st.borrow();
            let cur = s.cams.get(s.idx)?;
            if cur.front {
                Some(s.rear)
            } else {
                s.cams.iter().position(|c| c.front)
            }
        });
        if let Some(i) = next {
            switch_to(&ui, i);
        }
    });
    c.on_next_lens(|| {
        let Some(ui) = ui_handle() else { return };
        let next = ST.with(|st| {
            let s = st.borrow();
            let rears: Vec<usize> = (0..s.cams.len()).filter(|&i| !s.cams[i].front).collect();
            let at = rears.iter().position(|&i| i == s.idx)?;
            Some(rears[(at + 1) % rears.len()])
        });
        if let Some(i) = next {
            switch_to(&ui, i);
        }
    });
    c.on_flash_mode(|| {
        let Some(ui) = ui_handle() else { return };
        let c = ui.global::<Cam>();
        let m = (c.get_flash() + 1) % 3;
        c.set_flash(m);
        let running = ST.with(|st| st.borrow().preview.is_some());
        camera::set_torch(m == 2 && running && !c.get_front());
    });
    c.on_set_mode(|m| {
        let Some(ui) = ui_handle() else { return };
        let c = ui.global::<Cam>();
        if !c.get_recording() && !c.get_busy() {
            c.set_mode(m);
        }
    });
    c.on_open_last(|| {
        let Some(p) = camera::latest() else { return };
        let title = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        std::thread::spawn(move || {
            let is_video = p.extension().is_some_and(|e| e == "mp4");
            let img = if is_video {
                let dst = crate::media::thumb_path(&p);
                crate::media::video_thumb(&p, &dst, 720).and_then(|_| image::open(&dst).ok())
            } else {
                image::open(&p).ok()
            };
            let pic = img.map(|i| i.thumbnail(1080, 1920).to_rgba8()).map(|t| (t.width(), t.height(), t.into_raw()));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = ui_handle() else { return };
                let c = ui.global::<Cam>();
                if let Some((w, h, d)) = pic {
                    c.set_review_image(image(w, h, &d));
                }
                c.set_review_title(if is_video { format!("{title} · in Videos").into() } else { format!("{title} · in Pictures").into() });
                c.set_review(true);
            });
        });
    });
    c.on_close_review(|| {
        if let Some(ui) = ui_handle() {
            ui.global::<Cam>().set_review(false);
        }
    });

    if live {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(250), tick);
        TIMER.with(|x| *x.borrow_mut() = Some(t));
    }
}
