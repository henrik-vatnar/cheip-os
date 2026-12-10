//! Detox: the quiet phone. Picks (clock style, up to three apps), the
//! Detox home, the night clock that keeps the screen on, dim, moving
//! against burn-in, and the notifications that wait in the shade
use std::cell::Cell;

use chrono::{Local, Timelike};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::controller::{self, Shared};
use crate::{AppWindow, DetoxG, DetoxItem, Shell, Sys};

const MAX_APPS: usize = 3;

thread_local! {
    /// brightness before the night clock dimmed the screen
    static DIMMED: Cell<Option<f32>> = const { Cell::new(None) };
}

fn pref(key: &str) -> Option<String> {
    controller::shared().and_then(|st| st.borrow().store.data.prefs.get(key).cloned())
}

fn save(key: &str, v: String) {
    if let Some(st) = controller::shared() {
        if let Ok(mut s) = st.try_borrow_mut() {
            s.store.data.prefs.insert(key.into(), v);
            s.store.save();
        }
    }
}

fn chosen_ids() -> Vec<String> {
    match pref("detox_apps") {
        // Phone and Messages are always on the Detox home: never picks
        Some(v) => v.split(',').filter(|s| !s.is_empty() && *s != "phone" && *s != "messages").map(String::from).collect(),
        None => Vec::new(),
    }
}

pub fn active(ui: &AppWindow) -> bool {
    ui.global::<DetoxG>().get_active()
}

/// A notification during Detox: true = no banner, no sound (it still lands
/// in the shade). Calls, messages and the system always speak
pub fn quiet(ui: &AppWindow, app_id: &str) -> bool {
    active(ui) && !allowed(app_id)
}

/// Apps that still reach you in Detox: calls, messages, the clock, the
/// system and the apps chosen for Detox
pub fn allowed(app_id: &str) -> bool {
    matches!(app_id, "phone" | "messages" | "settings" | "system" | "clock") || chosen_ids().iter().any(|c| c == app_id)
}

fn repush(ui: &AppWindow) {
    if let Some(st) = controller::shared() {
        if let Ok(s) = st.try_borrow() {
            controller::push_notifs(ui, &s);
            controller::push_toggles(ui, &s);
        }
    }
}

/// The screen timeout asks to turn the screen off (`timed_out`): with the
/// night clock it stays on instead, dim. Returns true to keep it on
pub fn keep_awake(ui: &AppWindow, timed_out: bool) -> bool {
    let d = ui.global::<DetoxG>();
    if !d.get_active() {
        restore(ui);
        return false;
    }
    let shell = ui.global::<Shell>();
    if d.get_night() {
        // a touch woke it: the Detox home again, normal brightness
        if !timed_out && DIMMED.with(|x| x.get()).is_some() {
            let now = crate::keys::mono_secs();
            let last = crate::keys::LAST_ACTIVITY.load(std::sync::atomic::Ordering::Relaxed);
            if now.saturating_sub(last) <= 1 {
                d.set_night(false);
                restore(ui);
                return false;
            }
        }
        dim(ui);
        return true;
    }
    restore(ui);
    // automatic: on the charger, on the Detox home, untouched for the timeout
    let home = !shell.get_app_open();
    // (on the charger: plugged in counts, also when full or paused, which
    // "charging" alone missed)
    let plugged = ui.global::<Sys>().get_charging() || crate::system::charger_online().unwrap_or(false);
    if timed_out && d.get_night_auto() && plugged && home {
        d.set_night(true);
        dim(ui);
        return true;
    }
    false
}

fn dim(ui: &AppWindow) {
    if DIMMED.with(|x| x.get()).is_none() {
        let b = ui.global::<Sys>().get_brightness();
        DIMMED.with(|x| x.set(Some(b)));
        crate::system::set_brightness(0.06);
    }
}

fn restore(_ui: &AppWindow) {
    if let Some(b) = DIMMED.with(|x| x.take()) {
        crate::system::set_brightness(b);
    }
}

