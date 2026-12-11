//! Impostazioni: pagine Wi-Fi, Bluetooth, rete mobile, archiviazione, ecc.

use crate::controller::{catalog, glyph, model, shared, toast, Shared, State};
use crate::system as sys;
use crate::with;
use crate::*;
use slint::{ComponentHandle, SharedString};

fn wifi_rows(v: Vec<sys::WifiNet>) -> Vec<WifiRow> {
    v.into_iter().map(|n| WifiRow { ssid: n.ssid.into(), signal: n.signal, secure: n.secure, active: n.active }).collect()
}

fn scan(ui: &AppWindow, msg: Option<String>) {
    let s = ui.global::<Settings>();
    s.set_wifi_busy(true);
    s.set_wifi_msg("".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        // just switched on, the radio needs a few seconds before it sees
        // anything: the wheel keeps turning while it tries again
        let mut nets = sys::wifi_scan();
        for _ in 0..3 {
            if !matches!(&nets, Ok(rows) if rows.is_empty()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
            nets = sys::wifi_scan();
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let s = ui.global::<Settings>();
            s.set_wifi_busy(false);
            let nets = match nets {
                Ok(rows) => rows,
                Err(err) => {
                    s.set_wifi_msg(msg.map_or_else(|| err.clone(), |m| format!("{m} · {err}")).into());
                    return;
                }
            };
            let label = msg.unwrap_or_else(|| if nets.is_empty() { "No networks found".into() } else { format!("{} networks", nets.len()) });
            s.set_wifi_msg(label.into());
            s.set_networks(model(wifi_rows(nets)));
        });
    });
}

/// Reti finte per screenshot e test
pub fn demo_networks(ui: &AppWindow, nets: Vec<sys::WifiNet>) {
    let s = ui.global::<Settings>();
    s.set_wifi_msg(format!("{} networks", nets.len()).into());
    s.set_networks(model(wifi_rows(nets)));
}

// ---------- Pagine generiche ----------

thread_local! {
    static STACK: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static ERASE_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BUILD_TAPS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static WIN_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BT: std::cell::RefCell<Vec<sys::BtDev>> = const { std::cell::RefCell::new(Vec::new()) };
    static BT_SCANNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BT_FORGET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BT_BUSY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static BT_TICK: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
}

/// 20 s scan; the list refreshes every 3 s while it runs
fn bt_scan(ui: &AppWindow) {
    let weak = ui.as_weak();
    let tick = slint::Timer::default();
    tick.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(3), move || {
        if let Some(ui) = weak.upgrade() {
            bt_job(&ui, || None);
        }
    });
    BT_TICK.with(|t| *t.borrow_mut() = Some(tick));
    ui.global::<Settings>().set_busy_key("act:btscan".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        sys::bt_scan(20);
        let _ = slint::invoke_from_event_loop(move || {
            BT_TICK.with(|t| *t.borrow_mut() = None);
            BT_SCANNING.with(|b| b.set(false));
            if let Some(ui) = weak.upgrade() {
                if ui.global::<Settings>().get_busy_key() == "act:btscan" {
                    ui.global::<Settings>().set_busy_key("".into());
                }
                bt_job(&ui, || None);
            }
        });
    });
}

/// Runs a Bluetooth job off the UI thread, then reloads the device list and
/// the page; `msg` is shown as a toast when the job returns one
fn bt_job(ui: &AppWindow, job: impl FnOnce() -> Option<String> + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let msg = job();
        let devs = sys::bt_devices();
        let _ = slint::invoke_from_event_loop(move || {
            BT.with(|b| *b.borrow_mut() = devs);
            let Some(ui) = weak.upgrade() else { return };
            // a pairing or connection ends with its message; the list
            // refreshes of a scan don't stop its wheel
            if let Some(m) = msg {
                BT_BUSY.with(|b| *b.borrow_mut() = None);
                if ui.global::<Settings>().get_busy_key().starts_with("bt:") {
                    ui.global::<Settings>().set_busy_key("".into());
                }
                toast(&ui, &m);
            }
            refresh(&ui);
        });
    });
}

fn bt_tap(ui: &AppWindow, mac: &str) {
    if BT_BUSY.with(|b| b.borrow().is_some()) {
        return;
    }
    let Some(d) = BT.with(|b| b.borrow().iter().find(|d| d.mac == mac).cloned()) else { return };
    let mac = mac.to_string();
    if BT_FORGET.with(|f| f.get()) && d.paired {
        BT_FORGET.with(|f| f.set(false));
        let name = d.name.clone();
        bt_job(ui, move || {
            sys::bt_forget(&mac);
            Some(format!("{name} forgotten"))
        });
        return;
    }
    BT_BUSY.with(|b| *b.borrow_mut() = Some(mac.clone()));
    ui.global::<Settings>().set_busy_key(format!("bt:{mac}").into());
    refresh(ui);
    let name = d.name.clone();
    bt_job(ui, move || {
        if d.connected {
            sys::bt_disconnect(&mac);
            Some(format!("{name} disconnected"))
        } else {
            let r = if d.paired { sys::bt_connect(&mac) } else { sys::bt_pair(&mac) };
            Some(match r {
                Ok(()) => format!("Connected to {name}"),
                Err(e) => e,
            })
        }
    });
}

/// Pagine disegnate a mano nello .slint
const CUSTOM: [&str; 10] = ["wifi", "sound", "battery", "storage", "android", "update", "appinfo", "style", "display", "keyboard"];

fn row(kind: i32, key: &str, title: &str, sub: &str, glyph: SharedString, on: bool, value: f32) -> SRow {
    SRow { kind, key: key.into(), title: crate::i18n::tr(title).into(), subtitle: crate::i18n::tr(sub).into(), glyph, on, value }
}
fn h(t: &str) -> SRow {
    row(0, "", t, "", "".into(), false, 0.0)
}
fn nav(k: &str, t: &str, sub: &str, g: SharedString) -> SRow {
    row(1, k, t, sub, g, false, 0.0)
}
fn sw(k: &str, t: &str, sub: &str, on: bool) -> SRow {
    row(2, k, t, sub, "".into(), on, 0.0)
}
/// CPU top speeds (kHz, label) for the Settings slider; read at boot from /var/lib/cheip/perf
const CPU_STEPS: [(u32, &str); 4] = [(787200, "787 MHz"), (998400, "998 MHz"), (1094400, "1.09 GHz"), (1190400, "1.19 GHz")];

fn khz_list(f: &str) -> Vec<u32> {
    std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu0/cpufreq/{f}")).unwrap_or_default().split_whitespace().filter_map(|v| v.parse().ok()).collect()
}

/// Overclock offered: the device tree has turbo steps and boost can be set
fn oc_available() -> bool {
    std::path::Path::new("/sys/devices/system/cpu/cpufreq/boost").exists() && !khz_list("scaling_boost_frequencies").is_empty()
}

fn oc_on(st: &State) -> bool {
    pb(st, "overclock", false)
}

/// CPU top speeds on the slider, read from the processor of this phone
/// (every SoC its own list); the turbo steps join when overclock is on
fn cpu_steps(st: &State) -> Vec<u32> {
    let mut v: Vec<u32> = khz_list("scaling_available_frequencies").into_iter().filter(|k| *k >= 600000).collect();
    if v.is_empty() {
        v = CPU_STEPS.iter().map(|(k, _)| *k).collect();
    }
    if oc_on(st) {
        v.extend(khz_list("scaling_boost_frequencies"));
    }
    v.sort();
    v.dedup();
    v
}

fn khz_label(k: u32) -> String {
    if k >= 1_000_000 { format!("{:.2} GHz", k as f32 / 1_000_000.0) } else { format!("{} MHz", k / 1000) }
}

/// Refresh rate of the screen (Hz): the current display mode, 60 off the phone
fn panel_hz() -> u32 {
    #[cfg(feature = "device")]
    return i_slint_backend_linuxkms::panel_refresh_hz();
    #[cfg(not(feature = "device"))]
    60
}

/// Frame rates offered in Settings > Display: 0 (Dynamic) first, then 30,
/// 60, 90 and 120 up to what the panel does (and the panel's own rate)
fn fps_options() -> Vec<u32> {
    let panel = panel_hz();
    let mut v: Vec<u32> = [30, 60, 90, 120].into_iter().filter(|f| *f <= panel).collect();
    if panel > 30 && !v.contains(&panel) {
        v.push(panel);
    }
    v.insert(0, 0);
    v
}

/// The saved frame rate (0 = Dynamic), never above the panel. Default: the
/// panel's own rate; Dynamic is opt-in until it is measured on the phones
fn fps_pref(st: &State) -> u32 {
    let f = st.store.data.prefs.get("frame_rate").and_then(|v| v.parse::<u32>().ok()).unwrap_or(panel_hz());
    if f == 0 { 0 } else { f.min(panel_hz()).max(30) }
}

/// Frame rate rows on the Display page, and the cap in the renderer
pub fn apply_frame_rate(ui: &AppWindow, st: &State) {
    let panel = panel_hz();
    let opts = fps_options();
    let cur = fps_pref(st);
    let labels: Vec<SharedString> = opts.iter().map(|f| if *f == 0 {
        format!("Dynamic ({} to {} fps)", 30.min(panel), panel).into()
    } else {
        format!("{f} fps").into()
    }).collect();
    let g = ui.global::<Settings>();
    g.set_fps_choices(model(labels));
    g.set_fps_cur(opts.iter().position(|f| *f == cur).unwrap_or(0) as i32);
    #[cfg(feature = "device")]
    i_slint_backend_linuxkms::set_frame_rate(cur);
}

/// The graphics clock at its top step now (MHz), from devfreq or kgsl
fn gpu_max_label() -> String {
    let rd = |p: &str| std::fs::read_to_string(p).ok().and_then(|v| v.trim().parse::<u64>().ok());
    let mut hz = None;
    if let Ok(dir) = std::fs::read_dir("/sys/class/devfreq") {
        for d in dir.flatten() {
            let p = d.path();
            let name = std::fs::read_to_string(p.join("name")).unwrap_or_default();
            let tag = format!("{name}{}", p.display()).to_lowercase();
            if tag.contains("gpu") || tag.contains("kgsl") || tag.contains("adreno") {
                hz = rd(&p.join("max_freq").to_string_lossy());
                break;
            }
        }
    }
    if hz.is_none() {
        hz = rd("/sys/class/kgsl/kgsl-3d0/max_gpuclk");
    }
    match hz {
        Some(h) if h > 0 => format!("graphics top now {} MHz", h / 1_000_000),
        _ => "graphics top speed not reported".into(),
    }
}

