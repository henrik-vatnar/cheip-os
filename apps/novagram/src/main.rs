//! Novagram for Cheip OS: the Telegram client of Second Dream, written again
//! in Rust for phones that have 1 GB of memory. The interface is Slint,
//! Telegram is spoken by the grammers library (no TDLib, no Android).
//! This is the program of its own; the shell holds the same app inside
//! (shell/src/ctl_novagram.rs), from the same files.

slint::include_modules!();

mod call;
mod session;
mod tg;
mod ui;

pub type Win = NovaWindow;

/// Pictures of the app without a screen: NOVA_SHOT=file.png NOVA_DEMO=chat
/// (and NOVA_W, NOVA_H in pixels, drawn at twice the size like the phone)
#[cfg(feature = "shot")]
mod shot {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};
    use std::rc::Rc;

    struct Headless(Rc<MinimalSoftwareWindow>, std::time::Instant);
    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> core::time::Duration {
            self.1.elapsed()
        }
    }

    pub fn window() -> Rc<MinimalSoftwareWindow> {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(w.clone(), std::time::Instant::now()))).expect("platform");
        w
    }

    pub fn save(w: &MinimalSoftwareWindow, path: &str) {
        let size = w.size();
        let (pw, ph) = (size.width as usize, size.height as usize);
        let mut buf = vec![PremultipliedRgbaColor::default(); pw * ph];
        // a few rounds: timers and the scroll to the newest message settle
        for _ in 0..12 {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(40));
            w.request_redraw();
            w.draw_if_needed(|r| {
                r.render(&mut buf, pw);
            });
        }
        let file = std::fs::File::create(path).expect("png file");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), pw as u32, ph as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = buf.iter().flat_map(|p| [p.red, p.green, p.blue, 255]).collect();
        enc.write_header().and_then(|mut wr| wr.write_image_data(&bytes)).expect("png");
    }
}

fn quiet(_: &Win, _: &str, _: &str) {}

fn main() -> Result<(), slint::PlatformError> {
    #[cfg(feature = "shot")]
    if let Ok(path) = std::env::var("NOVA_SHOT") {
        let win = shot::window();
        let px = |k: &str, d: u32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let ui = NovaWindow::new()?;
        win.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
        win.set_size(slint::PhysicalSize::new(px("NOVA_W", 720), px("NOVA_H", 1280)));
        slint::ComponentHandle::show(&ui)?;
        ui::demo(&ui);
        shot::save(&win, &path);
        return Ok(());
    }
    // the shell's compositor finds the window by this id (set before the
    // window exists)
    slint::BackendSelector::new().select()?;
    if let Err(e) = slint::set_xdg_app_id("org.cheipos.novagram") {
        eprintln!("cheip-novagram: app id: {e}");
    }
    let ui = NovaWindow::new()?;
    if std::env::var_os("NOVA_DEMO").is_some() {
        ui::demo(&ui);
        return slint::ComponentHandle::run(&ui);
    }
    ui::wire(&ui, quiet);
    slint::ComponentHandle::run(&ui)
}
