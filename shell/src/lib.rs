slint::include_modules!();

pub mod apk;
pub mod appinfo;
pub mod credits;
pub mod night;
#[macro_use]
pub mod theme_file;
pub mod ctl_appopts;
pub mod calc;
pub mod camera;
#[cfg(feature = "native")]
pub mod vault;
#[cfg(feature = "native")]
pub mod ctl_camera;
pub mod calendar;
pub mod controller;
pub mod ctl_comm;
pub mod ctl_files;
pub mod ctl_settings;
pub mod ctl_web;
pub mod ctl_mem;
pub mod ctl_rotate;
pub mod ctl_bright;
pub mod ctl_battery;
#[cfg(feature = "native")]
mod camera_dmabuf;
#[cfg(feature = "native")]
mod ctl_camera_helper;
#[cfg(feature = "native")]
pub mod ctl_wl;
#[cfg(feature = "native")]
pub mod ctl_browser;
/// Web demo (no native browser): no websites on the home
#[cfg(not(feature = "native"))]
pub mod ctl_browser {
    pub fn shortcuts() -> Vec<(String, String, String, Option<std::path::PathBuf>)> {
        Vec::new()
    }
    pub fn shortcut_glyph(_id: &str) -> String {
        String::new()
    }
    pub fn shortcut_url(_id: &str) -> Option<String> {
        None
    }
    pub fn remove_shortcut(_id: &str) {}
}
#[cfg(feature = "native")]
pub mod ctl_pick;
#[cfg(feature = "native")]
pub mod mail;
#[cfg(feature = "native")]
pub mod ctl_mail;
#[cfg(feature = "native")]
pub mod ctl_novagram;
#[cfg(feature = "native")]
pub mod ctl_maps;
#[cfg(feature = "native")]
pub mod ctl_code;
#[cfg(feature = "native")]
pub mod ctl_store;
#[cfg(feature = "native")]
pub mod evdev_lite;
pub mod feedback;
pub mod files;
pub mod keys;
pub mod media;
pub mod modem;
pub mod voice;
pub mod player;
pub mod i18n;
pub mod perms;
pub mod store;
pub mod style;
pub mod ctl_style;
pub mod ctl_clock;
#[cfg(feature = "native")]
pub mod ctl_sleep;
pub mod ctl_detox;
pub mod ctl_share;
pub mod linux_apps;
pub mod games;
pub mod ctl_games;
pub mod ctl_weather;
#[cfg(not(target_arch = "wasm32"))]
pub mod ctl_remote;
pub mod ctl_audio;
pub mod sensorproxy;
pub mod system;
pub mod update;
pub mod web;
#[cfg(feature = "native")]
pub mod wl;
pub mod demo;
#[cfg(target_arch = "wasm32")]
pub mod vfs;
#[cfg(target_arch = "wasm32")]
mod vfs_data;

/// Work off the UI thread. On the phone this is std::thread::spawn; the
/// browser demo has no threads (a spawn there stops the whole page), so the
/// work runs right away: on the web it only meets the demo's in-memory data
pub fn bg<F: FnOnce() + Send + 'static>(f: F) {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(f);
    #[cfg(target_arch = "wasm32")]
    f();
}

/// Demo nel browser: stessa shell, dati finti, nessun accesso al sistema
#[cfg(all(target_arch = "wasm32", feature = "web"))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn web_main() {
    use slint::ComponentHandle;
    // A panic in the browser stops the whole demo: say where in the console
    std::panic::set_hook(Box::new(|info| web_log(&format!("Cheip OS demo panic: {info}"))));
    let ui = AppWindow::new().expect("finestra");
    // The phone's screen, 360x640 points: the page keeps the canvas at that
    // CSS size and scales it to the drawn phone. A size taken from the browser
    // window drew the shell zoomed in on 2x and 3x displays
    ui.window().set_size(slint::LogicalSize::new(360.0, 640.0));
    let now = chrono::Local::now().naive_local();
    // The demo opens like a phone started for the first time (big clock,
    // Settings, Files, Browser and Store, dock with Phone, Messages and
    // Camera), with the demo's contacts, notes and messages inside
    let mut store = demo::store();
    let first = store::Data::first_start();
    store.data.app_order = first.app_order;
    store.data.dock = first.dock;
    store.data.prefs.extend(first.prefs);
    let st = controller::wire(&ui, store, now, false);
    demo::apply(&ui, &st);
    ctl_files::index(&ui, &st, false);
    std::mem::forget(controller::start_timers(&ui, &st));
    let w = ui.global::<Weather>();
    w.set_temp("8°".into());
    w.set_place(crate::i18n::tr("Sesto Calende").into());
    w.set_desc(crate::i18n::tr("Mostly sunny").into());
    // Straight to the home, as after the first unlock
    ui.global::<Shell>().invoke_unlock();
    ui.run().expect("event loop");
}

#[cfg(all(target_arch = "wasm32", feature = "web"))]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn web_log(s: &str);
}