/// The processor's sleep states deeper than the plain wait (state0): their
/// names, empty when the kernel of this phone has none
fn idle_states() -> Vec<String> {
    let mut v: Vec<(String, String)> = std::fs::read_dir("/sys/devices/system/cpu/cpu0/cpuidle").map(|it| it.flatten()
        .filter_map(|d| {
            let n = d.file_name().to_string_lossy().to_string();
            (n.starts_with("state") && n != "state0").then(|| (n, std::fs::read_to_string(d.path().join("name")).unwrap_or_default().trim().to_string()))
        }).collect()).unwrap_or_default();
    v.sort();
    v.into_iter().map(|(_, name)| name).filter(|n| !n.is_empty()).take(4).collect()
}

/// Graphics overclock offered: the device tree the helper patches is there
fn gpu_oc_available() -> bool {
    ["qcom-msm8926-microsoft-superman-lte.dtb", "qcom-msm8926-microsoft-tesla.dtb", "qcom-msm8226-microsoft-dempsey.dtb", "qcom-msm8226-microsoft-makepeace.dtb"]
        .iter()
        .any(|d| std::path::Path::new("/boot").join(d).exists())
}

/// Graphics overclock armed: the helper's flag (live), the pref (demo)
fn gpu_oc_on(st: &State) -> bool {
    if st.live { std::path::Path::new("/var/lib/cheip/oc-gpu").exists() } else { pb(st, "gpu_oc", false) }
}

/// The chosen top speed (kHz): the saved one, else the top normal step
fn cpu_khz(st: &State, steps: &[u32]) -> u32 {
    let saved = st.store.data.prefs.get("cpu_khz").and_then(|v| v.parse::<u32>().ok())
        .or_else(|| st.store.data.prefs.get("cpu").and_then(|v| v.parse::<usize>().ok()).map(|i| CPU_STEPS[i.min(3)].0));
    let normal_top = khz_list("scaling_available_frequencies").into_iter().max().unwrap_or(1190400);
    let want = saved.unwrap_or(normal_top);
    *steps.iter().min_by_key(|k| (**k as i64 - want as i64).abs()).unwrap_or(&want)
}

fn val(k: &str, t: &str, sub: &str) -> SRow {
    row(3, k, t, sub, "".into(), false, 0.0)
}
/// RAM swap sizes on the slider, in MB: off, then a quarter, half, three
/// quarters and all of this device's memory (rounded up to a whole GB, so
/// the Lumia's 738 MB keeps 256, 512, 768 MB and 1 GB; a 6 GB phone gets
/// 1.5, 3, 4.5 and 6 GB). All compressed in memory. No swap file any more:
/// on the microSD it made the phone stall for minutes
fn zram_steps() -> [u32; 5] {
    static BASE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let base = *BASE.get_or_init(|| {
        let mb = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| t.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1).and_then(|k| k.parse::<u32>().ok())))
            .map(|kb| kb / 1024)
            .unwrap_or(1024);
        (mb.div_ceil(1024) * 1024).clamp(1024, 8192)
    });
    [0, base / 4, base / 2, base * 3 / 4, base]
}

fn mb_label(mb: u32) -> String {
    match mb {
        0 => "Off".into(),
        m if m < 1024 => format!("{m} MB"),
        m if m % 1024 == 0 => format!("{} GB", m / 1024),
        m => format!("{:.1} GB", m as f32 / 1024.0),
    }
}

/// The swap size a device starts with: half its memory, 1 GB at least, 4 GB
/// at most (the same sum as the service does at boot)
fn zram_default_mb() -> u32 {
    let base = zram_steps()[4];
    (base / 2).clamp(1024, 4096)
}

fn zram_step(st: &State) -> usize {
    let steps = zram_steps();
    // chosen on the slider: kept as its label ("1 GB"; 2 to 4 GB from 0.6.26,
    // with the swap file, are the top step now)
    if let Some(cur) = st.store.data.prefs.get("zram") {
        return steps.iter().position(|m| mb_label(*m) == *cur).unwrap_or(if cur == "Off" { 0 } else { 4 });
    }
    // never touched: what the system uses
    let mb = std::fs::read_to_string("/var/lib/cheip/zram").ok().and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or_else(zram_default_mb);
    (0..5).min_by_key(|&i| (steps[i] as i64 - mb as i64).abs()).unwrap_or(4)
}
thread_local! { static ZRAM_GEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

fn sl(k: &str, t: &str, v: f32) -> SRow {
    row(4, k, t, "", "".into(), false, v)
}
fn radio(k: &str, t: &str, on: bool) -> SRow {
    row(5, k, t, "", "".into(), on, 0.0)
}
fn act(k: &str, t: &str, sub: &str, g: SharedString) -> SRow {
    row(6, k, t, sub, g, false, 0.0)
}
fn danger(k: &str, t: &str, sub: &str) -> SRow {
    row(7, k, t, sub, "".into(), false, 0.0)
}
/// A feature this device can't do yet: shown, switched off, the reason under it
fn off(t: &str, reason: &str) -> SRow {
    row(9, "", t, reason, "".into(), false, 0.0)
}
/// Settings > About, at the bottom: everyone helping on GitHub (ports,
/// apps, translations, testing). Names are not translated
fn credit_rows() -> Vec<SRow> {
    let people = crate::credits::people();
    if people.is_empty() {
        return vec![];
    }
    let mut v = vec![h("Credits"), note("Cheip OS is made with people who port it to their phones, build apps, translate and test. Thank you!")];
    for p in people {
        v.push(SRow { kind: 3, key: "".into(), title: p.who.into(), subtitle: p.did.into(), glyph: "".into(), on: false, value: 0.0 });
    }
    v
}
fn note(t: &str) -> SRow {
    row(8, "", t, "", "".into(), false, 0.0)
}

/// Valori a scelta: la riga mostra il valore e un tocco passa al successivo
// (no lists without a row: Performance, USB mode, Private DNS, animation
// scale and the old screen timeout list did nothing and are gone)
const OPTIONS: [(&str, &[&str]); 8] = [
    ("zram", &["512 MB", "768 MB", "1 GB", "Off", "256 MB"]),
    ("nightsched", &crate::night::SCHEDULES),
    ("lockscreen", &["Show all notifications", "Don't show notifications"]),
    ("lock_left", &["Flashlight", "Camera", "Calculator", "Notes", "None"]),
    ("lock_right", &["Camera", "Flashlight", "Calculator", "Notes", "None"]),
    ("gridcols", &["4 columns, rows that fit", "4 x 4 (columns x rows)", "4 x 3", "3 x 4", "3 x 3", "2 columns, big icons"]),
    ("iconsize", &["Small", "Normal", "Large"]),
    ("gridtab", &["As many columns as fit", "7 columns", "6 columns", "5 columns", "4 columns", "3 columns"]),
];

fn opt(st: &State, k: &str) -> String {
    if k == "lang" {
        let cur = crate::i18n::current();
        return crate::i18n::languages().iter().find(|(c, _)| *c == cur).map(|(_, n)| n.to_string()).unwrap_or_else(|| "English".into());
    }
    if let Some(v) = st.store.data.prefs.get(k) {
        return v.clone();
    }
    match k {
        // older switch: on = camera
        "powerapp" => if st.store.data.prefs.get("powercam").map(|v| v == "1").unwrap_or(false) { "Camera".into() } else { "Off".into() },
        "lock_left" => "Flashlight".into(),
        // rows that fit the screen: 4 x 4 forced was cramped on 480x854
        "gridcols" => "4 columns, rows that fit".into(),
        "iconsize" => "Normal".into(),
        "lock_right" => "Camera".into(),
        "lang" => crate::i18n::languages().iter().map(|(_, n)| n.to_string()).collect(),
        _ => OPTIONS.iter().find(|(n, _)| *n == k).map(|(_, v)| v[0].to_string()).unwrap_or_default(),
    }
}

/// Choices for a list row: fixed ones, or any app for the shortcuts
fn opt_list(ui: &AppWindow, _st: &State, k: &str) -> Vec<String> {
    use slint::Model;
    match k {
        "lock_left" | "lock_right" | "powerapp" => {
            let mut v: Vec<String> = vec![if k == "powerapp" { "Off" } else { "None" }.into(), "Flashlight".into(), "Camera".into()];
            let mut apps: Vec<String> = ui.global::<Shell>().get_apps().iter()
                .filter(|a| a.id.as_str() != "camera")
                .map(|a| a.name.to_string())
                .collect();
            apps.sort();
            apps.dedup();
            v.extend(apps);
            v
        }
        _ => OPTIONS.iter().find(|(n, _)| *n == k).map(|(_, v)| v.iter().map(|x| x.to_string()).collect()).unwrap_or_default(),
    }
}

fn opt_title(k: &str) -> &'static str {
    match k {
        "lang" => "Languages",
        "lock_left" => "Left shortcut",
        "lock_right" => "Right shortcut",
        "lockscreen" => "Notifications on the lock screen",
        "powerapp" => "Press power twice to open",
        "nightsched" => "Night Light turns on",
        "gridcols" | "gridtab" => "Home grid",
        "iconsize" => "Icon size",
        _ => "Choose",
    }
}

/// A choice from the sheet: saved and applied
fn opt_picked(ui: &AppWindow, s: &mut State, k: &str, val: &str) {
    if k == "lang" {
        let Some(code) = crate::i18n::languages().iter().find(|(_, n)| *n == val).map(|(c, _)| c.to_string()) else { return };
        s.store.data.prefs.insert("lang".into(), code.clone());
        s.store.save();
        // a moment of "Changing language" first, so the switch never looks
        // like a freeze; then every word changes in place, no restart
        let g = ui.global::<Settings>();
        g.set_lang_busy(true);
        let w = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(80), move || {
            crate::i18n::set(&code);
            let Some(ui) = w.upgrade() else { return };
            if let Some(st) = shared() {
                if let Ok(s) = st.try_borrow() {
                    crate::controller::push_all(&ui, &s);
                    show(&ui, &s);
                }
            }
            let w2 = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
                if let Some(ui) = w2.upgrade() {
                    ui.global::<Settings>().set_lang_busy(false);
                }
            });
        });
        return;
    }
    s.store.data.prefs.insert(k.to_string(), val.to_string());
    if k == "powerapp" {
        s.store.data.prefs.insert("powercam".into(), if val == "Off" { "0" } else { "1" }.into());
    }
    s.store.save();
    if matches!(k, "lock_left" | "lock_right" | "lockscreen") {
        apply_lock(ui, s);
    }
    if matches!(k, "gridcols" | "gridtab" | "iconsize") {
        apply_grid(ui, s);
    }
    if k == "nightsched" {
        let w = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
            if let Some(ui) = w.upgrade() {
                crate::controller::update_night(&ui);
            }
        });
    }
}

