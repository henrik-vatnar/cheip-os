//! Adaptive brightness: follows the light sensor when the phone has one,
//! otherwise the time of day (bright by day, dim at night). Moving the
//! brightness slider while it is on shifts the curve, like Android.

use crate::controller::{remember, shared, ui_handle};
use crate::{AppWindow, Shell, Sys};
use slint::ComponentHandle;

thread_local! {
    static TIMER: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
    static RAMP: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
    static SETTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static QUICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn iio_dir() -> Option<std::path::PathBuf> {
    std::fs::read_dir("/sys/bus/iio/devices").ok()?.flatten().map(|e| e.path()).find(|p| p.join("in_illuminance_input").exists() || p.join("in_illuminance_raw").exists())
}

/// Lux from IIO, else from iio-sensor-proxy (a DSP's light sensor)
fn lux() -> Option<f32> {
    let Some(dir) = iio_dir() else { return crate::sensorproxy::light_lux() };
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).ok().and_then(|v| v.trim().parse::<f32>().ok());
    read("in_illuminance_input").or_else(|| read("in_illuminance_raw"))
}

/// 0..1 from the light (lux) or the clock
fn curve() -> f32 {
    if let Some(l) = lux() {
        return ((l + 1.0).log10() / 4.0).clamp(0.12, 1.0);
    }
    use chrono::Timelike;
    let now = chrono::Local::now();
    let h = now.hour() as f32 + now.minute() as f32 / 60.0;
    let ramp = |a: f32, b: f32, x: f32| ((x - a) / (b - a)).clamp(0.0, 1.0);
    // night 0.35, morning up from 6:30 to 9:00, evening down from 18:00 to 21:30
    let day = ramp(6.5, 9.0, h).min(1.0 - ramp(18.0, 21.5, h));
    0.35 + 0.65 * day
}

fn bias() -> f32 {
    shared()
        .and_then(|st| st.try_borrow().ok().and_then(|s| s.store.data.prefs.get("abias").and_then(|v| v.parse().ok())))
        .unwrap_or(0.0)
}

/// The slider moved while adaptive brightness is on: remember the shift
pub fn user_moved(v: f32) {
    if SETTING.with(|s| s.get()) {
        return;
    }
    let Some(ui) = ui_handle() else { return };
    if !ui.global::<Sys>().get_auto_bright() {
        return;
    }
    RAMP.with(|r| *r.borrow_mut() = None);
    let b = (v - curve()).clamp(-0.6, 0.6);
    remember("abias", format!("{b:.3}"));
}

/// Move smoothly to the brightness the curve wants
fn adjust() {
    let Some(ui) = ui_handle() else { return };
    if !ui.global::<Sys>().get_auto_bright() {
        return;
    }
    if ui.global::<Shell>().get_screen_off() {
        // the light sensor rests with the screen
        crate::sensorproxy::light_release();
        return;
    }
    let target = (curve() + bias()).clamp(0.08, 1.0);
    let from = ui.global::<Sys>().get_brightness();
    if (target - from).abs() < 0.02 {
        return;
    }
    // quick when switched on (the slider follows at once), slow afterwards
    let steps = if QUICK.with(|q| q.replace(false)) { 8 } else { 20 };
    let i = std::rc::Rc::new(std::cell::Cell::new(0));
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(if steps == 8 { 25 } else { 60 }), move || {
        let Some(ui) = ui_handle() else { return };
        let n = i.get() + 1;
        i.set(n);
        let v = from + (target - from) * (n as f32 / steps as f32);
        SETTING.with(|s| s.set(true));
        ui.global::<Sys>().set_brightness(v);
        ui.global::<Sys>().invoke_brightness_changed(v);
        SETTING.with(|s| s.set(false));
        if n >= steps {
            RAMP.with(|r| *r.borrow_mut() = None);
        }
    });
    RAMP.with(|r| *r.borrow_mut() = Some(t));
}

pub fn set(ui: &AppWindow, on: bool) {
    ui.global::<Sys>().set_auto_bright(on);
    remember("autobright", if on { "1" } else { "0" }.into());
    apply(ui, on);
    if let Some(st) = shared() {
        if let Ok(s) = st.try_borrow() {
            crate::controller::push_toggles(ui, &s);
        }
    }
}

pub fn apply(_ui: &AppWindow, on: bool) {
    TIMER.with(|t| {
        let mut t = t.borrow_mut();
        if on {
            let timer = slint::Timer::default();
            // the sensor reacts in seconds, the clock needs a look a minute
            let every = if crate::system::has_light_sensor() { 3 } else { 60 };
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(every), adjust);
            *t = Some(timer);
        } else {
            *t = None;
            crate::sensorproxy::light_release();
        }
    });
    if on {
        QUICK.with(|q| q.set(true));
        slint::Timer::single_shot(std::time::Duration::from_millis(20), adjust);
    }
}

/// The screen came back on: catch up at once
pub fn screen_on() {
    adjust();
    #[cfg(feature = "native")]
    crate::ctl_wl::standby_leave();
}