const NUM: [&str; 13] = ["twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];

/// "twenty five past" + "ten": the Words clock, to the nearest five minutes
pub fn words(h: u32, m: u32) -> (String, String) {
    let m5 = ((m + 2) / 5) * 5;
    let (h, m5) = if m5 == 60 { (h + 1, 0) } else { (h, m5) };
    let hour = |h: u32| NUM[(h % 12) as usize].to_string();
    match m5 {
        0 => ("it's".into(), format!("{} o'clock", hour(h))),
        15 => ("quarter past".into(), hour(h)),
        30 => ("half past".into(), hour(h)),
        45 => ("quarter to".into(), hour(h + 1)),
        m if m < 30 => (format!("{} past", mins(m)), hour(h)),
        m => (format!("{} to", mins(60 - m)), hour(h + 1)),
    }
}

fn mins(m: u32) -> String {
    match m {
        5 => "five".into(),
        10 => "ten".into(),
        20 => "twenty".into(),
        25 => "twenty five".into(),
        _ => m.to_string(),
    }
}

fn since_text(start: i64) -> String {
    let mins = ((Local::now().timestamp() - start).max(0) / 60) as i64;
    if mins < 1 {
        "Detox just started".into()
    } else if mins < 60 {
        format!("Detox for {mins} min")
    } else {
        format!("Detox for {} h {} min", mins / 60, mins % 60)
    }
}

/// Apps to pick from (every app on the phone but Detox itself and Settings)
/// and the chosen ones, in the order chosen
pub fn push(ui: &AppWindow) {
    let d = ui.global::<DetoxG>();
    let ids = chosen_ids();
    let all: Vec<DetoxItem> = controller::catalog()
        .into_iter()
        .filter(|(id, _, _, _)| id != "detox" && id != "settings" && id != "store" && id != "phone" && id != "messages")
        .map(|(id, name, _, _)| DetoxItem { glyph: controller::glyph(ui, &id), on: ids.contains(&id), id: id.into(), name: name.into() })
        .collect();
    let chosen: Vec<DetoxItem> = ids.iter().filter_map(|id| all.iter().find(|a| a.id.as_str() == id).cloned()).collect();
    let fixed: Vec<DetoxItem> = [("phone", "Phone"), ("messages", "Messages")]
        .iter()
        .map(|(id, name)| DetoxItem { glyph: controller::glyph(ui, id), on: true, id: (*id).into(), name: (*name).into() })
        .collect();
    d.set_fixed(ModelRc::new(VecModel::from(fixed)));
    d.set_apps(ModelRc::new(VecModel::from(all)));
    d.set_chosen(ModelRc::new(VecModel::from(chosen)));
}

/// Every 20 seconds: words, time in Detox, night clock position
fn tick(ui: &AppWindow) {
    let d = ui.global::<DetoxG>();
    let now = Local::now();
    let (a, b) = words(now.hour(), now.minute());
    d.set_words_a(a.into());
    d.set_words_b(b.into());
    if !d.get_active() {
        return;
    }
    let start = pref("detox_since").and_then(|v| v.parse().ok()).unwrap_or(now.timestamp());
    d.set_since(since_text(start).into());
    // a new spot every minute, never the same twice in a row: a slow walk
    // over a 5 x 4 grid, so every pixel rests most of the time
    let n = now.timestamp() / 60;
    let x = ((n * 7) % 5) as f32 / 4.0;
    let y = ((n * 3) % 4) as f32 / 3.0;
    d.set_drift_x(0.1 + x * 0.8);
    d.set_drift_y(0.12 + y * 0.76);
}

pub fn wire(ui: &AppWindow, _st: &Shared) {
    let d = ui.global::<DetoxG>();
    d.set_style(pref("detox_style").and_then(|v| v.parse().ok()).unwrap_or(0));
    d.set_night_auto(pref("detox_night").map(|v| v != "0").unwrap_or(true));
    // the colour is always the theme's (Wallpaper & style, dynamic colour)
    d.set_color(0);
    d.set_landscape(pref("detox_landscape").map(|v| v == "1").unwrap_or(false));
    d.on_set_color(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        ui.global::<DetoxG>().set_color(i);
        save("detox_color", i.to_string());
    });
    d.on_set_landscape(|v| {
        let Some(ui) = controller::ui_handle() else { return };
        ui.global::<DetoxG>().set_landscape(v);
        save("detox_landscape", if v { "1".into() } else { "0".into() });
    });
    d.set_active(pref("detox_on").map(|v| v == "1").unwrap_or(false));
    push(ui);
    tick(ui);
    d.on_refresh(|| {
        if let Some(ui) = controller::ui_handle() {
            push(&ui);
        }
    });
    d.on_set_style(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        ui.global::<DetoxG>().set_style(i);
        save("detox_style", i.to_string());
    });
    d.on_toggle_app(|id| {
        let Some(ui) = controller::ui_handle() else { return };
        let mut ids = chosen_ids();
        if let Some(p) = ids.iter().position(|x| x.as_str() == id.as_str()) {
            ids.remove(p);
        } else if ids.len() < MAX_APPS {
            ids.push(id.to_string());
        } else {
            controller::toast(&ui, "Up to 3 apps: remove one first");
            return;
        }
        save("detox_apps", ids.join(","));
        push(&ui);
    });
    d.on_start(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let d = ui.global::<DetoxG>();
        save("detox_night", if d.get_night_auto() { "1".into() } else { "0".into() });
        save("detox_on", "1".into());
        save("detox_since", Local::now().timestamp().to_string());
        push(&ui);
        d.set_night(false);
        d.set_intro(true);
        d.set_active(true);
        repush(&ui);
        tick(&ui);
        ui.global::<Shell>().invoke_close_app();
        controller::toast(&ui, "Detox on. To leave, hold the button at the bottom");
    });
    d.on_stop(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let d = ui.global::<DetoxG>();
        let since: SharedString = d.get_since();
        d.set_active(false);
        d.set_night(false);
        repush(&ui);
        restore(&ui);
        save("detox_on", "0".into());
        let t = since.replace("Detox for ", "");
        controller::toast(&ui, &if t.is_empty() || t.contains("just") { "Detox off".to_string() } else { format!("Detox off after {t}") });
    });
    d.on_open(|id| {
        let Some(ui) = controller::ui_handle() else { return };
        let w = ui.window().size().to_logical(ui.window().scale_factor());
        ui.global::<Shell>().invoke_open_app(id, w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
    });
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(20), || {
        if let Some(ui) = controller::ui_handle() {
            tick(&ui);
        }
    });
    std::mem::forget(t);
}