/// App id for a shortcut chosen by name ("Flashlight" is the torch tile)
pub fn shortcut_target(ui: &AppWindow, label: &str) -> String {
    use slint::Model;
    match label {
        "Flashlight" => "torcia".into(),
        "Camera" => "camera".into(),
        "None" | "Off" | "" => String::new(),
        name => ui.global::<Shell>().get_apps().iter().find(|a| a.name.as_str() == name || a.name.as_str() == crate::i18n::tr(name)).map(|a| a.id.to_string()).unwrap_or_default(),
    }
}

fn shortcut_glyph(ui: &AppWindow, id: &str) -> slint::SharedString {
    use slint::Model;
    let i = ui.global::<crate::Icons>();
    match id {
        "torcia" => i.get_torch(),
        "camera" => i.get_camera_f(),
        "" => "".into(),
        id => ui.global::<Shell>().get_apps().iter().find(|a| a.id.as_str() == id).map(|a| a.glyph.clone()).unwrap_or_default(),
    }
}


// ---------- Hardware the settings depend on ----------

#[derive(Clone, Copy, Default)]
struct Hw {
    light: bool,
    accel: bool,
    gps: bool,
}

/// What this device has, read once (sensors don't come and go)
fn hw() -> Hw {
    static HW: std::sync::OnceLock<Hw> = std::sync::OnceLock::new();
    *HW.get_or_init(|| Hw { light: sys::has_light_sensor(), accel: sys::has_accelerometer(), gps: sys::has_gps() })
}

fn night_label(st: &State) -> String {
    let on = pb(st, "nightlight", false);
    let sched = opt(st, "nightsched");
    match (on, sched.as_str()) {
        (true, _) => "On".into(),
        (false, "Off") => "Off".into(),
        (false, s) => format!("Off, on {}", s.to_lowercase()),
    }
}

// ---------- Lock screen ----------

pub fn lock_type(st: &State) -> i32 {
    st.store.data.prefs.get("lock_type").and_then(|v| v.parse().ok()).filter(|t| (0..=2).contains(t)).unwrap_or(0)
}

fn lock_label(st: &State) -> &'static str {
    ["Swipe", "PIN", "Pattern"][lock_type(st) as usize]
}

