//! Camera check on the phone, no interface: lists the sensors, runs each
//! preview for a few seconds, takes a full-size photo from each and records
//! a short video. Files go to the folder given (default /tmp).
use cheip_shell::camera::{self, Preview, Rec, Still};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "/tmp".into()));
    let cams = camera::list();
    for c in &cams {
        println!("cam {} {} {} rot {} max {:?} lens {}", c.id, c.model, if c.front { "front" } else { "rear" }, c.rotation, c.max, c.lens_label());
    }
    for (i, cam) in cams.iter().enumerate() {
        let n = Arc::new(AtomicU32::new(0));
        let last: Arc<Mutex<Option<(u32, u32, Vec<u8>)>>> = Arc::new(Mutex::new(None));
        let (n2, l2) = (n.clone(), last.clone());
        let t = Instant::now();
        match Preview::start(cam, cam.rotation, cam.front, None, move |w, h, d| {
            n2.fetch_add(1, Ordering::Relaxed);
            *l2.lock().unwrap() = Some((w, h, d));
        }) {
            Ok(p) => {
                std::thread::sleep(Duration::from_secs(4));
                if let Some(e) = p.error() {
                    println!("cam{i} preview error: {e}");
                }
                p.finish();
                let frames = n.load(Ordering::Relaxed);
                print!("cam{i} preview: {frames} frames in {:.1} s", t.elapsed().as_secs_f32());
                if let Some((w, h, d)) = last.lock().unwrap().take() {
                    print!(" last {w}x{h}");
                    if let Some(img) = image::RgbaImage::from_raw(w, h, d) {
                        let _ = img.save(out.join(format!("camtest-prev{i}.png")));
                    }
                }
                println!();
            }
            Err(e) => println!("cam{i} preview failed: {e}"),
        }
        let t = Instant::now();
        match Still::grab(cam, 8) {
            Ok((w, h, d)) => {
                let grabbed = t.elapsed().as_secs_f32();
                let dst = out.join(format!("camtest-still{i}.jpg"));
                let r = camera::save_jpeg(w, h, d, cam.rotation, &dst);
                println!("cam{i} still {w}x{h}: grabbed in {grabbed:.1} s, saved in {:.1} s: {:?}", t.elapsed().as_secs_f32() - grabbed, r.map(|t| (t.0, t.1)));
            }
            Err(e) => println!("cam{i} still failed: {e}"),
        }
    }
    let Some(cam) = cams.first() else { return };
    for audio in [true, false] {
        let path = out.join(format!("camtest-{}.mp4", if audio { "av" } else { "v" }));
        let n = Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        let rec = Rec { path: &path, rot: cam.rotation, audio };
        match Preview::start(cam, cam.rotation, false, Some(rec), move |_, _, _| {
            n2.fetch_add(1, Ordering::Relaxed);
        }) {
            Ok(p) => {
                std::thread::sleep(Duration::from_secs(5));
                let err = p.error();
                p.finish();
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                println!("video audio={audio}: {} preview frames, file {} bytes, error {:?}", n.load(Ordering::Relaxed), size, err);
            }
            Err(e) => println!("video audio={audio} failed: {e}"),
        }
    }
}