/// The PIN or pattern is never kept as typed: a salted hash of it
pub fn lock_hash(code: &str) -> String {
    let salted = format!("cheip-os-lock:{code}");
    #[cfg(feature = "native")]
    {
        use sha2::Digest;
        let mut h = sha2::Sha256::new();
        h.update(salted.as_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
    #[cfg(not(feature = "native"))]
    {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        salted.hash(&mut h);
        format!("{:016x}", h.finish())
    }
}


/// Lock screen choices to the UI (at start and after every change)
pub fn apply_lock(ui: &AppWindow, st: &State) {
    let s = ui.global::<Sys>();
    s.set_lock_type(lock_type(st));
    s.set_lock_len(st.store.data.prefs.get("lock_len").and_then(|v| v.parse().ok()).unwrap_or(0));
    let l = shortcut_target(ui, &opt(st, "lock_left"));
    let r = shortcut_target(ui, &opt(st, "lock_right"));
    s.set_lock_left_glyph(shortcut_glyph(ui, &l));
    s.set_lock_right_glyph(shortcut_glyph(ui, &r));
    s.set_lock_left(l.into());
    s.set_lock_right(r.into());
    s.set_lock_notifs(opt(st, "lockscreen") != "Don't show notifications");
}

thread_local! {
    /// the screen lock chosen while the current PIN is being checked
    static LOCK_NEXT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

fn lock_choose(ui: &AppWindow, st: &mut State, kind: i32) {
    if kind == 0 {
        st.store.data.prefs.insert("lock_type".into(), "0".into());
        st.store.data.prefs.remove("lock_hash");
        // the saved passwords stay, no longer behind a code
        #[cfg(feature = "native")]
        crate::vault::set_pin(None);
        st.store.save();
        apply_lock(ui, st);
        toast(ui, "Screen lock: swipe");
    } else {
        let g = ui.global::<Settings>();
        g.set_lock_setup(kind);
        g.set_lock_setup_open(true);
    }
}

fn pb(st: &State, k: &str, def: bool) -> bool {
    st.store.data.prefs.get(k).map(|v| v == "1").unwrap_or(def)
}

fn build(ui: &AppWindow, st: &State, page: &str) -> (String, Vec<SRow>) {
    let i = ui.global::<Icons>();
    let t = |id: &str| st.toggle_on(id);
    match page {
        "network" => {
            let mut v = vec![nav("nav:wifi", "Internet", if t("wifi") { "Wi-Fi on" } else { "Wi-Fi off" }, i.get_wifi_f())];
            if st.live && !sys::has_wifi() {
                v.push(act("act:wifirestart", "Restart the Wi-Fi chip", "It is not answering: no networks can be found", i.get_restart()));
            }
            let carrier = ui.global::<Settings>().get_modem_operator().to_string();
            let signal = ui.global::<Settings>().get_modem_signal().to_string();
            v.extend([
                // no modem: the switch could only lie, so it is shown off with the reason
                if st.modem_ok { sw("t:dati", "Mobile data", "Use data over the mobile network", t("dati")) } else { off("Mobile data", "Needs a modem driver") },
                sw("t:airplane", "Airplane mode", "Turns off all radios", t("airplane")),
                off("Hotspot", "Needs mobile data and tethering support"),
                h("SIM"),
                val("", "Carrier", if carrier.is_empty() { "No SIM card found" } else { &carrier }),
                val("", "Signal", if signal.is_empty() { "No signal" } else { &signal }),
            ]);
            ("Network & internet".into(), v)
        }
        "devices" => {
            let mut v = vec![sw("t:bt", "Bluetooth", "Headphones, speakers and cars", t("bt"))];
            if t("bt") {
                let devs = BT.with(|b| b.borrow().clone());
                let forget = BT_FORGET.with(|f| f.get());
                let paired: Vec<&sys::BtDev> = devs.iter().filter(|d| d.paired).collect();
                v.push(h("Paired devices"));
                if paired.is_empty() {
                    v.push(note("No paired devices"));
                }
                for d in &paired {
                    let sub = if forget {
                        "Tap to forget"
                    } else if BT_BUSY.with(|b| b.borrow().as_deref() == Some(d.mac.as_str())) {
                        "Connecting…"
                    } else if d.connected {
                        "Connected · tap to disconnect"
                    } else {
                        "Tap to connect"
                    };
                    v.push(nav(&format!("bt:{}", d.mac), &d.name, sub, i.get_bluetooth_f()));
                }
                if !paired.is_empty() {
                    v.push(act("act:btforget", if forget { "Done" } else { "Forget a device" }, "", i.get_bluetooth_f()));
                }
                v.push(h("Available devices"));
                let scanning = BT_SCANNING.with(|b| b.get());
                for d in devs.iter().filter(|d| !d.paired) {
                    let sub = if BT_BUSY.with(|b| b.borrow().as_deref() == Some(d.mac.as_str())) { "Pairing…" } else { "Tap to pair" };
                    v.push(nav(&format!("bt:{}", d.mac), &d.name, sub, i.get_bluetooth_f()));
                }
                v.push(act("act:btscan", if scanning { "Searching…" } else { "Pair new device" }, "Put the device in pairing mode first", i.get_search()));
            }
            v.push(h("USB"));
            v.push(sw("usb:files", "File transfer", "Your folders on the computer, over the cable", pb(st, "usb_files", false)));
            ("Connected devices".into(), v)
        }
        "apps" => {
            let mut v = vec![h("Recently opened")];
            for r in st.recents.iter().take(3) {
                v.push(nav(&format!("app:{}", r.id), &r.name, if r.android { "Android app" } else { "System app" }, glyph(ui, &r.id)));
            }
            if st.recents.is_empty() {
                v.push(note("No apps opened yet"));
            }
            let n = catalog().len();
            v.push(nav("nav:apps_all", &format!("See all {n} apps"), "", i.get_apps()));
            v.push(nav("nav:android", "Android apps", "Waydroid layer", i.get_android_f()));
            ("Apps".into(), v)
        }
        "apps_all" => {
            let v = catalog()
                .into_iter()
                .map(|(id, name, android, _)| {
                    let kind = if android { "Android app".to_string() } else if id.starts_with("linux.") { "Linux app".to_string() } else { format!("System app  ·  version {}", crate::appinfo::local(&id).version) };
                    nav(&format!("app:{id}"), &name, &kind, glyph(ui, &id))
                })
                .collect();
            ("All apps".into(), v)
        }
        "notifications" => {
            // Do Not Disturb, then every app with its own switch
            let mut v = vec![sw("t:dnd", "Do Not Disturb", "Silences calls and alerts", t("dnd")), h("Apps")];
            for (id, name, _) in crate::controller::SYSTEM_APPS.iter().filter(|a| !crate::controller::removed(a.0)) {
                let on = !crate::controller::notif_off(st, id);
                // Settings speaks for the system: updates of Cheip OS, Android starting
                let (name, what) = match *id {
                    "settings" => ("System and updates", "Updates of Cheip OS, Android"),
                    "store" => (*name, "App updates"),
                    "files" => (*name, "Downloads"),
                    _ => (*name, ""),
                };
                v.push(row(2, &format!("n:{id}"), name, if on { what } else { "Off" }, crate::controller::glyph(ui, id), on, 0.0));
            }
            ("Notifications".into(), v)
        }
        // The Display page on screen is drawn by hand in settings.slint: these
        // rows mirror it, so that search finds its entries
        "display" => ("Display & touch".into(), vec![
            sl("sl:brightness", "Brightness", ui.global::<Sys>().get_brightness()),
            sw("x:autobright", "Adaptive brightness", if hw().light { "Follows the light around you" } else { "Bright by day, dim at night" }, pb(st, "autobright", false)),
            if hw().accel || !st.live { sw("x:autorotate", "Auto-rotate screen", crate::system::dev_str("Apps turn with the phone, the home stays upright"), pb(st, "autorotate", false)) } else { off("Auto-rotate screen", "Needs a sensor driver") },
            nav("nav:nightlight", "Night Light", &night_label(st), i.get_nightlight_f()),
            val("", "System navigation", "3-button or gesture navigation"),
            nav("nav:gestures", "Gestures", "What pressing power twice opens", i.get_gesture_f()),
            {
                let d = ui.global::<Sys>().get_display_size().clamp(0, 2);
                sl("sl:dispsize", &format!("Display size: {}", ["Small", "Default", "Large"][d as usize]), d as f32 / 2.0)
            },
            note("Makes everything on the screen smaller or larger"),
            val("", "Screen timeout", "Turn the screen off after a while"),
            val("", "Frame rate", "Dynamic, 30 or 60 fps (more on faster screens)"),
            val("opt:gridcols", "Home grid", &opt(st, "gridcols")),
            val("opt:iconsize", "Icon size", &opt(st, "iconsize")),
        ]),
        "nightlight" => {
            let mut v = vec![
                sw("p:nightlight", "Use Night Light", "Tints the screen amber, easier on the eyes at night", pb(st, "nightlight", false)),
                sl("sl:nightlevel", "Intensity", st.store.data.prefs.get("nightlevel").and_then(|v| v.parse().ok()).unwrap_or(0.5)),
                h("Schedule"),
                val("opt:nightsched", "Turn on by itself", &opt(st, "nightsched")),
            ];
            if opt(st, "nightsched") == "Sunset to sunrise" {
                v.push(note("Sunset and sunrise where the Weather app shows you"));
            }
            ("Night Light".into(), v)
        }
        "a11y" => ("Accessibility".into(), vec![
            sw("p:noanim", "Remove animations", crate::system::dev_str("Instant transitions, smoother on this phone"), pb(st, "noanim", false)),
        ]),
        "security" => ("Security & privacy".into(), vec![
            h("Device unlock"),
            nav("nav:lockscreen", "Lock screen", lock_label(st), i.get_lock_f()),
            val("", "Saved passwords", if lock_type(st) == 0 { "Kept encrypted, but with no PIN or pattern anyone holding the unlocked storage can open them. Set a screen lock to protect them" } else { "Encrypted, opened only by your PIN or pattern after a restart" }),
            h("Privacy"),
            note(crate::system::dev_str("No account, no ads, no tracking: nothing about you leaves the phone")),
        ]),
        "lockscreen" => ("Lock screen".into(), vec![
            h("Screen lock"),
            radio("lock:0", "Swipe", lock_type(st) == 0),
            radio("lock:1", "PIN", lock_type(st) == 1),
            radio("lock:2", "Pattern", lock_type(st) == 2),
            h("Shortcuts"),
            val("opt:lock_left", "Left shortcut", &opt(st, "lock_left")),
            val("opt:lock_right", "Right shortcut", &opt(st, "lock_right")),
            h("Notifications"),
            val("opt:lockscreen", "On the lock screen", &opt(st, "lockscreen")),
        ]),
        "location" => ("Location".into(), vec![
            // the same switch as the Location tile in quick settings
            sw("t:gps", "Use location", if hw().gps { "GPS of the modem" } else { "Works once the modem starts" }, t("gps")),
            note("Weather finds places by name, without location"),
        ]),
        "system" => {
            let sysg = ui.global::<Sys>();
            let (zu, zt, fu, ft) = if st.live { sys::swap_parts() } else { (65, 512, 0, 0) };
            let mut v = vec![
                val("opt:lang", "Languages", &opt(st, "lang")),
                nav("nav:gestures", "Gestures", &format!("{}: {}", crate::i18n::tr("Press power twice"), if opt(st, "powerapp") == "Off" { crate::i18n::tr("nothing") } else { crate::i18n::tr(&opt(st, "powerapp")) }), i.get_gesture_f()),
                nav("nav:keyboard", "Keyboard", "Vibration, key popup", i.get_keyboard_f()),
                nav("nav:datetime", "Date & time", &ui.global::<Settings>().get_timezone(), i.get_clock_f()),
                nav("nav:update", "System update", "", i.get_update_f()),
                // memory: the choice first, then what it does right now
                h("Memory"),
                sl("sl:zram", &format!("RAM swap: {}", mb_label(zram_steps()[zram_step(st)])), zram_step(st) as f32 / 4.0),
                note("More apps stay open: memory they are not using is compressed in RAM. Fast, nothing written to storage"),
                val("", "RAM", &format!("{} of {} MB in use", sysg.get_mem_used(), sysg.get_mem_total())),
                // one line for the whole swap: the same total as the widget and recent apps
                val("", "RAM swap now", &if zt + ft > 0 {
                    let parts = if ft > 0 { format!(" ({zt} MB compressed in RAM + {ft} MB on storage)") } else { " (compressed in RAM)".to_string() };
                    format!("{} of {} MB in use{parts}", zu + fu, zt + ft)
                } else if zram_step(st) == 0 { "Off".to_string() } else { "Not running: move the slider to start it".to_string() }),
            ];
            v.extend([
                h("Performance"),
                if sysg.get_eco_on() {
                    val("", "Battery Saver on", &format!("{}, {}", crate::system::saver_words(), crate::i18n::tr("slower graphics, until you turn it off")))
                } else {
                    {
                        let steps = cpu_steps(st);
                        let k = cpu_khz(st, &steps);
                        let i = steps.iter().position(|x| *x == k).unwrap_or(0);
                        sl("sl:cpu", &format!("CPU top speed: {}{}", khz_label(k), if oc_on(st) && k > khz_list("scaling_available_frequencies").into_iter().max().unwrap_or(1190400) { " (overclock)" } else { "" }), i as f32 / (steps.len().max(2) - 1) as f32)
                    }
                },
                if oc_available() || !st.live {
                    sw("x:overclock", "Overclock", if std::path::Path::new("/var/lib/cheip/oc-crashed").exists() { crate::system::dev_str("Turned off: the phone restarted while testing it") } else { "Faster top speeds for this processor. Warmer, more battery; turns itself off after a crash" }, oc_on(st))
                } else {
                    off("Overclock", "Not available on this processor")
                },
                // both lived in the device tree and could stop the phone from
                // starting before any guard ran (03/12): off until they are
                // made safe, with the reason
                val("", "Processor", &sysg.get_cpu_clock()),
                val("", "Cores", &sysg.get_cores()),
                val("", "Graphics", &sysg.get_gpu_clock()),
            ]);
            // Graphics overclock: off with the reason until it can be turned on
            // safely. Deep sleep: read from this phone's processor. A phone
            // whose kernel already has the sleep states shows them as on; the
            // Lumia 735 keeps its switch off (it lived in the device tree and
            // could stop the phone from starting before any guard ran, 03/12)
            let lumia = gpu_oc_available() || !st.live;
            v.push(off("Graphics overclock", if lumia { crate::system::dev_str("Not safe on this phone yet: it could stop it from starting") } else { crate::system::dev_str("Not available on this phone yet") }));
            let deep = idle_states();
            v.push(if lumia {
                off("Deep sleep", crate::system::dev_str("Not safe on this phone yet: it could stop it from starting"))
            } else if deep.is_empty() {
                off("Deep sleep", crate::system::dev_str("Not available on this phone yet"))
            } else {
                val("", "Deep sleep", &format!("On: the processor rests between tasks ({})", deep.join(", ")))
            });
            // sleep with the screen off: only phones whose device ships it
            #[cfg(feature = "native")]
            if crate::ctl_sleep::available() {
                v.push(sw("x:autosleep", "Sleep with the screen off", "Much longer battery. Messages and notifications arrive when the phone wakes up", pb(st, "autosleep", true)));
            }
            v.extend([
                h("More"),
                nav("nav:reset", "Reset options", "", i.get_restart()),
            ]);
            // unlocked by tapping Build number seven times in About phone
            if pb(st, "dev", false) {
                v.push(nav("nav:developer", "Developer options", "Frame rate, test updates", i.get_tune()));
            }
            // dual boot: only where the other system's boot partition is
            if !st.live || sys::has_windows_boot() {
                v.push(act("act:windows", "Restart into Windows Phone", if WIN_ARMED.with(|e| e.get()) { "Tap again to restart now" } else { "Windows starts first after this" }, i.get_restart()));
            }
            ("System".into(), v)
        }
        "gestures" => ("Gestures".into(), vec![
            h("System navigation"),
            radio("navbtn:1", "3-button navigation", ui.global::<Sys>().get_nav_buttons()),
            radio("navbtn:0", "Gesture navigation", !ui.global::<Sys>().get_nav_buttons()),
            h("Quick actions"),
            val("opt:powerapp", "Press power twice", &format!("Opens: {}", opt(st, "powerapp"))),
        ]),
        "datetime" => {
            let auto = pb(st, "autotime", true);
            let now = chrono::Local::now();
            let mut v = vec![
                sw("x:autotime", "Set time automatically", "From the internet, when there is a connection", auto),
            ];
            if !auto {
                v.push(act("act:setdt", "Set date and time", &now.format("%d %b %Y, %H:%M").to_string(), i.get_calendar_f()));
            }
            v.push(act("act:tz", "Time zone", &ui.global::<Settings>().get_timezone(), i.get_world_f()));
            v.push(sw("p:h24", "Use 24-hour format", "13:00", pb(st, "h24", true)));
            ("Date & time".into(), v)
        }
        "reset" => ("Reset options".into(), vec![
            act("act:resetnet", "Reset Wi-Fi, mobile & Bluetooth", "Forget saved networks and paired devices", i.get_wifi_off()),
            act("act:resetprefs", "Reset app preferences", "Settings go back to their defaults, some after a restart. The screen lock stays", i.get_tune()),
            danger("act:erase", "Erase all data", if ERASE_ARMED.with(|e| e.get()) { "Tap again to erase notes, messages, calls and alarms" } else { "Notes, messages, contacts, alarms" }),
        ]),
        "developer" => ("Developer options".into(), vec![
            sw("p:fps", "Show frame rate", "Frames per second and renderer, in a corner", pb(st, "fps", false)),
            sw("ch:test", "Test updates", "New builds first, may have bugs", if st.live { crate::update::channel() == "test" } else { pb(st, "ch_test", false) }),
            sw("x:remote", "USB repair access", "Lets the Cheip OS developer connect over the USB cable with his key, to fix this phone. From the next start", std::path::Path::new("/var/lib/cheip/remote-on").exists()),
        ]),
        "about" => {
            let sysg = ui.global::<Sys>();
            let cores = std::fs::read_dir("/sys/devices/system/cpu").map(|d| d.flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with("cpu") && n[3..].chars().all(|c| c.is_ascii_digit()) && n.len() > 3 }).count()).unwrap_or(0);
            let top = sysg.get_cpu_clock().to_string();
            let top = top.rsplit("top ").next().unwrap_or("").to_string();
            let size = ui.window().size();
            let arch = if cfg!(target_arch = "aarch64") { "64-bit (aarch64)" } else if cfg!(target_arch = "arm") { "32-bit (armv7)" } else { std::env::consts::ARCH };
            (crate::system::dev_text("About phone"), vec![
                h("This device"),
                val("act:devname", "Device name", &device_name(st)),
                val("", "Model", &sysg.get_model()),
                val("", "Processor", &if cores > 0 && !top.is_empty() && top != "Not reported" { format!("{cores} cores, up to {top}") } else if cores > 0 { format!("{cores} cores") } else { "Not reported".into() }),
                val("", "Memory", &format!("{} MB", sysg.get_mem_total())),
                val("", "Storage", &ui.global::<Settings>().get_storage_total()),
                val("", "Screen", &format!("{} x {}", size.width.min(size.height), size.width.max(size.height))),
                h("Software"),
                val("", "Cheip OS version", &sysg.get_version()),
                val("", "System", arch),
                val("", "Kernel", &sysg.get_kernel()),
                val("act:build", "Build number", &format!("cheip-{}-mainline", crate::controller::VERSION)),
            ].into_iter().chain(credit_rows()).collect())
        }
        _ => (page.to_string(), vec![]),
    }
}

/// Mostra in cima alla pila la pagina giusta (a mano o generica)
// ---------- Settings > Storage: what uses the space ----------

/// One kind of data on the disk: (kind, label, bytes, detail)
struct UsageItem(&'static str, &'static str, u64, String);

struct Usage {
    used: u64,
    total: u64,
    items: Vec<UsageItem>,
}

fn plural_apps(n: usize) -> String {
    format!("{n} {}", if n == 1 { "app" } else { "apps" })
}

/// Slow (walks the home, asks the helper and apk): only on a thread
fn compute_usage() -> Usage {
    use crate::files;
    let home = files::home_of_uid(10000).unwrap_or_else(files::home);
    let (used, total) = files::disk_usage(&home).or_else(|| files::disk_usage(std::path::Path::new("/"))).unwrap_or((0, 0));
    let mut items = Vec::new();

    // Android apps: APK, data and media per app, from the helper
    let names: std::collections::HashMap<String, String> = sys::android_apps().into_iter().map(|(p, n, _)| (p, n)).collect();
    let apps: Vec<(String, u64)> = sys::helper_out(&["android", "du"])
        .map(|o| files::parse_du_lines(&o))
        .unwrap_or_default()
        .into_iter()
        .filter(|(p, _)| !sys::is_android_system_app(p))
        .collect();
    let android: u64 = apps.iter().map(|a| a.1).sum();
    let detail = match apps.first() {
        Some((p, b)) => format!("{}, the largest is {} ({})", plural_apps(apps.len()), names.get(p).cloned().unwrap_or_else(|| p.clone()), files::human_size(*b)),
        None => "No Android apps installed".into(),
    };
    items.push(UsageItem("android", "Android apps", android, detail));

    // Linux apps: their installed size as apk knows it
    let pkgs = crate::linux_apps::installed_pkgs();
    let linux = if pkgs.is_empty() {
        0
    } else {
        std::process::Command::new("apk")
            .args(["info", "-s"])
            .args(pkgs.iter().map(|(p, _)| p.as_str()))
            .output()
            .map(|o| files::parse_apk_sizes(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(0)
    };
    let detail = if pkgs.is_empty() { "No Linux apps installed".to_string() } else { pkgs.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ") };
    items.push(UsageItem("linux", "Linux apps", linux, detail));

    let hu = files::home_usage(&home);
    items.push(UsageItem("media", "Photos and videos", hu.media, "Pictures, camera and videos".into()));
    items.push(UsageItem("music", "Music", hu.music, "Songs and recordings".into()));
    items.push(UsageItem("docs", "Documents", hu.docs, "Documents and other files".into()));
    items.push(UsageItem("downloads", "Downloads", hu.downloads, "The Downloads folder".into()));
    let images = files::dir_size(std::path::Path::new("/var/lib/waydroid/images"));
    items.push(UsageItem("images", "Android system", images, "The Android system images".into()));

    // the rest of what is used: Cheip OS itself, caches, app data
    let known: u64 = items.iter().map(|i| i.2).sum();
    items.push(UsageItem("system", "System", used.saturating_sub(known), "Cheip OS, caches and app settings".into()));
    Usage { used, total, items }
}

fn demo_usage() -> Usage {
    const M: u64 = 1024 * 1024;
    let items = vec![
        UsageItem("android", "Android apps", 1240 * M, "6 apps, the largest is WhatsApp (412.0 MB)".into()),
        UsageItem("linux", "Linux apps", 96 * M, "Foot, Mousepad".into()),
        UsageItem("media", "Photos and videos", 702 * M, "Pictures, camera and videos".into()),
        UsageItem("music", "Music", 184 * M, "Songs and recordings".into()),
        UsageItem("docs", "Documents", 21 * M, "Documents and other files".into()),
        UsageItem("downloads", "Downloads", 58 * M, "The Downloads folder".into()),
        UsageItem("images", "Android system", 880 * M, "The Android system images".into()),
        UsageItem("system", "System", 1129 * M, "Cheip OS, caches and app settings".into()),
    ];
    Usage { used: items.iter().map(|i| i.2).sum(), total: 6010 * M, items }
}

fn push_storage(ui: &AppWindow, mut u: Usage) {
    use crate::files::human_size;
    let g = ui.global::<Settings>();
    let ic = ui.global::<Icons>();
    let total = u.total.max(1) as f32;
    // biggest first; System stays last, it is what is left
    u.items.sort_by(|a, b| (a.0 == "system").cmp(&(b.0 == "system")).then(b.2.cmp(&a.2)));
    let mut start = 0.0f32;
    let rows: Vec<StorageRow> = u
        .items
        .iter()
        .map(|i| {
            let frac = i.2 as f32 / total;
            let (icon, hue) = match i.0 {
                "android" => (ic.get_android_f(), 0),
                "linux" => (ic.get_apps_f(), 1),
                "media" => (ic.get_picture_f(), 2),
                "music" => (ic.get_music_f(), 3),
                "docs" => (ic.get_doc_f(), 4),
                "downloads" => (ic.get_download_f(), 5),
                "images" => (ic.get_disk_f(), 6),
                _ => (ic.get_phone_device_f(), 7),
            };
            let r = StorageRow { label: i.1.into(), size: human_size(i.2).into(), detail: i.3.clone().into(), frac, start, icon, hue };
            start += frac;
            r
        })
        .collect();
    g.set_storage_top(rows.iter().map(|r| r.frac).fold(0.0, f32::max));
    g.set_storage_rows(model(rows));
    if u.total > 0 {
        g.set_storage_used(human_size(u.used).into());
        g.set_storage_total(human_size(u.total).into());
        g.set_storage_ratio(u.used as f32 / total);
        g.set_storage_free(format!("{} free", human_size(u.total.saturating_sub(u.used))).into());
    }
    g.set_storage_busy(false);
}

/// Opens with the Storage page: the wheel turns while a thread measures
pub fn storage_scan(ui: &AppWindow, st: &State) {
    let g = ui.global::<Settings>();
    if g.get_storage_busy() {
        return;
    }
    if !st.live {
        push_storage(ui, demo_usage());
        return;
    }
    g.set_storage_busy(true);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let u = compute_usage();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = weak.upgrade() {
                push_storage(&ui, u);
            }
        });
    });
}

fn show(ui: &AppWindow, st: &State) {
    let top = STACK.with(|s| s.borrow().last().cloned());
    let g = ui.global::<Settings>();
    match top {
        None => g.set_page("".into()),
        Some(p) if CUSTOM.contains(&p.as_str()) => {
            g.set_page(p.clone().into());
            if !st.live && p == "storage" {
                storage_scan(ui, st);
            }
            if st.live {
                match p.as_str() {
                    "wifi" => scan(ui, None),
                    "storage" => storage_scan(ui, st),
                    _ => {}
                }
            }
        }
        Some(p) => {
            if st.live && p == "devices" && BT.with(|b| b.borrow().is_empty()) && st.toggle_on("bt") {
                bt_job(ui, || None);
            }
            let (title, rows) = build(ui, st, &p);
            g.set_title(crate::system::dev_text(&crate::i18n::tr(&title)).into());
            g.set_rows(model(rows));
            g.set_page("gen".into());
        }
    }
}

/// Redraws the open page from a handler that already holds the state
pub fn reshow(ui: &AppWindow, st: &State) {
    show(ui, st);
}

pub fn refresh(ui: &AppWindow) {
    if let Some(st) = shared() {
        if let Ok(s) = st.try_borrow() {
            show(ui, &s);
        }
    }
}

/// Apre una pagina dall'esterno (per esempio Info app)
pub fn push_page(ui: &AppWindow, st: &State, page: &str) {
    STACK.with(|s| s.borrow_mut().push(page.to_string()));
    show(ui, st);
}

/// Pages made of generated rows: their rows are searched one by one
const GEN_PAGES: [&str; 15] = ["network", "devices", "apps", "notifications", "display", "nightlight", "security", "lockscreen", "location", "system", "gestures", "datetime", "reset", "developer", "about"];
/// Hand-made pages: searched by title and these words
const CUSTOM_INDEX: [(&str, &str, &str); 10] = [
    ("wifi", "Wi-Fi", "internet wireless network password connect"),
    ("sound", "Sound & vibration", "volume ringtone ringer vibrate vibration silent mute sounds"),
    ("battery", "Battery", "charge charging level power percentage saver"),
    ("storage", "Storage", "disk space files memory free"),
    ("android", "Android apps", "waydroid android apk"),
    ("update", "System update", "ota version update upgrade"),
    ("style", "Wallpaper & home", "labels names widget home theme dark light colors colour icons wallpaper grid background"),
    ("display", "Display & touch", "brightness adaptive screen timeout navigation buttons gestures sleep rotate rotation night frame rate fps refresh hz smooth"),
    ("datetime", "Date & time", "clock time zone date hour"),
    ("keyboard", "Keyboard", "typing vibration popup keys input"),
];

fn search(ui: &AppWindow, st: &State, q: &str) -> Vec<SRow> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let i = ui.global::<Icons>();
    let has = |s: &str| s.to_lowercase().contains(&q);
    let mut out: Vec<SRow> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (page, title, words) in CUSTOM_INDEX {
        if has(title) || words.split(' ').any(|w| w.starts_with(&q) || has(w)) {
            if seen.insert(title.to_string()) {
                out.push(nav(&format!("nav:{page}"), title, "Settings", i.get_search()));
            }
        }
    }
    for page in GEN_PAGES {
        let (ptitle, rows) = build(ui, st, page);
        if has(&ptitle) && seen.insert(ptitle.clone()) {
            out.push(nav(&format!("nav:{page}"), &ptitle, "Settings", i.get_search()));
        }
        for r in rows.iter().filter(|r| r.kind != 0 && !r.title.is_empty()) {
            if (has(&r.title) || has(&r.subtitle)) && seen.insert(format!("{page}/{}", r.title)) {
                // A sub page link opens that page, anything else opens the page holding it
                let key = if r.key.starts_with("nav:") { r.key.to_string() } else { format!("nav:{page}") };
                out.push(nav(&key, &r.title, &ptitle, i.get_search()));
            }
        }
        if out.len() >= 30 {
            break;
        }
    }
    out.truncate(30);
    out
}

/// Jump to a page from code that may already hold the shared state (no
/// callback: invoking open_page there borrowed the state twice and the shell
/// crashed on opening Settings in 0.4.88). Only for "" and custom pages
pub fn go(ui: &AppWindow, page: &str) {
    STACK.with(|k| *k.borrow_mut() = if page.is_empty() { vec![] } else { vec![page.to_string()] });
    ui.global::<Settings>().set_page(page.into());
}

fn perm_row(key: &str, label: &str, hint: &str, on: bool) -> crate::OptRow {
    crate::OptRow { key: key.into(), label: label.into(), hint: hint.into(), kind: 0, on, choices: slint::ModelRc::default(), sel: 0 }
}

/// What an Android app can be given, as Android names it to people
const ANDROID_PERMS: [(&str, &str); 8] = [
    ("cam", "Camera"),
    ("mic", "Microphone"),
    ("loc", "Location"),
    ("contacts", "Contacts"),
    ("files", "Photos and files"),
    ("notif", "Notifications"),
    ("phone", "Phone"),
    ("sms", "SMS"),
];

/// The permissions of the app on the App info page. A Linux app: camera,
/// microphone and network, kept by the sandbox it starts in. An Android
/// app: what it asks for, read from Android (which has to be running) and
/// switched there
fn app_perms(ui: &AppWindow, id: &str, android: bool) {
    let set = ui.global::<Settings>();
    if !android {
        let rows: Vec<crate::OptRow> = crate::perms::of(id).into_iter().map(|(k, name, hint)| perm_row(k, name, hint, crate::perms::allowed(id, k))).collect();
        set.set_info_perm_note(if rows.is_empty() { "" } else { "A change counts the next time the app starts" }.into());
        set.set_info_perms(slint::ModelRc::new(slint::VecModel::from(rows)));
        return;
    }
    set.set_info_perms(slint::ModelRc::default());
    #[cfg(feature = "native")]
    {
        if !crate::system::android_booted() {
            set.set_info_perm_note(crate::i18n::tr("Start Android (open any Android app) to see and change what this app may use").into());
            return;
        }
        set.set_info_perm_note(crate::i18n::tr("Reading from Android…").into());
        let pkg = id.to_string();
        std::thread::spawn(move || {
            let out = std::process::Command::new("doas").args(["-n", "/usr/libexec/cheip/cheip-helper", "android", "perms", &pkg]).output();
            let text = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).to_string());
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = crate::controller::ui_handle() else { return };
                let set = ui.global::<Settings>();
                // the page may show another app by now
                if set.get_info_id().as_str() != pkg {
                    return;
                }
                let Some(text) = text else {
                    set.set_info_perm_note(crate::i18n::tr("Android did not answer. Open the app once and come back").into());
                    return;
                };
                let has = |w: &str, k: &str| text.lines().any(|l| l.trim() == format!("{w} {k}"));
                let rows: Vec<crate::OptRow> = ANDROID_PERMS.iter().filter(|(k, _)| has("req", k)).map(|(k, name)| perm_row(k, name, "", has("on", k))).collect();
                set.set_info_perm_note(if rows.is_empty() { "This app asks for nothing" } else { "Network cannot be switched for one Android app" }.into());
                set.set_info_perms(slint::ModelRc::new(slint::VecModel::from(rows)));
            });
        });
    }
    #[cfg(not(feature = "native"))]
    set.set_info_perm_note("".into());
}

/// The name this device goes by: About, Bluetooth, the network
pub fn device_name(st: &State) -> String {
    st.store.data.prefs.get("devname").cloned().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| crate::system::dev_text("Cheip phone"))
}

/// Letters, digits, spaces and . _ - only, 30 at most: what a hostname and
/// a Bluetooth name both take (the helper checks it again)
fn clean_name(t: &str) -> String {
    let s: String = t.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-')).take(30).collect();
    s.trim().to_string()
}

pub fn wire(ui: &AppWindow, st: &Shared) {
    // the language chosen in Settings > System > Language
    if let Ok(s) = st.try_borrow() {
        if let Some(l) = s.store.data.prefs.get("lang") {
            crate::i18n::set(l);
        }
    }
    ui.global::<Settings>().on_info_perm(|key, on| {
        let Some(ui) = crate::controller::ui_handle() else { return };
        let set = ui.global::<Settings>();
        let id = set.get_info_id().to_string();
        let android = set.get_info_android();
        if !android {
            crate::perms::set(&id, key.as_str(), on);
            app_perms(&ui, &id, false);
            return;
        }
        #[cfg(feature = "native")]
        {
            let key = key.to_string();
            std::thread::spawn(move || {
                let ok = crate::system::helper(&["android", "perm", &id, &key, if on { "on" } else { "off" }]);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = crate::controller::ui_handle() else { return };
                    if !ok {
                        toast(&ui, "Android did not change it");
                    }
                    if ui.global::<Settings>().get_info_id().as_str() == id {
                        app_perms(&ui, &id, true);
                    }
                });
            });
        }
    });
    ui.global::<Settings>().on_name_done({
        let w = ui.as_weak();
        move |t| {
            let Some(ui) = w.upgrade() else { return };
            let Some(st) = shared() else { return };
            let name = clean_name(&t);
            if name.is_empty() {
                toast(&ui, "Letters and numbers only");
                return;
            }
            ui.global::<Settings>().set_name_open(false);
            let live = {
                let Ok(mut s) = st.try_borrow_mut() else { return };
                s.store.data.prefs.insert("devname".into(), name.clone());
                s.store.save();
                s.live
            };
            if live {
                let n = name.clone();
                std::thread::spawn(move || {
                    crate::system::helper(&["devname", &n]);
                });
            }
            refresh(&ui);
            toast(&ui, &format!("This device is now {name}"));
        }
    });
    ui.global::<Settings>().on_choice_picked({
        let w = ui.as_weak();
        move |k, i| {
            let Some(ui) = w.upgrade() else { return };
            let Some(st) = shared() else { return };
            let mut s = st.borrow_mut();
            let list = opt_list(&ui, &s, &k);
            if let Some(v) = list.get(i as usize) {
                opt_picked(&ui, &mut s, &k, v);
            }
            ui.global::<Settings>().set_choice_open(false);
            show(&ui, &s);
        }
    });
    let s = ui.global::<Settings>();
    apply_lock(ui, &st.borrow());
    apply_grid(ui, &st.borrow());
    #[cfg(feature = "native")]
    crate::vault::start();
    ui.global::<Sys>().on_lock_check(|code| {
        let ok = lock_check(code.as_str());
        // the PIN's length, learnt at the first right code (locks set before
        // 0.6.35): from then on the keypad unlocks at the last digit, no OK
        if ok && code.chars().all(|c| c.is_ascii_digit()) {
            if let Some(st) = shared() {
                if let Ok(mut st) = st.try_borrow_mut() {
                    if lock_type(&st) == 1 && !st.store.data.prefs.contains_key("lock_len") {
                        st.store.data.prefs.insert("lock_len".into(), code.chars().count().to_string());
                        st.store.save();
                        if let Some(ui) = crate::controller::ui_handle() {
                            ui.global::<Sys>().set_lock_len(code.chars().count() as i32);
                        }
                    }
                }
            }
        }
        ok
    });
    fn lock_check(code: &str) -> bool {
        let Some(st) = shared() else { return false };
        // The vault knows the code: its key opens with it and with nothing
        // else, and that also opens the saved passwords for this session
        #[cfg(feature = "native")]
        if crate::vault::has_pin() {
            return crate::vault::check_pin(code);
        }
        let Ok(mut st) = st.try_borrow_mut() else { return false };
        let kept = st.store.data.prefs.get("lock_hash").cloned();
        // the vault file is gone (storage cleaned by hand) while the lock
        // says it lives there: no code could ever be right. The phone opens,
        // the passwords it held are lost with it
        if kept.as_deref() == Some("vault") {
            eprintln!("lock: the vault is missing, the screen lock cannot be checked");
            return true;
        }
        let ok = kept.is_some_and(|h| h == lock_hash(code));
        // a lock from 0.6.34 or older (a plain hash of the code in the
        // preferences): moved into the vault at the first right code
        #[cfg(feature = "native")]
        if ok && crate::vault::unlocked() && crate::vault::set_pin(Some(code)) {
            st.store.data.prefs.insert("lock_hash".into(), "vault".into());
            st.store.save();
        }
        ok
    }
    s.on_lock_verified(with!(ui, st, |ui, s| {
        let kind = LOCK_NEXT.with(|n| n.get());
        lock_choose(&ui, &mut s, kind);
        show(&ui, &s);
    }));
    s.on_lock_set(with!(ui, st, |ui, s, kind, code| {
        s.store.data.prefs.insert("lock_type".into(), kind.to_string());
        // how many digits: the keypad unlocks as soon as the last one is typed
        if kind == 1 {
            s.store.data.prefs.insert("lock_len".into(), code.chars().count().to_string());
        } else {
            s.store.data.prefs.remove("lock_len");
        }
        // the code goes into the vault (it wraps the key of the saved
        // passwords); only where there is none, the old salted hash
        #[cfg(feature = "native")]
        let in_vault = crate::vault::unlocked() && crate::vault::set_pin(Some(code.as_str()));
        #[cfg(not(feature = "native"))]
        let in_vault = false;
        s.store.data.prefs.insert("lock_hash".into(), if in_vault { "vault".into() } else { lock_hash(code.as_str()) });
        s.store.save();
        apply_lock(&ui, &s);
        toast(&ui, if kind == 1 { "PIN set" } else { "Pattern set" });
        show(&ui, &s);
    }));
    s.on_search(with!(ui, st, |ui, s, q| {
        let hits = search(&ui, &s, &q);
        ui.global::<Settings>().set_hits(model(hits));
    }));
    s.set_timezone(if st.borrow().live { sys::timezone() } else { "Europe/Rome".into() }.into());
    // frame rate cap in the renderer, from the saved choice
    apply_frame_rate(ui, &st.borrow());
    // Auto-rotate on the Display page: only with a sensor that has a driver
    ui.global::<Sys>().set_has_accel(!st.borrow().live || hw().accel);

    s.on_storage_scan(with!(ui, st, |ui, s| {
        storage_scan(&ui, &s);
    }));
    s.on_open_page(with!(ui, st, |ui, s, page| {
        STACK.with(|k| *k.borrow_mut() = if page.is_empty() { vec![] } else { vec![page.to_string()] });
        ERASE_ARMED.with(|e| e.set(false));
        show(&ui, &s);
        if page.as_str() == "display" {
            apply_frame_rate(&ui, &s);
        }
        if page.as_str() == "battery" {
            // the app list fills in once the page has slid in, with a wheel
            // meanwhile, instead of jumping in at the next battery reading
            ui.global::<Sys>().set_bat_ready(false);
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(380), move || {
                if let Some(ui) = w.upgrade() {
                    crate::ctl_battery::push(&ui);
                }
            });
        }
    }));
    s.on_back(with!(ui, st, |ui, s| {
        STACK.with(|k| {
            k.borrow_mut().pop();
        });
        show(&ui, &s);
    }));
    s.on_row_clicked(with!(ui, st, |ui, s, key| {
        let key = key.to_string();
        if let Some(p) = key.strip_prefix("nav:") {
            push_page(&ui, &s, p);
        } else if let Some(i) = key.strip_prefix("fps:") {
            // Settings > Display > Frame rate (index into the choices shown)
            if let Some(f) = i.parse::<usize>().ok().and_then(|i| fps_options().get(i).copied()) {
                s.store.data.prefs.insert("frame_rate".into(), f.to_string());
                s.store.save();
                apply_frame_rate(&ui, &s);
            }
        } else if let Some(id) = key.strip_prefix("app:") {
            // a Cheip app: its own options and info page
            if crate::controller::SYSTEM_APPS.iter().any(|a| a.0 == id) {
                drop(s);
                crate::ctl_appopts::show(&ui, id);
                return;
            }
            let Some((_, name, android, _)) = catalog().into_iter().find(|(a, _, _, _)| a == id) else { return };
            let set = ui.global::<Settings>();
            set.set_info_id(id.into());
            set.set_info_name(name.into());
            set.set_info_android(android);
            set.set_info_kind((if android { "Android app" } else if id.starts_with("linux.") { "Linux app" } else { "System app" }).into());
            set.set_info_glyph(glyph(&ui, id));
            app_perms(&ui, id, android);
            push_page(&ui, &s, "appinfo");
        } else if let Some(k) = key.strip_prefix("opt:") {
            // a list to choose from, as a sheet (was: tap to cycle)
            let list = opt_list(&ui, &s, k);
            if !list.is_empty() {
                let cur = opt(&s, k);
                let g = ui.global::<Settings>();
                g.set_choice_key(k.into());
                g.set_choice_title(crate::i18n::tr(opt_title(k)).into());
                g.set_choice_cur(list.iter().position(|x| *x == cur).map(|p| p as i32).unwrap_or(-1));
                g.set_choice_items(slint::ModelRc::new(slint::VecModel::from(list.into_iter().map(slint::SharedString::from).collect::<Vec<_>>())));
                g.set_choice_open(true);
            }
        } else if key == "act:devname" {
            let g = ui.global::<Settings>();
            g.set_name_title(crate::i18n::tr("Device name").into());
            g.set_name_text(device_name(&s).into());
            g.set_name_open(true);
        } else if key == "act:build" {
            let n = BUILD_TAPS.with(|b| {
                b.set(b.get() + 1);
                b.get()
            });
            if pb(&s, "dev", false) {
                toast(&ui, "Developer options are already on");
            } else if n >= 7 {
                s.store.data.prefs.insert("dev".into(), "1".into());
                s.store.save();
                toast(&ui, "Developer options are on, in Settings > System");
            } else if n >= 3 {
                toast(&ui, &format!("{} more taps to enable developer options", 7 - n));
            }
        } else if key == "act:wifirestart" {
            if s.live && !busy_now() {
                busy_then("act:wifirestart", || {
                    Some(if sys::helper(&["wifi-restart"]) { "Wi-Fi restarted" } else { crate::system::dev_str("Wi-Fi did not come back: restart the phone") }.to_string())
                });
            }
        } else if let Some(v) = key.strip_prefix("navbtn:") {
            // the pref callback borrows the state: after this handler is done
            let v: i32 = v.parse().unwrap_or(0);
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
                if let Some(ui) = w.upgrade() {
                    ui.global::<Sys>().invoke_pref("nav_buttons".into(), v);
                    refresh(&ui);
                }
            });
        } else if key == "act:windows" {
            if WIN_ARMED.with(|e| e.replace(true)) {
                WIN_ARMED.with(|e| e.set(false));
                if s.live && !busy_now() {
                    busy_then("act:windows", || {
                        Some(if sys::helper(&["windows"]) { "Restarting into Windows Phone" } else { "Boot menu not found: set it up again from the installer page" }.to_string())
                    });
                }
            }
            show(&ui, &s);
        } else if let Some(k) = key.strip_prefix("lock:") {
            let kind: i32 = k.parse().unwrap_or(0);
            if kind != lock_type(&s) {
                if lock_type(&s) != 0 {
                    // changing it asks for the current PIN or pattern first
                    LOCK_NEXT.with(|n| n.set(kind));
                    ui.global::<Settings>().set_lock_verify(true);
                } else {
                    lock_choose(&ui, &mut s, kind);
                }
            }
            show(&ui, &s);
        } else if let Some(mac) = key.strip_prefix("bt:") {
            if s.live {
                drop(s);
                bt_tap(&ui, mac);
            }
        } else if key == "act:btforget" {
            BT_FORGET.with(|f| f.set(!f.get()));
            show(&ui, &s);
        } else if key == "act:tz" {
            // the time zone picker over everything (Clock's city list, all zones)
            drop(s);
            crate::ctl_clock::open_zone_picker(&ui);
        } else if key == "act:setdt" {
            // the first-start date and time pickers, Done applies
            let now = chrono::Local::now();
            let g = ui.global::<crate::Setup>();
            use chrono::{Datelike, Timelike};
            g.set_year(now.year());
            g.set_month(now.month() as i32);
            g.set_day(now.day() as i32);
            g.set_hour(now.hour() as i32);
            g.set_minute(now.minute() as i32);
            g.invoke_month_changed(now.year(), now.month() as i32);
            g.set_editing(true);
            g.set_step(1);
            g.set_show(true);
        } else if key == "act:btscan" {
            if s.live && !BT_SCANNING.with(|b| b.replace(true)) {
                show(&ui, &s);
                drop(s);
                bt_scan(&ui);
            }
        } else if key == "act:resetnet" {
            BT.with(|b| b.borrow_mut().clear());
            if s.live {
                if !busy_now() {
                    busy_then("act:resetnet", || {
                        sys::helper(&["netreset"]);
                        for d in sys::bt_devices().into_iter().filter(|d| d.paired) {
                            sys::bt_forget(&d.mac);
                        }
                        Some("Saved Wi-Fi networks and paired devices forgotten".into())
                    });
                }
            } else {
                toast(&ui, "Saved Wi-Fi networks and paired devices forgotten");
            }
        } else if key == "act:resetprefs" {
            // the screen lock and developer options are not preferences:
            // clearing them would drop the PIN without asking for it
            let keep: Vec<(String, String)> = ["dev", "lock_type", "lock_hash"]
                .iter()
                .filter_map(|k| s.store.data.prefs.get(*k).map(|v| (k.to_string(), v.clone())))
                .collect();
            s.store.data.prefs.clear();
            s.store.data.prefs.extend(keep);
            s.store.save();
            apply_lock(&ui, &s);
            apply_grid(&ui, &s);
            toast(&ui, "App preferences reset, some apply after a restart");
            show(&ui, &s);
        } else if key == "act:erase" {
            if ERASE_ARMED.with(|e| e.replace(true)) {
                ERASE_ARMED.with(|e| e.set(false));
                let d = &mut s.store.data;
                d.notes.clear();
                d.messages.clear();
                d.calls.clear();
                d.contacts.clear();
                d.events.clear();
                d.alarms.clear();
                s.store.save();
                crate::ctl_clock::push_alarms(&ui, &[]);
                toast(&ui, "All data erased");
            }
            show(&ui, &s);
        }
    }));
    s.on_row_toggled(|key, on| {
        let Some(ui) = crate::controller::ui_handle() else { return };
        let key = key.to_string();
        if let Some(id) = key.strip_prefix("t:") {
            ui.global::<Sys>().invoke_toggle(id.into());
        } else if let Some(id) = key.strip_prefix("n:") {
            // notifications of one app: the same list the app's own options use
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                let mut l: Vec<String> = s.store.data.prefs.get("notif_off").cloned().unwrap_or_default().split(',').filter(|x| !x.is_empty() && *x != id).map(String::from).collect();
                if !on {
                    l.push(id.to_string());
                }
                s.store.data.prefs.insert("notif_off".into(), l.join(","));
                s.store.save();
                show(&ui, &s);
            }
        } else if key == "ch:test" {
            // the update channel lives in the system (helper): apk repository and manifest
            let live = shared().map(|st| st.borrow().live).unwrap_or(false);
            if !live {
                if let Some(st) = shared() {
                    let mut s = st.borrow_mut();
                    s.store.data.prefs.insert("ch_test".into(), if on { "1" } else { "0" }.into());
                    s.store.save();
                }
            } else if !busy_now() {
                busy_then("ch:test", move || {
                    let ch = if on { "test" } else { "stable" };
                    Some(if !sys::helper(&["channel", ch]) {
                        "Could not change the update channel".to_string()
                    } else if on {
                        "Test updates on: check for updates".to_string()
                    } else {
                        "Back to stable updates".to_string()
                    })
                });
            }
        } else if key == "x:autotime" {
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("autotime".into(), if on { "1" } else { "0" }.into());
                s.store.save();
                let live = s.live;
                show(&ui, &s);
                drop(s);
                if live {
                    busy_while("x:autotime", move || { crate::system::helper(&["autotime", if on { "on" } else { "off" }]); });
                }
            }
        } else if key == "x:deepsleep" {
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("deepsleep".into(), if on { "1" } else { "0" }.into());
                s.store.save();
                let live = s.live;
                drop(s);
                if live {
                    busy_while("x:deepsleep", move || { crate::system::helper(&["deepsleep", if on { "on" } else { "off" }]); });
                }
                toast(&ui, if on { "Deep sleep on from the next restart" } else { "Deep sleep off from the next restart" });
            }
        } else if key == "x:autosleep" {
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("autosleep".into(), if on { "1" } else { "0" }.into());
                s.store.save();
            }
        } else if key == "x:gpuoc" {
            // Graphics overclock: in the device tree, used from the next
            // start, with the same crash guard as before (oc-gpu-testing)
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("gpu_oc".into(), if on { "1" } else { "0" }.into());
                s.store.save();
                let live = s.live;
                drop(s);
                if live {
                    crate::system::flag("oc-gpu-crashed", false);
                    busy_while("x:gpuoc", move || { crate::system::helper(&["gpu-overclock", if on { "on" } else { "off" }]); });
                }
                toast(&ui, if on { "Graphics overclock on from the next restart" } else { "Graphics overclock off from the next restart" });
            }
        } else if key == "x:remote" {
            crate::system::flag("remote-on", on);
        } else if key == "x:overclock" {
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("overclock".into(), if on { "1" } else { "0" }.into());
                s.store.save();
                // the speed picked on the slider (it may be a turbo step)
                let khz = s.store.data.prefs.get("cpu_khz").and_then(|v| v.parse::<u32>().ok());
                let live = s.live;
                drop(s);
                if live {
                    crate::system::flag("oc-crashed", false);
                    busy_while("x:overclock", move || {
                        crate::system::helper(&["overclock", if on { "on" } else { "off" }]);
                        if on {
                            // boost on and the chosen top speed applied now
                            match khz {
                                Some(k) => { crate::system::helper(&["perf", &k.to_string()]); }
                                None => { crate::system::helper(&["cpu-apply"]); }
                            }
                            // ten stable minutes: the overclock is kept across restarts
                            std::thread::spawn(|| {
                                std::thread::sleep(std::time::Duration::from_secs(600));
                                crate::system::helper(&["overclock", "ok"]);
                            });
                        }
                    });
                }
                toast(&ui, if on { "Overclock on: the faster steps are on the CPU slider" } else { "Overclock off" });
            }
        } else if key == "x:autobright" {
            crate::ctl_bright::set(&ui, on);
        } else if key == "x:autorotate" {
            crate::ctl_rotate::set(&ui, on);
        } else if key == "usb:files" {
            crate::controller::set_usb_files(&ui, on);
        } else if key == "style:dark" {
            ui.global::<Style>().invoke_set_theme(if on { 0 } else { 1 });
        } else if let Some(k) = key.strip_prefix("p:") {
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert(k.to_string(), if on { "1" } else { "0" }.into());
                s.store.save();
                if k == "h24" {
                    crate::controller::set_h24(on);
                }
                if k == "noanim" {
                    crate::controller::set_lite_pref(&ui, on);
                }
                if k == "labels" {
                    ui.global::<Style>().set_labels(on);
                }
                if k == "nightlight" {
                    crate::controller::push_toggles(&ui, &s);
                    drop(s);
                    crate::controller::update_night(&ui);
                }
            }
        }
        refresh(&ui);
    });
    s.on_row_slid(|key, v| {
        let Some(ui) = crate::controller::ui_handle() else { return };
        if key.as_str() == "sl:cpu" {
            if let Some(st) = crate::controller::shared() {
                let mut st = st.borrow_mut();
                let steps = cpu_steps(&st);
                let i = ((v * (steps.len().max(2) - 1) as f32).round() as usize).min(steps.len().saturating_sub(1));
                let k = steps.get(i).copied().unwrap_or(1190400);
                if cpu_khz(&st, &steps) != k {
                    st.store.data.prefs.insert("cpu_khz".into(), k.to_string());
                    st.store.save();
                    if st.live {
                        // /var/lib/cheip belongs to root: the shell's own write
                        // failed in silence and cpu-apply never saw the new speed
                        // (overclock stuck at 1.19 GHz). The helper writes the
                        // file and applies it
                        busy_while("sl:cpu", move || { crate::system::helper(&["perf", &k.to_string()]); });
                    }
                    drop(st);
                    refresh(&ui);
                }
            }
            return;
        }
        if key.as_str() == "sl:zram" {
            let step = ((v * 4.0).round() as usize).min(4);
            if let Some(st) = crate::controller::shared() {
                let mut st = st.borrow_mut();
                if zram_step(&st) != step {
                    st.store.data.prefs.insert("zram".into(), mb_label(zram_steps()[step]));
                    st.store.save();
                    let live = st.live;
                    drop(st);
                    refresh(&ui);
                    // applied once the finger rests: resizing swap is slow
                    if live {
                        let g = ZRAM_GEN.with(|c| { c.set(c.get() + 1); c.get() });
                        slint::Timer::single_shot(std::time::Duration::from_millis(1500), move || {
                            if ZRAM_GEN.with(|c| c.get()) == g {
                                let mb = zram_steps()[step];
                                busy_while("sl:zram", move || {
                                    sys::helper(&["zram", &mb.to_string()]);
                                });
                            }
                        });
                    }
                }
            }
            return;
        }
        if key.as_str() == "sl:dispsize" {
            let step = ((v * 2.0).round() as i32).clamp(0, 2);
            if ui.global::<Sys>().get_display_size() != step {
                ui.global::<Sys>().invoke_set_display_size(step);
            }
            refresh(&ui);
            return;
        }
        if key.as_str() == "sl:nightlevel" {
            if let Some(st) = crate::controller::shared() {
                if let Ok(mut st) = st.try_borrow_mut() {
                    st.store.data.prefs.insert("nightlevel".into(), format!("{v:.2}"));
                    st.store.save();
                }
            }
            crate::controller::update_night(&ui);
            return;
        }
        if key.as_str() == "sl:brightness" {
            let sysg = ui.global::<Sys>();
            sysg.set_brightness(v);
            sysg.invoke_brightness_changed(v);
        }
    });
    s.on_wifi_scan(with!(ui, st, |ui, s| {
        // one search at a time: the wheel is already turning
        if s.live && !ui.global::<Settings>().get_wifi_busy() {
            scan(&ui, None);
        }
    }));
    s.on_wifi_connect(with!(ui, st, |ui, s, ssid, pass| {
        if !s.live {
            return;
        }
        let g = ui.global::<Settings>();
        g.set_wifi_busy(true);
        g.set_wifi_msg(format!("Connecting to {ssid}…").into());
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let res = sys::wifi_connect(&ssid, &pass);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                let msg = match res {
                    Ok(()) => format!("Connected to {ssid}"),
                    Err(e) => e,
                };
                scan(&ui, Some(msg));
            });
        });
    }));
}

/// Fake Bluetooth devices for screenshots and tests (Bluetooth switched on)
pub fn demo_bt(ui: &AppWindow, devs: Vec<sys::BtDev>) {
    if let Some(st) = shared() {
        if let Some(t) = st.borrow_mut().toggles.iter_mut().find(|t| t.id == "bt") {
            t.on = true;
        }
    }
    BT.with(|b| *b.borrow_mut() = devs);
    refresh(ui);
}

/// The Settings page on screen now (for live readings)
pub fn page_open(page: &str) -> bool {
    crate::controller::ui_handle()
        .map(|ui| ui.global::<Shell>().get_app_open() && ui.global::<Shell>().get_app_id() == "settings" && ui.global::<crate::Settings>().get_page() == page)
        .unwrap_or(false)
}

/// Home grid columns and icon size from Settings
pub fn apply_grid(ui: &AppWindow, st: &State) {
    let style = ui.global::<crate::Style>();
    // "4 x 3": four columns, three rows; older values ("3 columns") have no
    // rows and keep as many as fit
    let g = opt(st, "gridcols");
    let mut digits = g.chars().filter_map(|c| c.to_digit(10)).map(|d| d as i32);
    style.set_grid_cols(digits.next().unwrap_or(4));
    style.set_grid_rows(if g.contains(" x ") { digits.next().unwrap_or(0) } else { 0 });
    // tablets, sideways: "6 columns", or 0 for as many as fit
    style.set_grid_land(opt(st, "gridtab").chars().find_map(|c| c.to_digit(10)).map(|d| d as i32).unwrap_or(0));
    style.set_icon_size(match opt(st, "iconsize").as_str() {
        "Small" => 0,
        "Large" => 2,
        _ => 1,
    });
}

/// A row is applying something: a second tap waits for it
fn busy_now() -> bool {
    crate::controller::ui_handle().map(|ui| !ui.global::<Settings>().get_busy_key().is_empty()).unwrap_or(false)
}

/// Like busy_while, and the message `work` returns shows as a toast
pub fn busy_then(key: &str, work: impl FnOnce() -> Option<String> + Send + 'static) {
    if let Some(ui) = crate::controller::ui_handle() {
        ui.global::<Settings>().set_busy_key(key.into());
    }
    std::thread::spawn(move || {
        let msg = work();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = crate::controller::ui_handle() {
                ui.global::<Settings>().set_busy_key("".into());
                if let Some(m) = msg {
                    toast(&ui, &m);
                }
                refresh(&ui);
            }
        });
    });
}

/// A row applying a change: the wheel turns until `work` is done, then the
/// readings (clock, cores, memory) are taken again and the page redrawn
pub fn busy_while(key: &str, work: impl FnOnce() + Send + 'static) {
    if let Some(ui) = crate::controller::ui_handle() {
        ui.global::<Settings>().set_busy_key(key.into());
    }
    std::thread::spawn(move || {
        let t = std::time::Instant::now();
        work();
        // the wheel turns for at least most of a second: a quick helper call
        // made it flash too fast to see (overclock, deep sleep)
        if let Some(rest) = std::time::Duration::from_millis(900).checked_sub(t.elapsed()) {
            std::thread::sleep(rest);
        }
        let _ = slint::invoke_from_event_loop(|| {
            if let Some(ui) = crate::controller::ui_handle() {
                crate::controller::refresh_hw_now(&ui);
                ui.global::<Settings>().set_busy_key("".into());
                refresh(&ui);
            }
        });
    });
}
