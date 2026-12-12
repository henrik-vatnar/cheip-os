//! Collega la UI Slint ai dati. Il cuore (shell, sistema, calendario, note,
//! OTA) sta qui; telefono, messaggi, browser, file e impostazioni nei moduli ctl_*.

use crate::calendar as cal;
use crate::store::Store;
use crate::system as sys;
use crate::update;
use crate::*;
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, Timelike};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub const VERSION: &str = env!("CHEIP_VERSION");

/// Esegue un blocco con ui e stato, ignorando la chiamata se la finestra non esiste più
#[macro_export]
macro_rules! with {
    ($ui:expr, $st:expr, |$u:ident, $s:ident $(, $a:ident)*| $body:block) => {{
        let w = $ui.as_weak();
        let st = $st.clone();
        move |$($a),*| {
            let Some($u) = w.upgrade() else { return };
            #[allow(unused_mut)]
            let mut $s = st.borrow_mut();
            $body
        }
    }};
}

pub struct Toggle {
    pub id: &'static str,
    pub label: &'static str,
    pub on: bool,
}

pub struct Recent {
    pub id: String,
    pub name: String,
    pub android: bool,
}

static TAB_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub struct Tab {
    pub id: u64,
    pub history: Vec<String>,
    pub page: Option<crate::web::Page>,
    pub error: String,
    pub loading: bool,
}

impl Default for Tab {
    fn default() -> Self {
        Tab { id: TAB_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed), history: vec![], page: None, error: String::new(), loading: false }
    }
}

#[derive(Default)]
pub struct CallState {
    pub path: String,
    pub number: String,
    pub incoming: bool,
    pub answered_at: Option<i64>,
    pub started_at: i64,
}

pub struct State {
    pub store: Store,
    pub live: bool,
    pub today: NaiveDate,
    pub cal_year: i32,
    pub cal_month: u32,
    pub cal_sel: u32,
    pub toggles: Vec<Toggle>,
    pub recents: Vec<Recent>,
    pub search: String,
    pub note_filter: i32,
    pub modem_ok: bool,
    pub call: Option<CallState>,
    /// call audio path open (voice::start ran for this call)
    pub voice_on: bool,
    pub missed: i32,
    pub open_thread: String,
    /// Messages multi-select: ticked conversations (numbers) and ticked
    /// messages of the open one
    pub msg_sel: Vec<String>,
    pub msg_pick: Vec<crate::store::Message>,
    pub notifs: Vec<NotifItem>,
    pub next_notif: i32,
    /// work in progress -> its notification id (see work_notif)
    pub work: std::collections::HashMap<String, i32>,
    pub ring_timer: Option<slint::Timer>,
    pub hud_timer: Option<slint::Timer>,
    pub headsup_timer: Option<slint::Timer>,
    pub screen_off: bool,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub cwd: PathBuf,
    pub entries: Vec<crate::files::Entry>,
    pub scroll_gen: i32,
    pub fx: crate::ctl_files::FilesState,
}

pub type Shared = Rc<RefCell<State>>;

thread_local! {
    static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// Stato condiviso dal thread della UI, per le risposte dei thread di lavoro
pub fn shared() -> Option<Shared> {
    STATE.with(|s| s.borrow().clone())
}

pub fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

pub fn initial(s: &str) -> SharedString {
    s.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "#".into()).into()
}

/// "22:47" today, "Yesterday", otherwise "Nov 25"
pub fn when(ts: i64, now: NaiveDateTime) -> String {
    let Some(t) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local).naive_local()) else { return String::new() };
    let days = (now.date() - t.date()).num_days();
    match days {
        0 => format!("{:02}:{:02}", t.hour(), t.minute()),
        1 => "Yesterday".into(),
        _ => cal::short_label(t.date()),
    }
}

/// App di sistema: (id, nome, nel dock)
pub const SYSTEM_APPS: [(&str, &str, bool); 22] = [
    ("phone", "Phone", true),
    ("messages", "Messages", true),
    ("browser", "Browser", true),
    ("camera", "Camera", true),
    ("files", "Files", false),
    ("calendar", "Calendar", false),
    ("notes", "Notes", false),
    ("clock", "Clock", false),
    ("calculator", "Calculator", false),
    ("settings", "Settings", false),
    ("store", "Store", false),
    ("detox", "Detox", false),
    ("2048", "2048", false),
    ("tower", "Tower", false),
    ("weather", "Weather", false),
    ("music", "Music", false),
    ("radio", "Radio & Podcasts", false),
    ("mail", "Mail", false),
    ("novagram", "Novagram", false),
    ("maps", "Maps", false),
    ("code", "Code", false),
    ("remote", "Remote", false),
];

/// Apps for hardware not every device has: they exist only where the device
/// ships their helper
pub fn supported(id: &str) -> bool {
    match id {
        #[cfg(not(target_arch = "wasm32"))]
        // the screenshots show it on any machine (no infrared there)
        "remote" => crate::ctl_remote::available() || std::env::var("CHEIP_ONLY").is_ok_and(|v| v == "remote"),
        #[cfg(target_arch = "wasm32")]
        "remote" => false,
        _ => true,
    }
}

/// Cheip apps that start out of the home: installed from the Store
pub const OPTIONAL_APPS: [&str; 8] = ["music", "radio", "weather", "2048", "tower", "novagram", "maps", "code"];

/// System apps that stay (no "Uninstall"): calls, texts, the clock and
/// alarms, plus Settings and the Store (without them nothing could be put back)
pub const FIXED_APPS: [&str; 6] = ["phone", "messages", "clock", "settings", "store", "detox"];

/// An uninstalled app leaves nothing behind: its data and settings go with it
pub fn wipe_app_data(d: &mut crate::store::Data, id: &str) {
    match id {
        "notes" => d.notes.clear(),
        "calendar" => d.events.clear(),
        "browser" => d.bookmarks.clear(),
        "weather" => d.cities.clear(),
        #[cfg(feature = "native")]
        "mail" => crate::mail::forget_account(),
        #[cfg(feature = "native")]
        "novagram" => crate::ctl_novagram::forget(),
        #[cfg(feature = "native")]
        "maps" => crate::ctl_maps::forget(),
        #[cfg(feature = "native")]
        "code" => crate::ctl_code::forget(),
        _ => {}
    }
    let pre = format!("{id}_");
    d.prefs.retain(|k, _| !k.starts_with(&pre));
    if id == "browser" {
        if let Ok(home) = std::env::var("HOME") {
            let _ = std::fs::remove_dir_all(std::path::Path::new(&home).join(".local/share/cheip-web"));
            let _ = std::fs::remove_dir_all(std::path::Path::new(&home).join(".cache/cheip-web"));
        }
    }
}

/// System apps removed from the Store (prefs "removed_apps"), hidden everywhere
pub static REMOVED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Optional Cheip apps the user added from the Store (prefs "optional_on")
pub static OPTIONAL_ON: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn removed(id: &str) -> bool {
    if !supported(id) {
        return true;
    }
    if OPTIONAL_APPS.contains(&id) {
        return !OPTIONAL_ON.lock().map(|r| r.iter().any(|x| x == id)).unwrap_or(false);
    }
    REMOVED.lock().map(|r| r.iter().any(|x| x == id)).unwrap_or(false)
}

pub fn glyph(ui: &AppWindow, id: &str) -> SharedString {
    let i = ui.global::<Icons>();
    // a website on the home: the glyph picked when it was added
    if id.starts_with("web:") {
        return match crate::ctl_browser::shortcut_glyph(id).as_str() {
            "star" => i.get_star_f(),
            "music" => i.get_music_f(),
            "video" => i.get_video_f(),
            "message" => i.get_message_f(),
            "doc" => i.get_doc_f(),
            "bag" => i.get_bag_f(),
            _ => i.get_globe_f(),
        };
    }
    match id {
        "phone" => i.get_app_phone(),
        "messages" => i.get_app_messages(),
        "browser" => i.get_app_browser(),
        "camera" => i.get_app_camera(),
        "files" => i.get_app_files(),
        "calendar" => i.get_app_calendar(),
        "notes" => i.get_app_notes(),
        "clock" => i.get_app_clock(),
        "settings" | "system" => i.get_app_settings(),
        "log" => i.get_code_f(),
        "calculator" => i.get_app_calculator(),
        "store" => i.get_app_store(),
        "detox" => i.get_app_detox(),
        "2048" => i.get_app_g2048(),
        "tower" => i.get_app_tower(),
        "weather" => i.get_app_weather(),
        "music" => i.get_app_music(),
        "radio" => i.get_app_radio(),
        "mail" => i.get_app_mail(),
        "remote" => i.get_app_remote(),
        "novagram" => i.get_app_novagram(),
        "maps" => i.get_app_maps(),
        "code" => i.get_app_code(),
        "linux.amberol" => i.get_music_f(),
        "linux.foliate" => i.get_doc_f(),
        "linux.tuba" => i.get_message_f(),
        "linux.dialect" => i.get_language_f(),
        "linux.gnome-text-editor" => i.get_edit_f(),
        "linux.gnome-console" => i.get_code_f(),
        "linux.gnome-chess" => i.get_star_f(),
        "linux.loupe" => i.get_picture_f(),
        "linux.gnome-weather" => i.get_sun_f(),
        "linux.gnome-sudoku" => i.get_keypad_f(),
        "linux.gnome-mines" => i.get_flag_f(),
        "linux.warp" => i.get_send_f(),
        "linux.flare" | "linux.dino" => i.get_message_f(),
        "linux.komikku" => i.get_doc_f(),
        "linux.solanum" => i.get_timer_f(),
        "wifi" => i.get_wifi_f(),
        "dati" => i.get_data_f(),
        "bt" => i.get_bluetooth_f(),
        "torcia" => i.get_torch_f(),
        "rot" => i.get_rotate_f(),
        "abright" => i.get_auto_bright_f(),
        "eco" => i.get_leaf_f(),
        "night" => i.get_nightlight_f(),
        "dark" => i.get_moon_f(),
        "dnd" => i.get_dnd_f(),
        "airplane" => i.get_airplane_f(),
        "hotspot" => i.get_hotspot_f(),
        "android" => i.get_android_f(),
        "alarm" => i.get_alarm_f(),
        "gps" => i.get_location_f(),
        _ => i.get_android_f(),
    }
}

impl State {
    fn new(store: Store, now: NaiveDateTime, live: bool) -> Self {
        let today = now.date();
        let wifi = if live { sys::has_wifi() && sys::wifi_on() } else { true };
        State {
            store,
            live,
            today,
            cal_year: today.year(),
            cal_month: today.month(),
            cal_sel: today.day(),
            toggles: vec![
                Toggle { id: "wifi", label: "Internet", on: wifi },
                Toggle { id: "bt", label: "Bluetooth", on: false },
                Toggle { id: "dnd", label: "Do Not Disturb", on: false },
                Toggle { id: "dark", label: "Dark theme", on: true },
                Toggle { id: "torcia", label: "Flashlight", on: false },
                Toggle { id: "dati", label: "Mobile data", on: false },
                Toggle { id: "eco", label: "Battery Saver", on: false },
                Toggle { id: "night", label: "Night Light", on: false },
                Toggle { id: "rot", label: "Auto-rotate", on: false },
                Toggle { id: "abright", label: "Adaptive brightness", on: false },
                Toggle { id: "detox", label: "Detox", on: false },
                Toggle { id: "airplane", label: "Airplane mode", on: false },
                Toggle { id: "alarm", label: "Alarm", on: false },
                Toggle { id: "android", label: "Android", on: false },
                Toggle { id: "gps", label: "Location", on: false },
            ],
            recents: Vec::new(),
            search: String::new(),
            note_filter: 0,
            modem_ok: false,
            call: None,
            voice_on: false,
            missed: 0,
            open_thread: String::new(),
            msg_sel: Vec::new(),
            msg_pick: Vec::new(),
            notifs: Vec::new(),
            next_notif: 1,
            work: Default::default(),
            ring_timer: None,
            hud_timer: None,
            headsup_timer: None,
            screen_off: false,
            tabs: vec![Tab::default()],
            tab: 0,
            cwd: crate::files::home(),
            entries: Vec::new(),
            scroll_gen: 0,
            fx: Default::default(),
        }
    }

    pub fn toggle_on(&self, id: &str) -> bool {
        self.toggles.iter().find(|t| t.id == id).map(|t| t.on).unwrap_or(false)
    }

    /// Aggiunge una notifica all'elenco, senza suoni né banner
    pub fn notify(&mut self, app_id: &str, title: &str, text: &str) -> NotifItem {
        let now = Local::now();
        let item = NotifItem {
            id: self.next_notif,
            app: title.into(),
            app_id: app_id.into(),
            glyph: icon_path(app_id).into(),
            time: format!("{:02}:{:02}", now.hour(), now.minute()).into(),
            text: text.into(),
            android: !SYSTEM_APPS.iter().any(|(id, _, _)| *id == app_id) && app_id != "system",
            progress: -1.0,
            actions: 0,
        };
        self.next_notif += 1;
        self.notifs.retain(|n| !(n.app_id == item.app_id && n.app == item.app));
        self.notifs.insert(0, item.clone());
        self.notifs.truncate(8);
        item
    }
}

thread_local! {
    static UI: RefCell<Option<slint::Weak<AppWindow>>> = const { RefCell::new(None) };
}

/// A notification for work in progress (install, download, Android start):
/// one card per `key`, updated in place; `p` from 0 to 1, or None when done
/// (the card stays with its final text). Callable from any thread
pub fn work_notif(key: &str, app_id: &str, title: &str, text: &str, p: Option<f32>) {
    let (key, app_id, title, text) = (key.to_string(), app_id.to_string(), title.to_string(), text.to_string());
    let _ = slint::invoke_from_event_loop(move || {
        let Some(ui) = ui_handle() else { return };
        let Some(st) = shared() else { return };
        let mut s = st.borrow_mut();
        // turned off for this app in Settings > Notifications: no card either
        if notif_off(&s, &app_id) {
            return;
        }
        let now = Local::now();
        let id = s.work.get(&key).copied().unwrap_or_else(|| {
            let id = s.next_notif;
            s.next_notif += 1;
            id
        });
        s.work.insert(key, id);
        s.notifs.retain(|n| n.id != id);
        s.notifs.insert(0, NotifItem {
            id,
            app: title.into(),
            app_id: app_id.clone().into(),
            glyph: icon_path(&app_id).into(),
            time: format!("{:02}:{:02}", now.hour(), now.minute()).into(),
            text: text.into(),
            android: false,
            progress: p.unwrap_or(-1.0),
            actions: 0,
        });
        s.notifs.truncate(8);
        push_notifs(&ui, &s);
    });
}

/// A short message at the bottom of the screen, from any thread
pub fn toast_any(text: &str) {
    let text = text.to_string();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui_handle() {
            toast(&ui, &text);
        }
    });
}

pub fn ui_handle() -> Option<AppWindow> {
    UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()))
}

/// Percorso dell'icona di un'app (stesse icone del launcher)
pub fn icon_path(app_id: &str) -> String {
    ui_handle().map(|ui| glyph(&ui, app_id).to_string()).unwrap_or_default()
}

/// Notifica completa: elenco, banner in alto, suono e vibrazione secondo la modalità
/// Notifications turned off for this app in its options
pub fn notif_off(st: &State, app_id: &str) -> bool {
    st.store.data.prefs.get("notif_off").map(|v| v.split(',').any(|x| x == app_id)).unwrap_or(false)
}

/// The notification's id, or -1 when this app's notifications are off
pub fn post(ui: &AppWindow, st: &mut State, app_id: &str, title: &str, text: &str, sound: crate::feedback::Sound) -> i32 {
    if notif_off(st, app_id) {
        return -1;
    }
    let item = st.notify(app_id, title, text);
    let id = item.id;
    push_notifs(ui, st);
    push_apps(ui, st);
    let shell = ui.global::<Shell>();
    let in_app = shell.get_app_open() && shell.get_app_id() == app_id;
    // Detox: only calls, messages and the system speak up; the rest waits
    // quietly in the shade
    if crate::ctl_detox::quiet(ui, app_id) {
        return id;
    }
    // Do Not Disturb: into the shade without a sound, a buzz or a banner
    if st.toggle_on("dnd") {
        return id;
    }
    if !in_app {
        shell.set_headsup(item);
        shell.set_headsup_shown(true);
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(4200), || {
            if let Some(ui) = ui_handle() {
                ui.global::<Shell>().set_headsup_shown(false);
            }
        });
        st.headsup_timer = Some(t);
    }
    alert(ui, sound, 220);
    id
}

/// Suono o vibrazione secondo squillo / vibrazione / silenzioso
pub fn alert(ui: &AppWindow, sound: crate::feedback::Sound, vibrate_ms: u16) {
    let sys = ui.global::<Sys>();
    match sys.get_ringer() {
        0 => {
            let sound = match sound {
                crate::feedback::Sound::Notification | crate::feedback::Sound::Message => crate::feedback::Sound::Tone(sys.get_notif_tone()),
                s => s,
            };
            if HAS_AUDIO.with(|a| a.get()) {
                play_system(sound, sys.get_volume());
            } else {
                // No sound card on this phone yet: at least feel it
                crate::feedback::vibrate(vibrate_ms.max(120));
            }
            if matches!(sound, crate::feedback::Sound::Ring(_)) && sys.get_vibrate_on_ring() {
                crate::feedback::vibrate(vibrate_ms);
            }
        }
        1 => crate::feedback::vibrate(vibrate_ms),
        _ => {}
    }
}

thread_local! {
    static TOAST: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// Messaggio breve in basso (snackbar)
pub fn toast(ui: &AppWindow, text: &str) {
    let sh = ui.global::<Shell>();
    sh.set_toast(crate::i18n::tr(text).into());
    sh.set_toast_shown(true);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2800), || {
        if let Some(ui) = ui_handle() {
            ui.global::<Shell>().set_toast_shown(false);
        }
    });
    TOAST.with(|x| *x.borrow_mut() = Some(t));
}

/// Squillo continuo per la chiamata in arrivo
pub fn start_ring(st: &mut State) {
    if st.ring_timer.is_some() {
        return;
    }
    // Do Not Disturb: the call shows on screen, the phone stays silent
    if st.toggle_on("dnd") {
        return;
    }
    let tick = || {
        if let Some(ui) = ui_handle() {
            let tone = ui.global::<Sys>().get_ringtone();
            alert(&ui, crate::feedback::Sound::Ring(tone), 900);
        }
    };
    tick();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(crate::feedback::RING_CYCLE_MS), tick);
    st.ring_timer = Some(t);
}

pub fn stop_ring(st: &mut State) {
    st.ring_timer = None;
}

fn show_hud(ui: &AppWindow, st: &mut State) {
    ui.global::<Shell>().set_volume_hud(true);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2200), || {
        if let Some(ui) = ui_handle() {
            ui.global::<Shell>().set_volume_hud(false);
        }
    });
    st.hud_timer = Some(t);
}

fn volume_step(ui: &AppWindow, st: &mut State, dir: i32) {
    let sys = ui.global::<Sys>();
    let media = media_active(ui);
    sys.set_media_active(media);
    if media {
        let v = (sys.get_media_volume() + dir as f32 / 15.0).clamp(0.0, 1.0);
        sys.set_media_volume(v);
        apply_volumes(ui);
        show_hud(ui, st);
        let _ = slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
            remember("media_volume", format!("{:.3}", v));
        });
        return;
    }
    let v = (sys.get_volume() + dir as f32 / 15.0).clamp(0.0, 1.0);
    sys.set_volume(v);
    // Come su Android: a zero si passa in vibrazione, risalendo torna lo squillo
    if v <= 0.001 && sys.get_ringer() == 0 {
        sys.set_ringer(1);
        crate::feedback::vibrate(120);
    } else if v > 0.001 && dir > 0 && sys.get_ringer() != 0 {
        sys.set_ringer(0);
    }
    let (r, vol) = (sys.get_ringer(), v);
    apply_volumes(ui);
    show_hud(ui, st);
    let _ = slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
        remember("ringer", r.to_string());
        remember("volume", format!("{:.3}", vol));
    });
}

thread_local! {
    static SAVE_LATER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// Remember a setting (survives restart and power off). Saved to disk a
/// second later, so sliders write once and not at every step
pub fn remember(k: &str, v: String) {
    let Some(st) = shared() else { return };
    let Ok(mut s) = st.try_borrow_mut() else { return };
    if s.store.data.prefs.get(k) == Some(&v) {
        return;
    }
    s.store.data.prefs.insert(k.to_string(), v);
    drop(s);
    SAVE_LATER.with(|t| {
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(900), || {
            if let Some(st) = shared() {
                if let Ok(s) = st.try_borrow() {
                    s.store.save();
                }
            }
        });
        *t.borrow_mut() = Some(timer);
    });
}

/// The hardware level, set in the background: amixer is a program, and
/// running it on every slider step made the slider lag. Only the latest
/// value is written, by one worker at a time
fn sys_set_volume(v: f32) {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    static WANT: AtomicU32 = AtomicU32::new(0);
    static BUSY: AtomicBool = AtomicBool::new(false);
    WANT.store(v.to_bits(), Ordering::Relaxed);
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::bg(|| {
        let mut done = u32::MAX;
        loop {
            let w = WANT.load(Ordering::Relaxed);
            if w == done {
                BUSY.store(false, Ordering::SeqCst);
                // a value that came in while we were finishing
                if WANT.load(Ordering::Relaxed) != done && !BUSY.swap(true, Ordering::SeqCst) {
                    continue;
                }
                return;
            }
            sys::set_volume(f32::from_bits(w));
            done = w;
        }
    });
}

thread_local! {
    // the hardware level now: the louder of ring (when it rings) and media
    static HW_LEVEL: std::cell::Cell<f32> = const { std::cell::Cell::new(0.6) };
    static LIVE_AUDIO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Two volumes like Android: ring and system sounds, and media. The
/// hardware is set to the louder one, each stream plays at its share of it
pub fn apply_volumes(ui: &AppWindow) {
    let sys = ui.global::<Sys>();
    // the hardware follows the media volume: the browser, Android and Linux
    // apps play straight through it, so with the ring volume higher their
    // sound stayed loud at the lowest media step (05/12). System sounds lift
    // it only while they play (play_system)
    let media = sys.get_media_volume();
    let hw = media;
    HW_LEVEL.with(|h| h.set(hw));
    if LIVE_AUDIO.with(|l| l.get()) {
        sys_set_volume(hw);
    }
    crate::player::set_media_gain(if hw > 0.001 { media / hw } else { 0.0 });
}

/// A system sound at volume v: the hardware goes up for it if needed, the
/// media level stays where it is
pub fn play_system(sound: crate::feedback::Sound, v: f32) {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.001 {
        return;
    }
    let mut hw = HW_LEVEL.with(|h| h.get());
    if v > hw {
        hw = v;
        HW_LEVEL.with(|h| h.set(hw));
        if LIVE_AUDIO.with(|l| l.get()) {
            sys_set_volume(hw);
        }
        if let Some(ui) = ui_handle() {
            let media = ui.global::<Sys>().get_media_volume();
            crate::player::set_media_gain(media / hw);
        }
        // back to the media level once the sound is over (a ringtone or an
        // alarm plays again every cycle and lifts it again)
        let raised = hw;
        slint::Timer::single_shot(std::time::Duration::from_millis(3000), move || {
            if HW_LEVEL.with(|h| (h.get() - raised).abs() < 0.0001) {
                if let Some(ui) = ui_handle() {
                    apply_volumes(&ui);
                }
            }
        });
    }
    crate::feedback::play(sound, v / hw);
}

/// Music, radio, a video or an app with sound in front: the volume keys
/// move the media volume and the panel shows its bar
fn media_active(ui: &AppWindow) -> bool {
    ui.global::<crate::Audio>().get_active() || ui.global::<Shell>().get_wl_app() || ui.global::<Files>().get_audio_active()
}

/// Tasti fisici: arrivano dal thread evdev tramite il ciclo eventi
/// Power and volume down: the screen as it is, with the apps on it, saved
/// in Pictures/Screenshots (Files > Images shows it at once)
pub fn take_screenshot(ui: &AppWindow) {
    ui.global::<Shell>().set_capturing(true);
    let shot = ui.window().take_snapshot();
    ui.global::<Shell>().set_capturing(false);
    let shot = match shot {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cheip-shell: screenshot: {e}");
            toast(ui, "Couldn't take a screenshot");
            return;
        }
    };
    crate::feedback::vibrate(25);
    let flash = ui.global::<Shell>();
    flash.set_shot_flash(true);
    slint::Timer::single_shot(std::time::Duration::from_millis(160), || {
        if let Some(ui) = ui_handle() {
            ui.global::<Shell>().set_shot_flash(false);
        }
    });
    let dir = crate::files::home().join("Pictures/Screenshots");
    let name = format!("Screenshot_{}.png", Local::now().format("%Y%m%d_%H%M%S"));
    let path = dir.join(&name);
    let (w, h) = (shot.width(), shot.height());
    let bytes: Vec<u8> = shot.as_bytes().to_vec();
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(&dir);
        // the window is drawn without its alpha: opaque, as on the screen
        let mut px = bytes;
        for a in px.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        let ok = image::RgbaImage::from_raw(w, h, px).map(|img| img.save_with_format(&path, image::ImageFormat::Png).is_ok()).unwrap_or(false);
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(ui), Some(st)) = (ui_handle(), shared()) else { return };
            if !ok {
                toast(&ui, "Couldn't save the screenshot");
                return;
            }
            if let Ok(mut s) = st.try_borrow_mut() {
                post(&ui, &mut s, "files", "Screenshot saved", "In Pictures, Screenshots", crate::feedback::Sound::Lock);
            }
            crate::ctl_files::index(&ui, &st, true);
        });
    });
}

pub fn on_key(k: crate::keys::Key) {
    let (Some(ui), Some(st)) = (ui_handle(), shared()) else { return };
    let mut s = st.borrow_mut();
    match k {
        crate::keys::Key::Screenshot => {
            drop(s);
            take_screenshot(&ui);
        }
        crate::keys::Key::VolumeUp => volume_step(&ui, &mut s, 1),
        crate::keys::Key::VolumeDown => volume_step(&ui, &mut s, -1),
        crate::keys::Key::Home => {
            // Screen off: wake it like a short press of power
            if s.screen_off {
                drop(s);
                on_key(crate::keys::Key::Power);
                return;
            }
            drop(s);
            let g = ui.global::<Shell>();
            g.set_controls_open(false);
            if g.get_app_open() {
                g.invoke_close_app();
            }
        }
        // Touch keys beside Home (Galaxy S4): they do not wake the screen,
        // a brush in the pocket must not turn it on
        crate::keys::Key::Back | crate::keys::Key::Recents => {
            if s.screen_off {
                return;
            }
            drop(s);
            if k == crate::keys::Key::Back { ui.invoke_hw_back() } else { ui.invoke_hw_recents() }
        }
        crate::keys::Key::PowerLong => {
            if s.ring_timer.is_some() {
                stop_ring(&mut s);
                return;
            }
            if s.screen_off {
                s.screen_off = false;
                ui.global::<Shell>().set_screen_off(false);
                crate::ctl_bright::screen_on();
                if s.live { sys::set_screen(true); }
            }
            ui.global::<Shell>().set_power_menu(true);
        }
        crate::keys::Key::Power => {
            // Durante uno squillo il tasto accensione silenzia, come sui telefoni veri
            if s.ring_timer.is_some() {
                stop_ring(&mut s);
                return;
            }
            // Pressed twice quickly: the camera, from anywhere (Settings > Gestures)
            thread_local! { static LAST_POWER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
            let now_ms = crate::keys::mono_ms();
            // a real double press: the second one between 90 and 650 ms after
            // the first (faster is a bounce of the same press, it opened the
            // camera on a single press)
            let gap = LAST_POWER.with(|l| now_ms.saturating_sub(l.get()));
            if gap < 90 {
                return;
            }
            LAST_POWER.with(|l| l.set(now_ms));
            let quick = gap < 650;
            // what it opens: Settings > Gestures (any app, the flashlight, or off)
            let target = {
                // off unless chosen in Settings > Gestures
                let label = s.store.data.prefs.get("powerapp").cloned()
                    .unwrap_or_else(|| if s.store.data.prefs.get("powercam").map(|v| v == "1").unwrap_or(false) { "Camera".into() } else { "Off".into() });
                crate::ctl_settings::shortcut_target(&ui, &label)
            };
            if quick && !target.is_empty() && s.call.is_none() {
                LAST_POWER.with(|l| l.set(0));
                s.screen_off = false;
                crate::keys::touch_activity();
                let g = ui.global::<Shell>();
                g.set_screen_off(false);
                crate::ctl_bright::screen_on();
                g.set_controls_open(false);
                if s.live {
                    sys::set_screen(true);
                    std::thread::spawn(|| { sys::helper(&["ui", "on"]); });
                }
                drop(s);
                crate::feedback::vibrate(30);
                if target == "torcia" {
                    ui.global::<Sys>().invoke_toggle("torcia".into());
                    return;
                }
                // behind a PIN or pattern only the camera opens without it,
                // like on Android: other apps wait on the lock screen
                let secured = ui.global::<Sys>().get_lock_type() != 0 && g.get_screen() == crate::ScreenId::Lock;
                if secured && target != "camera" {
                    return;
                }
                g.invoke_unlock();
                if target == "torcia" {
                    ui.global::<Sys>().invoke_toggle("torcia".into());
                    return;
                }
                let w = ui.window().size().to_logical(ui.window().scale_factor());
                g.invoke_open_app(target.into(), w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
                return;
            }
            let off = !s.screen_off;
            set_screen_off(&ui, &mut s, off);
        }
    }
}

/// Change display power without simulating a key or unlocking the phone.
pub(super) fn set_screen_off(ui: &AppWindow, s: &mut State, off: bool) {
    if s.screen_off == off {
        return;
    }
    s.screen_off = off;
    let g = ui.global::<Shell>();
    if off {
        g.set_controls_open(false);
        g.set_screen(ScreenId::Lock);
    } else {
        crate::keys::touch_activity();
    }
    g.set_screen_off(off);
    g.set_power_menu(false);
    // The unlock tick is reserved for a real unlock (swipe or PIN).
    if off && ui.global::<Sys>().get_snd_lock() && ui.global::<Sys>().get_ringer() == 0 {
        play_system(crate::feedback::Sound::Lock, 0.4);
    }
    if s.live {
        sys::set_screen(!off);
    }
    std::thread::spawn(move || {
        sys::helper(&["ui", if off { "off" } else { "on" }]);
    });
    #[cfg(feature = "native")]
    {
        crate::ctl_wl::screen(ui, !off);
        if off && s.live {
            let keep = standby_keep(s);
            let keep_android = s.recents.iter().any(|r| r.android && keep.contains(&r.id));
            crate::ctl_wl::standby_enter(&keep, keep_android);
        } else {
            crate::ctl_wl::standby_leave();
        }
    }
    if off && s.live {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(60), standby_clean);
        STANDBY.with(|x| *x.borrow_mut() = Some(t));
    } else {
        STANDBY.with(|x| *x.borrow_mut() = None);
    }
}

thread_local! {
    static STANDBY: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

#[cfg(all(test, feature = "screens"))]
mod display_tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};

    struct Headless;
    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
        }
    }

    #[test]
    fn incoming_call_wakes_a_locked_display_even_when_silent() {
        slint::platform::set_platform(Box::new(Headless)).unwrap();
        let ui = AppWindow::new().unwrap();
        let store = Store::memory(Default::default());
        let mut state = State::new(store, Local::now().naive_local(), false);
        state.toggles.iter_mut().find(|t| t.id == "dnd").unwrap().on = true;
        set_screen_off(&ui, &mut state, true);

        crate::ctl_comm::simulate_incoming(&ui, &mut state, "123");

        assert!(!state.screen_off && !ui.global::<Shell>().get_screen_off());
        assert_eq!(ui.global::<Shell>().get_screen(), ScreenId::Lock);
        assert!(ui.global::<Phone>().get_incoming());
        assert!(state.ring_timer.is_none());
    }
}

/// The other Android apps open in the recent apps, not kept awake: with
/// 738 MB only one Android app runs at a time
pub fn other_android_apps(app: &str) -> Vec<String> {
    let Some(st) = shared() else { return Vec::new() };
    let Ok(s) = st.try_borrow() else { return Vec::new() };
    let keep = standby_keep(&s);
    s.recents.iter().filter(|r| r.android && r.id != app && !keep.contains(&r.id)).map(|r| r.id.clone()).collect()
}

/// An Android app is kept awake in Settings > Battery (and is open)
pub fn kept_android() -> bool {
    let Some(st) = shared() else { return false };
    let Ok(s) = st.try_borrow() else { return false };
    let keep = standby_keep(&s);
    s.recents.iter().any(|r| r.android && keep.contains(&r.id))
}

/// The apps kept awake in standby (Settings > Battery), for other modules
pub fn standby_kept() -> Vec<String> {
    shared().and_then(|st| st.try_borrow().ok().map(|s| standby_keep(&s))).unwrap_or_default()
}

fn standby_keep(st: &State) -> Vec<String> {
    let mut v: Vec<String> = st.store.data.prefs.get("standby_keep").map(|v| v.split(',').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default();
    for a in ["phone", "messages"] {
        if !v.iter().any(|x| x == a) {
            v.push(a.into());
        }
    }
    v
}

/// Screen off for a minute: apps closed (memory and battery), calls and
/// messages untouched (they live in the shell), the two chosen apps kept
fn standby_clean() {
    let (Some(ui), Some(st)) = (ui_handle(), shared()) else { return };
    let Ok(mut s) = st.try_borrow_mut() else { return };
    if !s.screen_off || s.call.is_some() || s.store.data.prefs.get("p_standby_clean").map(|v| v == "0").unwrap_or(false) {
        return;
    }
    let keep = standby_keep(&s);
    // an Android app still opening (Android starting): nothing is closed
    #[cfg(feature = "native")]
    if crate::ctl_wl::android_pending() {
        return;
    }
    #[cfg(feature = "native")]
    {
        let android: Vec<String> = s.recents.iter().filter(|r| r.android && !keep.contains(&r.id)).map(|r| r.id.clone()).collect();
        let keep_android = s.recents.iter().any(|r| r.android && keep.contains(&r.id));
        if !android.is_empty() || !keep_android {
            crate::ctl_wl::stop_android_apps(android, !keep_android);
        }
        for r in s.recents.iter().filter(|r| !r.android && !keep.contains(&r.id)) {
            crate::ctl_wl::kill_app(&r.id);
        }
    }
    s.recents.retain(|r| keep.contains(&r.id));
    push_recents(&ui, &s);
}

/// The apps that can be kept running in standby: the ones with a process
/// of their own (the browser, Android apps)
pub fn push_standby(ui: &AppWindow) {
    let Some(st) = shared() else { return };
    let Ok(s) = st.try_borrow() else { return };
    push_standby_from(ui, &s);
}

fn push_standby_from(ui: &AppWindow, s: &State) {
    let keep = standby_keep(s);
    // every app; Phone and Messages always on (calls and messages arrive)
    let v: Vec<crate::DetoxItem> = catalog()
        .into_iter()
        .map(|(id, name, _, _)| crate::DetoxItem { glyph: glyph(ui, &id), on: matches!(id.as_str(), "phone" | "messages") || keep.contains(&id), id: id.into(), name: name.into() })
        .collect();
    let names: Vec<String> = v.iter().filter(|a| a.on).map(|a| a.name.to_string()).collect();
    ui.global::<Sys>().set_standby_kept(names.join(", ").into());
    ui.global::<Sys>().set_standby_apps(slint::ModelRc::new(slint::VecModel::from(v)));
}

// ---------- refresh verso la UI ----------

thread_local! {
    static H24: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

static HW_STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static VBAT_HIST: std::sync::Mutex<std::collections::VecDeque<(u64, i32)>> = std::sync::Mutex::new(std::collections::VecDeque::new());
static UI_MAX_STALL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static UI_STALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Everything the Log app shows, read now (cheap sysfs and log files)
/// The Log app: a few fixed sections, each one card, so nothing jumps around
fn log_lines() -> Vec<LogSection> {
    let mut perf: Vec<String> = Vec::new();
    let mut battery: Vec<String> = Vec::new();
    let mut usb: Vec<String> = Vec::new();
    let mut wifi: Vec<String> = Vec::new();
    let mut other: Vec<String> = Vec::new();
    let diag = std::panic::catch_unwind(|| sys::diag_line(None)).unwrap_or_else(|_| "diagnostics failed".into());
    for item in diag.split(" | ") {
        let item = item.trim().to_string();
        if item.starts_with("cpu") || item.starts_with("load") || item.starts_with("shell") || item.starts_with("linuxkms") {
            perf.push(item);
        } else if item.starts_with("power") {
            battery.push(item);
        } else if item.starts_with("usb") {
            usb.push(item);
        } else if item.starts_with("net") || item.starts_with("rproc") {
            wifi.push(item);
        } else if !item.is_empty() {
            other.push(item);
        }
    }
    let stall = UI_MAX_STALL.swap(0, std::sync::atomic::Ordering::Relaxed);
    perf.push(format!("longest UI stall {stall} ms"));
    perf.push(format!("threads {}", sys::thread_cpu()));
    match sys::battery() {
        Some((b, ch)) => battery.insert(0, format!("{} {}", if b >= 0 { format!("{b}%") } else { "level unknown".into() }, if ch { "plugged in" } else { "on battery" })),
        None => battery.insert(0, "no reading".into()),
    }
    let tail = |path: &str, n: usize, out: &mut Vec<String>| {
        if let Ok(f) = std::fs::read_to_string(path) {
            let v: Vec<&str> = f.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            out.extend(v.iter().skip(v.len().saturating_sub(n)).map(|l| l.to_string()));
        }
    };
    {
        // Is it really charging? The battery voltage over the last minutes says it
        let h = VBAT_HIST.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(a), Some(b)) = (h.iter().rev().nth(5.min(h.len().saturating_sub(1))), h.back()) {
            let mins = (b.0.saturating_sub(a.0) as f32 / 60.0).max(0.0);
            let d = b.1 - a.1;
            battery.push(format!(
                "battery voltage {} mV, {}{} mV in {:.0} min: {}",
                b.1, if d >= 0 { "+" } else { "" }, d, mins,
                if mins < 1.0 { "measuring" } else if d >= 4 { "charging" } else if d <= -4 { "draining" } else { "steady" }
            ));
        } else {
            battery.push("battery voltage: first reading in a minute".into());
        }
    }
    match sys::battery_current_ma() {
        Some(ma) => battery.push(format!(
            "battery current {:.0} mA ({}), level from the charge counter",
            ma.abs(),
            if ma > 5.0 { "draining" } else if ma < -5.0 { "charging" } else { "idle" }
        )),
        None => battery.push("charge counter: waiting for a reading on battery (unplug once)".into()),
    }
    tail("/var/log/cheip-charger.txt", 8, &mut battery);
    tail("/var/log/cheip-usb.txt", 12, &mut usb);
    tail("/var/log/cheip-firmware.txt", 14, &mut wifi);
    let mut kernel = Vec::new();
    tail("/var/log/cheip-smp.txt", 4, &mut kernel);
    let mut gpu = Vec::new();
    tail("/var/log/cheip-dsi.txt", 7, &mut gpu);
    tail("/var/log/cheip-gpu.txt", 40, &mut gpu);
    tail("/var/log/cheip-grow.txt", 2, &mut other);
    [("Battery & charging", battery), ("Performance", perf), ("GPU", gpu), ("Wi-Fi", wifi), ("USB", usb), ("Kernel", kernel), ("Other", other)]
        .into_iter()
        .map(|(t, v)| LogSection { title: t.into(), body: (if v.is_empty() { "nothing yet".to_string() } else { v.join("\n") }).into() })
        .collect()
}

/// First weekday of the month (0 = Monday) and number of days
fn month_shape(y: i32, m: u32) -> (i32, i32) {
    let first = NaiveDate::from_ymd_opt(y, m.clamp(1, 12), 1).unwrap_or_default();
    let next = if m >= 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) }.unwrap_or_default();
    (first.weekday().num_days_from_monday() as i32, (next - first).num_days() as i32)
}

thread_local! {
    static LOG_MODEL: std::cell::RefCell<Option<std::rc::Rc<VecModel<LogSection>>>> = const { std::cell::RefCell::new(None) };
}

/// Updates the Log app in place: only the lines that changed are redrawn,
/// instead of rebuilding (and re-laying out) the whole list every few seconds
fn set_log(ui: &AppWindow, lines: Vec<LogSection>) {
    use slint::Model;
    LOG_MODEL.with(|m| {
        let mut m = m.borrow_mut();
        let vm = m.get_or_insert_with(|| {
            let vm = std::rc::Rc::new(VecModel::<LogSection>::default());
            ui.global::<Sys>().set_log_sections(ModelRc::from(vm.clone()));
            vm
        });
        for (i, l) in lines.iter().enumerate() {
            if i < vm.row_count() {
                if vm.row_data(i).as_ref() != Some(l) {
                    vm.set_row_data(i, l.clone());
                }
            } else {
                vm.push(l.clone());
            }
        }
        while vm.row_count() > lines.len() {
            vm.remove(vm.row_count() - 1);
        }
    });
}

pub fn push_clock_force(ui: &AppWindow) {
    LAST_MIN.with(|m| m.set(-1));
    push_clock(ui, Local::now().naive_local());
}

pub fn set_h24(on: bool) {
    H24.with(|h| h.set(on));
    LAST_MIN.with(|m| m.set(-1));
    if let Some(ui) = ui_handle() {
        push_clock(&ui, Local::now().naive_local());
    }
}

thread_local! {
    static LAST_MIN: std::cell::Cell<i64> = const { std::cell::Cell::new(-1) };
}

pub fn push_clock(ui: &AppWindow, now: NaiveDateTime) {
    // Redraw the clock texts only when the minute changes, not every second
    let key = now.and_utc().timestamp() / 60 + if H24.with(|h| h.get()) { 0 } else { 1 << 40 };
    if LAST_MIN.with(|m| m.replace(key)) == key {
        return;
    }
    let s = ui.global::<Sys>();
    let hour = if H24.with(|h| h.get()) { now.hour() } else { (now.hour() + 11) % 12 + 1 };
    s.set_time(format!("{:02}:{:02}", hour, now.minute()).into());
    s.set_hours(format!("{:02}", hour).into());
    s.set_minutes(format!("{:02}", now.minute()).into());
    s.set_date(cal::long_label(now.date()).into());
    // Settings > Date & time shows the current values
    s.set_dt(model(vec![now.year(), now.month() as i32, now.day() as i32, now.hour() as i32, now.minute() as i32]));
    // The date changed (midnight, or the time was just set): move the calendar to today
    if let Some(st) = shared() {
        if let Ok(mut st) = st.try_borrow_mut() {
            let today = now.date();
            if st.today != today {
                st.today = today;
                st.cal_year = today.year();
                st.cal_month = today.month();
                st.cal_sel = today.day();
                push_calendar(ui, &st);
            }
        }
    }
}

/// Hardware state read on a background thread: process spawns (waydroid,
/// mmcli) and sysfs scans never block the UI thread, which on the Lumia
/// has a single slow core to itself
#[derive(Clone, Default)]
pub struct Hw {
    pub battery: Option<(i32, bool)>,
    pub has_wifi: bool,
    pub wifi_connected: bool,
    pub wifi_level: i32,
    pub has_cell: bool,
    pub bt_connected: bool,
    pub diag: String,
    pub mem: (i32, i32),
    pub mem_android: i32,
    pub android: (bool, String),
    pub modem: Option<crate::modem::Status>,
    pub power: sys::PowerInfo,
    pub clocks: sys::ClockInfo,
    pub disk: (String, f32),
}

static HW: std::sync::Mutex<Option<Hw>> = std::sync::Mutex::new(None);
type Slow = (Option<(bool, String)>, Option<crate::modem::Status>);
static SLOW: std::sync::Mutex<Slow> = std::sync::Mutex::new((None, None));
static WEATHER_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WEATHER_CITY: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Voltage-based level jumps with the load (screen on/off, CPU): average it and
/// never let it move against the charger state, so lock screen and home agree
fn smooth_battery(raw: Option<(i32, bool)>) -> Option<(i32, bool)> {
    // The level is estimated from the battery voltage, which jumps up while
    // current flows in and sags under load. A real 2220 mAh battery cannot gain
    // more than ~1% per minute at 1 A, so the shown level moves at most that fast,
    // and plugging or unplugging the cable never makes it jump.
    static LAST: std::sync::Mutex<Option<(f32, web_time::Instant)>> = std::sync::Mutex::new(None);
    let (pct, ch) = raw?;
    if pct < 0 {
        return Some((pct, ch));
    }
    let now = web_time::Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let v = match *last {
        Some((prev, t)) => {
            let mins = now.duration_since(t).as_secs_f32() / 60.0;
            let target = pct as f32;
            if ch {
                // Charging: only up, at most 1% per minute
                prev.max(prev + (target - prev).clamp(0.0, mins))
            } else {
                // On battery: only down, at most 2% per minute
                prev.min(prev - (prev - target).clamp(0.0, mins * 2.0))
            }
        }
        None => pct as f32,
    };
    *last = Some((v, now));
    Some((v.round().clamp(0.0, 100.0) as i32, ch))
}

/// New memory reading from outside the hardware poll (an app was closed):
/// the cached snapshot follows, so the next poll doesn't show the old value
pub fn set_hw_mem(used: i32, total: i32) {
    if let Some(h) = HW.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        h.mem = (used, total);
    }
}

pub fn hw_snapshot() -> Option<Hw> {
    HW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn read_hw(last_ticks: &mut Option<u64>, secs: f32, waydroid_tick: bool, prev: &Option<Hw>) -> Hw {
    let now = sys::self_ticks();
    let cpu = match (now, *last_ticks) {
        (Some(a), Some(b)) => Some((a.saturating_sub(b)) as f32 / secs),
        _ => None,
    };
    *last_ticks = now;
    let (used, total) = sys::memory();
    let _ = (waydroid_tick, prev);
    // Slow probes (waydroid is a Python program, mmcli can wait on D-Bus) live
    // in their own thread: battery and the rest never wait for them
    let (android, modem) = SLOW.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let android = android.unwrap_or((false, "Checking".into()));
    let mem_android = if android.0 { sys::android_memory().min(used) } else { 0 };
    Hw {
        battery: smooth_battery(sys::battery()),
        has_wifi: sys::has_wifi(),
        wifi_connected: sys::wifi_connected(),
        wifi_level: if sys::wifi_connected() { sys::wifi_level() } else { 0 },
        has_cell: sys::has_cell(),
        bt_connected: sys::bt_connected(),
        diag: sys::diag_line(cpu),
        mem: (used, total),
        mem_android,
        android,
        modem,
        power: sys::power_info(),
        clocks: sys::clock_info(),
        disk: disk_usage(),
    }
}

#[cfg(not(feature = "native"))]
fn disk_usage() -> (String, f32) { (String::new(), 0.0) }

#[cfg(feature = "native")]
fn disk_usage() -> (String, f32) {
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let path = std::ffi::CString::new("/").unwrap();
    if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
        return (String::new(), 0.0);
    }
    let total = st.f_blocks as f64 * st.f_frsize as f64;
    let free = st.f_bavail as f64 * st.f_frsize as f64;
    let gb = |b: f64| b / 1_073_741_824.0;
    (format!("{:.1} / {:.1} GB", gb(total - free), gb(total)), ((total - free) / total.max(1.0)) as f32)
}

fn android_ready() -> bool {
    #[cfg(feature = "native")]
    return crate::ctl_wl::android_ready();
    #[cfg(not(feature = "native"))]
    false
}

/// Android being downloaded and set up: a line for Settings
fn android_setup_progress() -> Option<String> {
    let log = std::fs::read_to_string("/run/cheip-android-setup.log").ok()?;
    if let Some(l) = log.lines().rev().find(|l| l.starts_with("cheip-exit")) {
        return if l.trim() == "cheip-exit 0" { None } else { Some("Set up failed, check the Wi-Fi and try again".into()) };
    }
    // waydroid prints "[Downloading] 123.45 MB/567.89 MB ..." only on a
    // terminal; in the background log it prints nothing, so count the bytes
    // already in its download cache (0.4.90 showed no progress at all)
    let Some(last) = log.split(['\r', '\n']).rev().find(|l| l.contains("MB/")) else {
        let got: u64 = std::fs::read_dir("/var/lib/waydroid/cache_http")
            .map(|d| d.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0);
        return Some(if got > 0 {
            format!("Downloading Android: {} MB so far", got / 1_048_576)
        } else {
            "Setting up Android…".into()
        });
    };
    let nums: Vec<f32> = last
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|x| x.parse().ok())
        .collect();
    match nums.as_slice() {
        [a, b, ..] if *b > 0.0 => Some(format!("Downloading Android: {:.0} of {:.0} MB", a, b)),
        _ => Some("Setting up Android…".into()),
    }
}

/// A phase set by an action (starting, stopping, downloading) wins over
/// the 30 second reading until the action ends
static ANDROID_PHASE: std::sync::Mutex<Option<(String, f32, String)>> = std::sync::Mutex::new(None);

fn android_phase(ui: &AppWindow, phase: &str, p: f32, text: &str) {
    *ANDROID_PHASE.lock().unwrap_or_else(|e| e.into_inner()) = if phase.is_empty() { None } else { Some((phase.into(), p, text.into())) };
    if !phase.is_empty() {
        let s = ui.global::<Sys>();
        s.set_android_phase(phase.into());
        s.set_android_progress(p);
        s.set_android_state(text.into());
    }
}

fn android_phase_any(phase: &str, p: f32, text: &str) {
    let (phase, text) = (phase.to_string(), text.to_string());
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui_handle() {
            android_phase(&ui, &phase, p, &text);
        }
    });
}

/// Read Android's state now (after an action), not in 30 seconds
fn refresh_android_now() {
    crate::bg(|| {
        android_slow_round();
        let _ = slint::invoke_from_event_loop(|| {
            if let Some(ui) = ui_handle() {
                push_hw(&ui);
            }
        });
    });
}

/// While Android downloads and installs: progress every 3 seconds, in
/// Settings and in a notification
fn android_setup_watch() {
    let t = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3));
        let log = std::fs::read_to_string("/run/cheip-android-setup.log").unwrap_or_default();
        if let Some(l) = log.lines().rev().find(|l| l.starts_with("cheip-exit")) {
            if l.trim() == "cheip-exit 0" {
                work_notif("android-setup", "settings", "Android", "Set up. Open an Android app or the Store", None);
                toast_any("Android is set up");
            } else {
                work_notif("android-setup", "settings", "Android", "Set up failed. Check the Wi-Fi and tap Set up again", None);
                toast_any("Android set up failed");
            }
            android_phase_any("", -1.0, "");
            refresh_android_now();
            return;
        }
        let text = android_setup_progress().unwrap_or_else(|| "Setting up Android…".into());
        let p = text
            .strip_prefix("Downloading Android: ")
            .and_then(|r| {
                let n: Vec<f32> = r.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter_map(|x| x.parse().ok()).collect();
                (n.len() >= 2 && n[1] > 0.0).then(|| n[0] / n[1])
            })
            .unwrap_or(-1.0);
        let phase = if text.starts_with("Downloading") { "download" } else { "setup" };
        work_notif("android-setup", "settings", "Android", &text, Some(if p >= 0.0 { p } else { 0.0 }));
        android_phase_any(phase, p, &text.replace("Downloading Android: ", ""));
        if t.elapsed() > std::time::Duration::from_secs(3 * 3600) {
            return;
        }
    }
}

fn android_slow_round() {
    let android = if !sys::waydroid_installed() {
        (false, "Waydroid not installed".to_string())
    } else if let Some(p) = android_setup_progress() {
        (false, p)
    } else if !android_ready() {
        (false, "About 600 MB over Wi-Fi, downloaded once".to_string())
    } else if sys::waydroid_running() {
        (true, "Running. It suspends after 2 minutes with no Android apps".to_string())
    } else {
        (false, "Suspended. It starts by itself when you open an Android app".to_string())
    };
    SLOW.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(android);
}

/// Starts the background reader (call once, on the phone)
pub fn start_hw_thread() {
    let _ = std::thread::Builder::new().name("hw-slow".into()).spawn(|| loop {
        let _ = std::panic::catch_unwind(slow_round);
        std::thread::sleep(std::time::Duration::from_secs(30));
    });
    fn slow_round() {
        android_slow_round();
    }
    // the modem on its own, often: the SIM PIN screen must come up right
    // after the start, not half a minute later
    let _ = std::thread::Builder::new().name("modem".into()).spawn(|| loop {
        if let Ok(modem) = std::panic::catch_unwind(crate::modem::status) {
            let _ = std::panic::catch_unwind(|| crate::modem::keep_up(&modem));
            SLOW.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(modem);
        }
        std::thread::sleep(std::time::Duration::from_secs(6));
    });
    let _ = std::thread::Builder::new().name("hw-reader".into()).spawn(|| {
        let mut ticks = None;
        let mut n: u32 = 0;
        loop {
            let prev = hw_snapshot();
            // A panic in one reading must not stop the battery and the rest
            let Ok(hw) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_hw(&mut ticks, 5.0, n % 6 == 0, &prev))) else {
                std::thread::sleep(std::time::Duration::from_secs(5));
                continue;
            };
            // Battery voltage history: one sample a minute, for the charging trend in the Log
            if n % 12 == 0 {
                if let Some(mv) = sys::vbat_mv() {
                    let mut h = VBAT_HIST.lock().unwrap_or_else(|e| e.into_inner());
                    h.push_back((crate::keys::mono_secs(), mv));
                    while h.len() > 30 { h.pop_front(); }
                }
            }
            *HW.lock().unwrap_or_else(|e| e.into_inner()) = Some(hw);
            HW_STAMP.store(crate::keys::mono_secs(), std::sync::atomic::Ordering::Relaxed);
            n += 1;
            // screen off: a reading every 30 s is plenty and lets the CPU sleep
            let off = std::path::Path::new("/run/cheip-screen-off").exists();
            std::thread::sleep(std::time::Duration::from_secs(if off { 30 } else { 5 }));
        }
    });
}

thread_local! {
    static PREV_CHARGING: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static LOW_WARNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CHARGE_TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    pub static HAS_AUDIO: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Charger cable state from a fast watcher (0 unknown, 1 unplugged, 2 plugged):
/// the battery reading comes every 5 s, the cable must react at once
static PLUGGED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn plugged_now() -> Option<bool> {
    match PLUGGED.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// A computer at the other end of the cable (the USB gadget is configured)
static USB_HOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn usb_host_now() -> bool {
    std::fs::read_dir("/sys/class/udc")
        .ok()
        .and_then(|mut d| d.next())
        .and_then(|e| e.ok())
        .and_then(|e| std::fs::read_to_string(e.path().join("state")).ok())
        .map(|s| s.trim() == "configured")
        .unwrap_or(false)
}

pub fn start_plug_watch() {
    let _ = std::thread::Builder::new().name("plug-watch".into()).spawn(|| {
        let mut n = 0u32;
        loop {
            if let Some(on) = sys::charger_online() {
                PLUGGED.store(if on { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
            }
            if n % 8 == 0 {
                USB_HOST.store(usb_host_now(), std::sync::atomic::Ordering::Relaxed);
            }
            n = n.wrapping_add(1);
            // screen off: a look a second is enough, the CPU can sleep
            let off = std::path::Path::new("/run/cheip-screen-off").exists();
            std::thread::sleep(std::time::Duration::from_millis(if off { 1000 } else { 250 }));
        }
    });
}

thread_local! {
    static PREV_HOST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Plugged into a computer: say how to see the files from there (as Android
/// does), once per connection
fn check_usb_host(ui: &AppWindow) {
    let host = USB_HOST.load(std::sync::atomic::Ordering::Relaxed);
    if PREV_HOST.with(|p| p.replace(host)) == host || !host {
        return;
    }
    let Some(st) = shared() else { return };
    let Ok(mut s) = st.try_borrow_mut() else { return };
    let on = s.store.data.prefs.get("usb_files").map(|v| v == "1").unwrap_or(false);
    let text = if on { "File transfer on: open Cheip OS on the computer" } else { "Charging. Tap to turn on File transfer" };
    s.notify("usb", "Connected to a computer", text);
    push_notifs(ui, &s);
}

/// File transfer over the cable on or off (Settings > Connected devices)
pub fn set_usb_files(ui: &AppWindow, on: bool) {
    if let Some(st) = shared() {
        if let Ok(mut s) = st.try_borrow_mut() {
            s.store.data.prefs.insert("usb_files".into(), if on { "1" } else { "0" }.into());
            s.store.save();
        }
    }
    toast(ui, if on { "Turning on file transfer…" } else { "File transfer off" });
    crate::bg(move || {
        let ok = sys::helper(&["usb", "files", if on { "on" } else { "off" }]);
        eprintln!("usb: file transfer {} -> {}", if on { "on" } else { "off" }, if ok { "ok" } else { "failed" });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_handle() else { return };
            if on {
                toast(&ui, if ok { crate::system::dev_str("File transfer on: the computer sees the phone") } else { "File transfer could not start. Try the cable again" });
            }
            if !ok && on {
                if let Some(st) = shared() {
                    if let Ok(mut s) = st.try_borrow_mut() {
                        s.store.data.prefs.insert("usb_files".into(), "0".into());
                        s.store.save();
                    }
                }
                crate::ctl_settings::refresh(&ui);
            }
        });
    });
}

/// Every 250 ms on the UI thread: the cable was just plugged in or out
fn check_plug(ui: &AppWindow) {
    check_usb_host(ui);
    let Some(ch) = plugged_now() else { return };
    if PREV_CHARGING.with(|p| p.get()) == Some(ch) {
        return;
    }
    let s = ui.global::<Sys>();
    s.set_charging(ch);
    plug_changed(ui, ch);
}

fn plug_changed(ui: &AppWindow, ch: bool) {
    let s = ui.global::<Sys>();
    {
        // Charger plugged in: short rising sound
        let prev = PREV_CHARGING.with(|p| p.get());
        if prev == Some(true) && !ch {
            crate::ctl_battery::unplugged();
            if s.get_snd_charge() && s.get_ringer() == 0 && HAS_AUDIO.with(|a| a.get()) {
                play_system(crate::feedback::Sound::Unplug, s.get_volume().max(0.3));
            }
        }
        if PREV_CHARGING.with(|p| p.replace(Some(ch))) == Some(false) && ch {
            // Always a buzz, so the plug is felt even in silent mode
            crate::feedback::vibrate(150);
            if s.get_snd_charge() && s.get_ringer() == 0 && HAS_AUDIO.with(|a| a.get()) {
                play_system(crate::feedback::Sound::Charge, s.get_volume().max(0.3));
            }
            // Wake the screen for a moment (even from off) and show the charging animation
            let shell = ui.global::<Shell>();
            let was_off = shell.get_screen_off();
            shell.set_screen_off(false);
            shell.set_charge_anim(true);
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2600), move || {
                if let Some(ui) = ui_handle() {
                    let shell = ui.global::<Shell>();
                    shell.set_charge_anim(false);
                    if was_off && shared().is_some_and(|st| st.borrow().screen_off) {
                        shell.set_screen_off(true);
                        shell.set_wl_kb(false);
                    }
                }
            });
            CHARGE_TIMER.with(|c| *c.borrow_mut() = Some(t));
        }
    }
}

fn dur_text(h: f64) -> String {
    let m = (h * 60.0).round() as i64;
    if m < 60 {
        format!("{m} min")
    } else if m < 600 {
        format!("{} h {} min", m / 60, m % 60)
    } else {
        format!("{} h", m / 60)
    }
}

thread_local! {
    /// Battery Saver turned on by the automatic threshold (off again on charge)
    static AUTO_SAVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Battery Saver on or off, everywhere: quick setting, Battery page, helper
pub fn set_saver(ui: &AppWindow, on: bool) {
    let Some(st) = shared() else { return };
    let Ok(mut s) = st.try_borrow_mut() else { return };
    if let Some(t) = s.toggles.iter_mut().find(|t| t.id == "eco") {
        if t.on == on {
            return;
        }
        t.on = on;
    }
    if s.live {
        let arg = if on { "on" } else { "off" };
        std::thread::spawn(move || {
            sys::helper(&["saver", arg]);
            let _ = slint::invoke_from_event_loop(|| {
                if let Some(ui) = ui_handle() {
                    refresh_hw_now(&ui);
                    crate::ctl_settings::refresh(&ui);
                }
            });
        });
    }
    push_toggles(ui, &s);
    drop(s);
    let g = ui.global::<Sys>();
    g.set_eco_on(on);
    // the System page says it at once, with this phone's numbers
    if on {
        let (n, total, _) = crate::system::saver_plan();
        g.set_cores(format!("{n} of {total} on, Battery Saver").into());
    }
    crate::ctl_settings::refresh(ui);
}

fn clock_texts(ui: &AppWindow, c: &crate::system::ClockInfo) {
    let s = ui.global::<Sys>();
    let saver = s.get_eco_on();
    let mhz = |m: i32| if m >= 1000 { format!("{:.2} GHz", m as f32 / 1000.0) } else { format!("{m} MHz") };
    s.set_cores(if saver {
        format!("{} of {} on, Battery Saver", c.cores_online, c.cores_total)
    } else {
        format!("{} of {} on", c.cores_online, c.cores_total)
    }.into());
    s.set_cpu_clock(if c.cpu_max_mhz > 0 { format!("{} now, top {}", mhz(c.cpu_mhz), mhz(c.cpu_max_mhz)) } else { "Not reported".into() }.into());
    s.set_gpu_clock(match (c.gpu_mhz, c.gpu_max_mhz) {
        (Some(cur), Some(max)) => format!("{} now, top {}", mhz(cur), mhz(max)),
        (Some(cur), None) => format!("{} now", mhz(cur)),
        _ => "Not reported by the driver".into(),
    }.into());
    s.set_swap_used(c.swap_used_mb);
    s.set_swap_total(c.swap_total_mb);
}

/// Clocks, cores and memory read again right now (after the speed, Battery
/// Saver or RAM boost changed), and the cached readings follow: the next
/// poll no longer puts the old numbers back
pub fn refresh_hw_now(ui: &AppWindow) {
    let c = sys::clock_info();
    if let Some(h) = HW.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        h.clocks = c.clone();
        h.mem = sys::memory();
    }
    clock_texts(ui, &c);
    let (u, t) = sys::memory();
    ui.global::<Sys>().set_mem_used(u);
    ui.global::<Sys>().set_mem_total(t);
}

/// Battery page numbers, System page clocks, automatic Battery Saver
fn push_power(ui: &AppWindow, hw: &Hw) {
    let s = ui.global::<Sys>();
    let p = &hw.power;
    let level = hw.battery.map(|b| b.0).unwrap_or(-1);
    let ch = hw.battery.map(|b| b.1).unwrap_or(false);
    let time = match (p.mah, p.ma) {
        (Some(mah), Some(ma)) if ch && ma < -30.0 => {
            let left = (p.capacity_mah - mah).max(0.0);
            if level >= 100 { "Charged".to_string() } else { format!("Full in about {}", dur_text(left / -ma * 1.1)) }
        }
        (Some(mah), Some(ma)) if !ch && ma > 10.0 => format!("About {} left", dur_text(mah / ma)),
        _ if ch && level >= 100 => "Charged".to_string(),
        _ if level >= 0 => "Estimating, it takes a few minutes".to_string(),
        _ => String::new(),
    };
    s.set_bat_time(time.into());
    s.set_bat_current(match p.ma {
        Some(ma) if ma < -5.0 => format!("Charging at {:.0} mA", -ma),
        Some(ma) => format!("Using {:.0} mA", ma.max(0.0)),
        None => String::new(),
    }.into());
    s.set_bat_health(match p.health {
        Some(h) => format!("{h}%"),
        None => "Not reported by this battery".to_string(),
    }.into());
    s.set_bat_cycles(match p.cycles {
        Some(c) if p.cycles_counted => format!("{c:.1} since Cheip OS was installed"),
        Some(c) => format!("{c:.0}"),
        None => String::new(),
    }.into());
    clock_texts(ui, &hw.clocks);
    let saver = s.get_eco_on();
    // the System page shows the clocks live; the Battery page its app list
    match ui.global::<Settings>().get_page().as_str() {
        "system" => crate::ctl_settings::refresh(ui),
        "battery" => {
            push_standby(ui);
            crate::ctl_battery::push(ui);
        }
        _ => {}
    }
    // automatic Battery Saver
    let auto = s.get_saver_auto();
    if level >= 0 {
        if !ch && auto > 0 && level <= auto && !saver && !AUTO_SAVER.with(|a| a.get()) {
            AUTO_SAVER.with(|a| a.set(true));
            set_saver(ui, true);
            toast(ui, &format!("Battery Saver on: battery at {level}%"));
        } else if ch && AUTO_SAVER.with(|a| a.replace(false)) && saver {
            set_saver(ui, false);
            toast(ui, "Charging: Battery Saver off");
        }
    }
}

/// Right after a change (RAM boost): swap read now, not at the next reading
pub fn refresh_hw(ui: &AppWindow) {
    let (zu, zt, fu, ft) = crate::system::swap_parts();
    let s = ui.global::<Sys>();
    s.set_swap_total((zt + ft) as i32);
    s.set_swap_used((zu + fu) as i32);
}

fn push_hw(ui: &AppWindow) {
    let Some(mut hw) = hw_snapshot() else { return };
    let s = ui.global::<Sys>();
    // The fast cable watcher wins over the slower battery reading
    if let (Some(b), Some(fast)) = (hw.battery.as_mut(), plugged_now()) {
        b.1 = fast;
    }
    if let Some((_, ch)) = hw.battery {
        plug_changed(ui, ch);
    }
    if let Some((level, ch)) = hw.battery.filter(|b| b.0 >= 0) {
        let warn = s.get_low_warn().clamp(5, 50);
        if ch || level > warn + 5 {
            LOW_WARNED.with(|w| w.set(false));
            // The "Battery low" card goes away once charging (it kept showing
            // the old 5% in the shade and on the lock screen)
            if let Some(st) = shared() {
                if let Ok(mut st) = st.try_borrow_mut() {
                    let n = st.notifs.len();
                    st.notifs.retain(|x| x.app.as_str() != "Battery low");
                    if st.notifs.len() != n {
                        push_notifs(ui, &st);
                    }
                }
            }
        } else if level <= warn && !LOW_WARNED.with(|w| w.replace(true)) {
            if let Some(st) = shared() {
                if let Ok(mut st) = st.try_borrow_mut() {
                    let snd = if s.get_snd_lowbat() { crate::feedback::Sound::LowBattery } else { crate::feedback::Sound::Notification };
                    post(ui, &mut st, "settings", "Battery low", &format!("{level}% left. Connect the charger."), snd);
                }
            }
        }
    }
    match hw.battery {
        Some((b, ch)) if b >= 0 => {
            s.set_has_battery(true);
            s.set_battery(b);
            s.set_charging(ch);
        }
        // Charger known, level unknown (no voltage reading yet)
        Some((_, ch)) => {
            s.set_has_battery(false);
            s.set_charging(ch);
        }
        None => s.set_has_battery(false),
    }
    s.set_has_wifi(hw.has_wifi);
    s.set_bt_connected(hw.bt_connected);
    // bars from the modem's signal (0..100) and its access technology
    if let Some(m) = hw.modem.as_ref().filter(|m| m.present) {
        s.set_cell_bars(((m.signal.clamp(0, 100) + 12) / 25).min(4));
        let t = m.tech.to_lowercase();
        s.set_cell_tech(
            if t.contains("lte") || t.contains("5g") { "4G" }
            else if t.contains("hspa") || t.contains("umts") || t.contains("evdo") { "3G" }
            else if t.contains("edge") || t.contains("gprs") || t.contains("gsm") { "2G" }
            else { "" }
            .into(),
        );
    } else {
        s.set_cell_bars(0);
        s.set_cell_tech("".into());
    }
    s.set_wifi_connected(hw.has_wifi && hw.wifi_connected);
    s.set_wifi_level(hw.wifi_level);
    // wlan0 shows up after the shell starts (firmware loads late): the Wi-Fi
    // toggle was read as off at start and the status icon stayed hidden
    // even when connected. A connected radio is an enabled radio
    if hw.has_wifi && hw.wifi_connected && !s.get_wifi_on() {
        if let Some(st) = shared() {
            if let Ok(mut st) = st.try_borrow_mut() {
                if let Some(t) = st.toggles.iter_mut().find(|t| t.id == "wifi") {
                    t.on = true;
                }
                push_toggles(ui, &st);
            }
        }
    }
    s.set_disk_used(hw.disk.0.clone().into());
    s.set_disk_frac(hw.disk.1);
    push_power(ui, &hw);
    // no bars without a SIM (nor before the modem is up)
    let sim_in = hw.modem.as_ref().map(|m| m.present && m.failed != "sim-missing").unwrap_or(false);
    s.set_has_cell(hw.has_cell && sim_in);
    s.set_diag(hw.diag.clone().into());
    let mut lines: Vec<SharedString> = hw.diag.split(" | ").map(|l| l.into()).collect();
    if let Ok(k) = std::fs::read_to_string("/var/log/cheip-smp.txt") {
        if !k.trim().is_empty() {
            lines.push(format!("kernel: {}", k.trim()).into());
        }
    }
    if let Ok(f) = std::fs::read_to_string("/var/log/cheip-firmware.txt") {
        for l in f.lines().filter(|l| !l.trim().is_empty()).take(30) {
            lines.push(format!("wifi: {l}").into());
        }
    }
    if let Ok(g) = std::fs::read_to_string("/var/log/cheip-grow.txt") {
        if let Some(l) = g.lines().last() {
            lines.push(format!("storage grow: {l}").into());
        }
    }
    s.set_mem_used(hw.mem.0);
    s.set_mem_total(hw.mem.1);
    crate::ctl_mem::pressure(hw.mem.0, hw.mem.1);
    #[cfg(feature = "native")]
    crate::ctl_wl::gpu_pressure();
    // the helper's screen flag must match the screen: an "off" that finished
    // after a quick "on" left it set with the screen on, and Wi-Fi power save
    // (and the screen-off CPU cap) stayed on: pages stopped loading (05/12)
    {
        let off = ui.global::<Shell>().get_screen_off();
        let flag = std::path::Path::new("/run/cheip-screen-off").exists();
        if off != flag {
            std::thread::spawn(move || {
                sys::helper(&["ui", if off { "off" } else { "on" }]);
            });
        }
    }
    // On the CPU renderer after quick restarts: with the screen off and
    // nothing playing, one try per boot to come back on the GPU (the user
    // sees nothing, the next unlock is at 60 fps again)
    #[cfg(feature = "native")]
    if ui.global::<Shell>().get_screen_off()
        && std::env::var_os("CHEIP_FORCE_SW").is_some()
        && !ui.global::<Audio>().get_active()
        && !ui.global::<Phone>().get_in_call()
    {
        let run = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
        let tried = run.join("gpu-ui-retried");
        if !tried.exists() {
            let _ = std::fs::write(&tried, "1");
            eprintln!("renderer: back to the GPU while the screen is off");
            if let Some(st) = shared() {
                if let Ok(st) = st.try_borrow() {
                    st.store.save();
                }
            }
            planned_restart();
        }
    }
    s.set_mem_android(hw.mem_android);
    {
        // swap counted with the RAM on the recent apps bar and the widgets
        let (zu, zt, fu, ft) = crate::system::swap_parts();
        s.set_swap_total((zt + ft) as i32);
        s.set_swap_used((zu + fu) as i32);
    }
    s.set_android_running(hw.android.0);
    // the Android quick setting follows Android itself
    if let Some(st) = shared() {
        if let Ok(mut st) = st.try_borrow_mut() {
            let on = hw.android.0;
            if let Some(t) = st.toggles.iter_mut().find(|t| t.id == "android") {
                if t.on != on {
                    t.on = on;
                    push_toggles(ui, &st);
                }
            }
        }
    }
    s.set_android_ready(android_ready());
    match ANDROID_PHASE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some((phase, p, text)) => {
            s.set_android_phase(phase.into());
            s.set_android_progress(p);
            s.set_android_state(text.into());
        }
        None => {
            let st = &hw.android.1;
            let phase = if !android_ready() {
                if st.starts_with("Downloading") { "download" } else if st.starts_with("Setting") { "setup" } else if st.contains("failed") { "failed" } else { "none" }
            } else if hw.android.0 {
                "running"
            } else {
                "suspended"
            };
            s.set_android_phase(phase.into());
            s.set_android_progress(-1.0);
            s.set_android_state(st.replace("Downloading Android: ", "").into());
        }
    }
}

/// The quick settings tiles in the order chosen (pref "qs_tiles", ids
/// separated by commas); all of them, in the built-in order, until edited
pub fn qs_order(st: &State) -> Vec<String> {
    let all: Vec<&str> = st.toggles.iter().map(|t| t.id).collect();
    match st.store.data.prefs.get("qs_tiles") {
        Some(v) => v.split(',').filter(|x| all.contains(x)).map(String::from).collect(),
        None => all.iter().map(|x| x.to_string()).collect(),
    }
}

fn set_qs_order(st: &mut State, v: &[String]) {
    st.store.data.prefs.insert("qs_tiles".into(), v.join(","));
    st.store.save();
}

pub fn push_toggles(ui: &AppWindow, st: &State) {
    let item = |t: &Toggle| {
        // Night Light follows its Settings switch
        let pref = |k: &str| st.store.data.prefs.get(k).map(|v| v == "1").unwrap_or(false);
        let on = match t.id {
            "night" => pref("nightlight"),
            "rot" => pref("autorotate"),
            "abright" => pref("autobright"),
            "detox" => ui.global::<crate::DetoxG>().get_active(),
            _ => t.on,
        };
        ToggleItem { id: t.id.into(), label: crate::i18n::tr(t.label).into(), glyph: glyph(ui, t.id), on }
    };
    let order = qs_order(st);
    let v: Vec<ToggleItem> = order.iter().filter_map(|id| st.toggles.iter().find(|t| t.id == id)).map(item).collect();
    let hidden: Vec<ToggleItem> = st.toggles.iter().filter(|t| !order.iter().any(|o| o == t.id)).map(item).collect();
    let s = ui.global::<Sys>();
    s.set_toggles(model(v));
    s.set_toggles_hidden(model(hidden));
    s.set_wifi_on(st.toggle_on("wifi"));
    s.set_data_on(st.toggle_on("dati"));
    s.set_bt_on(st.toggle_on("bt"));
    s.set_dnd_on(st.toggle_on("dnd"));
    s.set_eco_on(st.toggle_on("eco"));
    s.set_saver_words(crate::system::saver_words().into());
    s.set_torch_on(st.toggle_on("torcia"));
}

fn badge_for(st: &State, id: &str) -> i32 {
    match id {
        "messages" => st.store.threads().iter().map(|t| t.2 as i32).sum(),
        "phone" => st.missed,
        _ => 0,
    }
}

/// The home's own icons for these app ids, in this order (the share menu)
pub fn entries_for(ui: &AppWindow, ids: &[String]) -> Vec<AppEntry> {
    let cat = catalog();
    let Some(st) = shared() else { return Vec::new() };
    let Ok(s) = st.try_borrow() else { return Vec::new() };
    ids.iter()
        .filter_map(|i| cat.iter().find(|(c, ..)| c == i))
        .map(|(id, name, android, icon)| entry(ui, &s, id, name, *android, icon.clone()))
        .collect()
}

fn entry(ui: &AppWindow, st: &State, id: &str, name: &str, android: bool, icon: Option<PathBuf>) -> AppEntry {
    if id.starts_with("folder.") {
        let cat = catalog();
        let f = live_folders(st, &cat).into_iter().find(|f| f.id == id).unwrap_or_default();
        let kids: Vec<MiniIcon> = f
            .apps
            .iter()
            .take(4)
            .filter_map(|a| cat.iter().find(|(c, _, _, _)| c == a))
            .map(|(a, _, an, icon)| {
                let pic = icon.as_deref().and_then(|p| Image::load_from_path(p).ok());
                MiniIcon {
                    glyph: if *an { SharedString::new() } else { glyph(ui, a) },
                    has_picture: pic.is_some(),
                    picture: pic.unwrap_or_default(),
                    tone: crate::style::app_tone(a).0,
                    tone_on: crate::style::app_tone(a).1,
                }
            })
            .collect();
        return AppEntry {
            id: id.into(),
            name: name.into(),
            initial: initial(name),
            badge: f.apps.iter().map(|a| badge_for(st, a)).sum(),
            running: f.apps.iter().any(|a| st.recents.iter().any(|r| &r.id == a)),
            folder: true,
            kids: model(kids),
            ..Default::default()
        };
    }
    let picture = icon.as_deref().and_then(|p| Image::load_from_path(p).ok());
    // system apps in the current language (Android, Linux and web apps keep their own name)
    let shown = if SYSTEM_APPS.iter().any(|(a, _, _)| *a == id) { crate::i18n::tr(name) } else { name.to_string() };
    let name = shown.as_str();
    AppEntry {
        folder: false,
        kids: Default::default(),
        id: id.into(),
        name: name.into(),
        initial: initial(name),
        android,
        glyph: if android { SharedString::new() } else { glyph(ui, id) },
        has_picture: picture.is_some(),
        picture: picture.unwrap_or_default(),
        badge: badge_for(st, id),
        tone: crate::style::app_tone(id).0,
        tone_on: crate::style::app_tone(id).1,
        removable: android || id.starts_with("linux.") || id.starts_with("web:") || (SYSTEM_APPS.iter().any(|(a, _, _)| *a == id) && !FIXED_APPS.contains(&id)),
        running: st.recents.iter().any(|r| r.id == id),
    }
}

thread_local! {
    static DEMO_ANDROID: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Aggiunge un'app Android finta (installatore APK nella demo)
pub fn add_demo_android(id: &str, name: &str) {
    DEMO_ANDROID.with(|d| {
        let mut d = d.borrow_mut();
        if !d.iter().any(|(i, _)| i == id) {
            d.push((id.to_string(), name.to_string()));
        }
    });
}

/// App Android finte per demo e screenshot
pub fn set_demo_android(v: Vec<(String, String)>) {
    DEMO_ANDROID.with(|d| *d.borrow_mut() = v);
}

/// Tutte le app: (id, nome, android, icona)
pub fn catalog() -> Vec<(String, String, bool, Option<PathBuf>)> {
    let mut v: Vec<_> = SYSTEM_APPS
        .iter()
        .filter(|(id, _, _)| !removed(id))
        .map(|(id, n, _)| (id.to_string(), n.to_string(), false, None))
        .collect();
    DEMO_ANDROID.with(|d| {
        for (id, n) in d.borrow().iter() {
            v.push((id.clone(), n.clone(), true, None));
        }
    });
    for (pkg, name, icon) in sys::android_apps() {
        v.push((pkg, name, true, icon));
    }
    for (id, name, icon) in crate::linux_apps::installed_apps() {
        v.push((id, name, false, icon));
    }
    // websites added to the home from the browser
    for (id, name, _, icon) in crate::ctl_browser::shortcuts() {
        v.push((id, name, false, icon));
    }
    v
}

/// App della griglia nell'ordine scelto dall'utente (le nuove in coda), senza quelle del dock
/// Folders that still hold two apps or more (fewer: the app goes back on the home)
fn live_folders(st: &State, cat: &[(String, String, bool, Option<PathBuf>)]) -> Vec<crate::store::Folder> {
    st.store
        .data
        .folders
        .iter()
        .map(|f| {
            let mut f = f.clone();
            f.apps.retain(|a| cat.iter().any(|(c, _, _, _)| c == a) && !st.store.data.dock.contains(a));
            f
        })
        .filter(|f| f.apps.len() >= 2)
        .collect()
}

/// A name for a new folder from what is in it
fn folder_name(a: &str, b: &str) -> String {
    let game = |x: &str| matches!(x, "2048" | "tower") || x.starts_with("linux.gnome-chess") || x.starts_with("linux.gnome-mines") || x.starts_with("linux.gnome-sudoku");
    let media = |x: &str| matches!(x, "music" | "radio" | "camera" | "files");
    let tools = |x: &str| matches!(x, "calculator" | "clock" | "calendar" | "notes" | "weather" | "settings" | "store");
    let android = |x: &str| x.contains('.') && !x.starts_with("linux.") && !x.starts_with("folder.");
    if game(a) && game(b) {
        "Games".into()
    } else if media(a) && media(b) {
        "Media".into()
    } else if tools(a) && tools(b) {
        "Tools".into()
    } else if a.starts_with("linux.") && b.starts_with("linux.") {
        "Linux".into()
    } else if android(a) && android(b) {
        "Android".into()
    } else {
        "Folder".into()
    }
}

pub fn grid_apps(st: &State) -> Vec<(String, String, bool, Option<PathBuf>)> {
    let cat = catalog();
    let folders = live_folders(st, &cat);
    let mut all: Vec<_> = cat
        .into_iter()
        .filter(|(id, _, _, _)| !st.store.data.dock.contains(id) && !folders.iter().any(|f| f.apps.contains(id)))
        .collect();
    for f in &folders {
        all.push((f.id.clone(), f.name.clone(), false, None));
    }
    let order = &st.store.data.app_order;
    all.sort_by_key(|(id, _, _, _)| order.iter().position(|o| o == id).unwrap_or(usize::MAX));
    all
}

pub fn push_apps(ui: &AppWindow, st: &State) {
    let q = st.search.to_lowercase();
    let grid: Vec<AppEntry> = if q.is_empty() {
        grid_apps(st).into_iter().map(|(id, n, a, icon)| entry(ui, st, &id, &n, a, icon)).collect()
    } else {
        catalog().into_iter().filter(|(_, n, _, _)| n.to_lowercase().contains(&q)).map(|(id, n, a, icon)| entry(ui, st, &id, &n, a, icon)).collect()
    };
    let cat = catalog();
    let dock = st
        .store
        .data
        .dock
        .iter()
        .filter_map(|id| cat.iter().find(|(c, _, _, _)| c == id))
        .map(|(id, n, a, icon)| entry(ui, st, id, n, *a, icon.clone()))
        .collect::<Vec<_>>();
    let g = ui.global::<Shell>();
    g.set_dock_full(dock.len() >= crate::store::DOCK_MAX);
    g.set_apps(model(grid));
    g.set_dock(model(dock));
}

fn remove_demo_android(id: &str) {
    DEMO_ANDROID.with(|d| d.borrow_mut().retain(|(x, _)| x != id));
}

thread_local! {
    /// Last picture of each recent app, for the switcher
    static SHOTS: RefCell<std::collections::HashMap<String, slint::Image>> = RefCell::new(Default::default());
}

/// Picture of the app on screen at one third of the window dimensions.
fn capture_app(ui: &AppWindow) {
    let g = ui.global::<Shell>();
    if !g.get_app_open() {
        return;
    }
    let id = g.get_app_id().to_string();
    let size = ui.window().size();
    if size.width < 3 || size.height < 3 {
        return;
    }
    ui.global::<Shell>().set_capturing(true);
    #[cfg(feature = "device")]
    i_slint_backend_linuxkms::trace_frame_phase("snapshot_begin");
    #[cfg(feature = "device")]
    let small = i_slint_backend_linuxkms::snapshot_at_size(
        ui.window(),
        slint::PhysicalSize::new(size.width / 3, size.height / 3),
    ).and_then(Result::ok);
    #[cfg(not(feature = "device"))]
    let small = None;
    let is_thumbnail = small.is_some();
    let buf = small.map(Ok).unwrap_or_else(|| ui.window().take_snapshot());
    #[cfg(feature = "device")]
    i_slint_backend_linuxkms::trace_frame_phase("snapshot_read_end");
    ui.global::<Shell>().set_capturing(false);
    let buf = match buf {
        Ok(b) => b,
        Err(e) => {
            // logged once: the recent card shows the icon
            thread_local! { static TOLD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
            if !TOLD.with(|t| t.replace(true)) {
                eprintln!("recents: no app picture ({e})");
            }
            return;
        }
    };
    let out = if is_thumbnail {
        let mut buf = buf;
        for pixel in buf.make_mut_slice() {
            pixel.a = 255;
        }
        buf
    } else {
        let Some(out) = resize_app_snapshot(&buf) else { return };
        out
    };
    let (tw, th) = (out.width() as usize, out.height() as usize);
    #[cfg(feature = "device")]
    i_slint_backend_linuxkms::trace_frame_phase("snapshot_resize_end");
    // a black read back (the GPU gave nothing, or an outside app drawn by
    // the compositor): no picture, the card shows the app's icon instead
    let lit = out.as_slice().iter().step_by(7).filter(|p| p.r as u16 + p.g as u16 + p.b as u16 > 30).count();
    // the last picture, for diagnosis over the cable (small PPM in /tmp),
    // written on its own thread: a file write here stalled the start of
    // the closing gesture
    {
        let rgb: Vec<u8> = out.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        crate::bg(move || {
            let mut f = format!("P6\n{tw} {th}\n255\n").into_bytes();
            f.extend_from_slice(&rgb);
            let _ = std::fs::write("/tmp/cheip-shot.ppm", f);
        });
        thread_local! { static SHOT_LOGS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
        if SHOT_LOGS.with(|c| { let n = c.get(); c.set(n + 1); n < 5 }) {
            eprintln!("recents: picture of {id} {tw}x{th}, thumbnail readback={is_thumbnail}, lit {}%", lit * 7 * 100 / (tw * th).max(1));
        }
    }
    if lit * 7 < tw * th / 50 {
        SHOTS.with(|m| m.borrow_mut().remove(&id));
        g.set_has_app_shot(false);
        return;
    }
    let img = slint::Image::from_rgba8(out);
    g.set_app_shot(img.clone());
    g.set_has_app_shot(true);
    SHOTS.with(|m| m.borrow_mut().insert(id, img));
}

fn resize_app_snapshot(buf: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    if w < 3 || h < 3 {
        return None;
    }
    let (tw, th) = (w / 3, h / 3);
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(tw as u32, th as u32);
    // Average the same 2x2 samples in each 3x3 cell, including when the
    // physical window width or height isn't divisible by three.
    let avg = |a: u8, b: u8, c: u8, d: u8| ((a as u16 + b as u16 + c as u16 + d as u16) / 4) as u8;
    for (rows, dst) in buf.as_slice().chunks_exact(w * 3).zip(out.make_mut_slice().chunks_exact_mut(tw)) {
        let (top, rest) = rows.split_at(w);
        for ((ab, cd), pixel) in top.chunks_exact(3).zip(rest[..w].chunks_exact(3)).zip(dst) {
            *pixel = slint::Rgba8Pixel {
                r: avg(ab[0].r, ab[1].r, cd[0].r, cd[1].r),
                g: avg(ab[0].g, ab[1].g, cd[0].g, cd[1].g),
                b: avg(ab[0].b, ab[1].b, cd[0].b, cd[1].b),
                a: 255,
            };
        }
    }
    Some(out)
}

pub fn push_recents(ui: &AppWindow, st: &State) {
    let v = st
        .recents
        .iter()
        .enumerate()
        .map(|(i, r)| RecentItem {
            id: r.id.clone().into(),
            name: r.name.clone().into(),
            glyph: glyph(ui, &r.id),
            mem: crate::ctl_mem::app_mem(&r.id, r.android, st.live),
            state: (if i == 0 { "last opened" } else if r.android { "Android, paused" } else { "paused" }).into(),
            android: r.android,
            shot: SHOTS.with(|m| m.borrow().get(&r.id).cloned()).unwrap_or_default(),
            has_shot: SHOTS.with(|m| m.borrow().contains_key(&r.id)),
        })
        .collect();
    ui.global::<Shell>().set_recents(model(v));
}

pub fn push_notifs(ui: &AppWindow, st: &State) {
    let s = ui.global::<Sys>();
    s.set_notifications(model(st.notifs.clone()));
    // one icon per app, newest first; work in progress (downloads) left out
    let mut apps: Vec<(String, SharedString)> = Vec::new();
    let mut latest: Vec<NotifItem> = Vec::new();
    let detox = crate::ctl_detox::active(ui);
    for n in &st.notifs {
        if n.progress >= 0.0 || apps.iter().any(|(a, _)| a == n.app_id.as_str()) {
            continue;
        }
        // Detox: only the apps that may still reach you show an icon
        if detox && !crate::ctl_detox::allowed(n.app_id.as_str()) {
            continue;
        }
        apps.push((n.app_id.to_string(), n.glyph.clone()));
        latest.push(n.clone());
    }
    s.set_notif_latest(model(latest));
    s.set_notif_apps(model(apps.iter().map(|(a, _)| SharedString::from(a.as_str())).collect()));
    s.set_notif_icons(model(apps.into_iter().map(|(_, g)| g).collect()));
}

fn push_calendar(ui: &AppWindow, st: &State) {
    let (y, m) = (st.cal_year, st.cal_month);
    let first = cal::first_column(y, m);
    let days = cal::days_in_month(y, m);
    let sel = st.cal_sel.min(days);
    let cells = (1..=days)
        .map(|d| {
            let slot = first + d - 1;
            DayCell {
                n: d as i32,
                col: (slot % 7) as i32,
                row: (slot / 7) as i32,
                in_month: true,
                today: NaiveDate::from_ymd_opt(y, m, d) == Some(st.today),
                selected: d == sel,
                has_events: st.store.has_events(&cal::iso(y, m, d)),
            }
        })
        .collect();
    let c = ui.global::<Cal>();
    // "November" this year, "Jan 2027" another year (always fits)
    // the month as a heading: capital first letter in every language
    let mname: String = { let n = crate::i18n::tr(cal::MONTHS[(m - 1) as usize]); let mut c = n.chars(); c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default() };
    let label = if y == st.today.year() { mname } else { format!("{} {}", mname.chars().take(3).collect::<String>(), y) };
    c.set_month_label(label.into());
    c.set_cells(model(cells));
    if let Some(date) = NaiveDate::from_ymd_opt(y, m, sel) {
        c.set_selected_label(cal::long_label(date).into());
    }
    let item = |e: crate::store::Event, with_day: bool| {
        let d = NaiveDate::parse_from_str(&e.date, "%Y-%m-%d").ok();
        let start = d.and_then(|d| d.and_hms_opt(0, 0, 0)).map(|t| t + chrono::Duration::minutes(time_minutes(&e.time)));
        let tm = time_minutes(&e.time);
        EventItem {
            id: e.id as i32,
            h: (tm / 60) as i32,
            m: (tm % 60) as i32,
            time: e.time.into(),
            title: e.title.into(),
            remind: REMIND_MINUTES.iter().position(|m| *m == e.remind).unwrap_or(0) as i32,
            remind_label: remind_label(e.remind).into(),
            day: if with_day {
                d.map(|d| if d == st.today { "Today".to_string() } else if d == st.today.succ_opt().unwrap_or(d) { "Tomorrow".to_string() } else { cal::short_label(d) }).unwrap_or_default()
            } else {
                String::new()
            }
            .into(),
            past: start.map(|t| t < Local::now().naive_local()).unwrap_or(false),
        }
    };
    let events = st.store.events_on(&cal::iso(y, m, sel)).into_iter().map(|e| item(e, false)).collect();
    c.set_events(model(events));
    let upcoming = st.store.upcoming(&st.today.format("%Y-%m-%d").to_string(), 4).into_iter().map(|e| item(e, true)).collect();
    c.set_upcoming(model(upcoming));
    c.set_on_today(y == st.today.year() && m == st.today.month() && sel == st.today.day());
    let def = st.store.data.prefs.get("cal_remind").and_then(|v| v.parse().ok()).unwrap_or(1);
    c.set_default_remind(def);
}

/// Reminder choices, in minutes (0: none)
pub const REMIND_MINUTES: [i32; 4] = [0, 30, 60, 120];

fn remind_label(m: i32) -> String {
    match m {
        0 => "No reminder".into(),
        m if m < 60 => format!("{m} min before"),
        60 => "1 hour before".into(),
        m => format!("{} hours before", m / 60),
    }
}

fn time_minutes(t: &str) -> i64 {
    let (h, m) = t.split_once(':').unwrap_or(("0", "0"));
    h.parse::<i64>().unwrap_or(0) * 60 + m.parse::<i64>().unwrap_or(0)
}

/// The next calendar reminder still to be shown (Unix seconds)
pub fn next_reminder(events: &[crate::store::Event]) -> Option<i64> {
    let now = Local::now().naive_local();
    events
        .iter()
        .filter(|e| e.remind > 0 && !e.reminded)
        .filter_map(|e| {
            let day = NaiveDate::parse_from_str(&e.date, "%Y-%m-%d").ok()?;
            let start = day.and_hms_opt(0, 0, 0)? + chrono::Duration::minutes(time_minutes(&e.time));
            // started already: calendar_reminders drops it without ringing
            (now < start + chrono::Duration::minutes(1)).then(|| start - chrono::Duration::minutes(e.remind as i64))
        })
        .filter_map(crate::ctl_clock::unix_secs)
        .min()
}

/// Every minute: events whose reminder time came (and not started yet more
/// than a minute ago) ring once, like Google Calendar
fn calendar_reminders(ui: &AppWindow) {
    let Some(st) = shared() else { return };
    let Ok(mut s) = st.try_borrow_mut() else { return };
    let now = Local::now().naive_local();
    let mut due = Vec::new();
    for e in s.store.data.events.iter_mut() {
        if e.remind <= 0 || e.reminded {
            continue;
        }
        let Some(start) = NaiveDate::parse_from_str(&e.date, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)).map(|t| t + chrono::Duration::minutes(time_minutes(&e.time))) else { continue };
        let at = start - chrono::Duration::minutes(e.remind as i64);
        if now >= at && now < start + chrono::Duration::minutes(1) {
            e.reminded = true;
            let left = (start - now).num_minutes().max(0);
            let when = if left == 0 { "Now".to_string() } else if left < 60 { format!("In {left} min") } else if left % 60 == 0 { format!("In {} h", left / 60) } else { format!("In {} h {} min", left / 60, left % 60) };
            due.push((e.title.clone(), format!("{when}, at {}", e.time)));
        } else if now >= start + chrono::Duration::minutes(1) && now < start + chrono::Duration::hours(24) {
            // the phone was off at reminder time: never ring late
            e.reminded = true;
        }
    }
    if due.is_empty() {
        return;
    }
    s.store.save();
    for (title, text) in due {
        post(ui, &mut s, "calendar", &title, &text, crate::feedback::Sound::Notification);
    }
}

/// The Notes app's "Sort notes by" changed: the list again, in the new order
pub fn notes_resort(ui: &AppWindow) {
    if let Some(st) = shared() {
        if let Ok(s) = st.try_borrow() {
            push_notes(ui, &s);
        }
    }
}

fn push_notes(ui: &AppWindow, st: &State) {
    let mut list = st.store.sorted_notes(st.note_filter == 1);
    // by title when chosen in the app's settings; pinned notes stay first
    if st.store.data.prefs.get("notes_sort").map(|v| v == "1").unwrap_or(false) {
        list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
    }
    let rows = list.len().div_ceil(2) as i32;
    let v = list
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            // checklist preview: open items first, then the done ones
            let mut rows: Vec<CheckRow> = note_rows(&n, false);
            rows.extend(note_rows(&n, true));
            let more = rows.len().saturating_sub(3) as i32;
            rows.truncate(3);
            // the body stands in for the items on the home widget
            let body = if n.checklist { n.items.iter().filter(|c| !c.done).map(|c| c.text.as_str()).collect::<Vec<_>>().join(", ") } else { n.body.clone() };
            NoteItem {
                id: n.id,
                title: n.title.into(),
                body: body.into(),
                pinned: n.pinned,
                col: (i % 2) as i32,
                row: (i / 2) as i32,
                checklist: n.checklist,
                preview: model(rows),
                more,
            }
        })
        .collect();
    let g = ui.global::<Notes>();
    g.set_notes(model(v));
    g.set_rows(rows);
    g.set_filter(st.note_filter);
}

/// The items of a checklist, to do (done = false) or done, in their order
fn note_rows(n: &crate::store::Note, done: bool) -> Vec<CheckRow> {
    n.items
        .iter()
        .enumerate()
        .filter(|(_, c)| c.done == done)
        .map(|(i, c)| CheckRow { idx: i as i32, text: c.text.clone().into(), done: c.done })
        .collect()
}

/// The note open in the editor, for the checklist view
fn push_open_note(ui: &AppWindow, st: &State, id: i32) {
    let g = ui.global::<Notes>();
    match st.store.note(id) {
        Some(n) => {
            g.set_cur_checklist(n.checklist);
            g.set_cur_title(n.title.clone().into());
            g.set_cur_todo(model(note_rows(n, false)));
            g.set_cur_done(model(note_rows(n, true)));
        }
        None => {
            g.set_cur_checklist(false);
            g.set_cur_title("".into());
            g.set_cur_todo(model(vec![]));
            g.set_cur_done(model(vec![]));
        }
    }
}

/// Home widgets in order. Before 0.6.0 there were three switches (memory,
/// battery, storage): the ones that were on become the first list
pub const WIDGET_KINDS: [&str; 8] = ["ram", "bat", "disk", "weather", "music", "calendar", "alarm", "notes"];

pub fn widgets_of(st: &State) -> Vec<String> {
    if let Some(v) = st.store.data.prefs.get("widgets") {
        return v.split(',').filter(|k| WIDGET_KINDS.contains(k)).map(String::from).take(4).collect();
    }
    let on = |k: &str, def: bool| st.store.data.prefs.get(&format!("p_w_{k}")).map(|v| v != "0").unwrap_or(def);
    let mut v: Vec<String> = Vec::new();
    for (k, def) in [("ram", true), ("bat", true), ("disk", false)] {
        if on(k, def) {
            v.push(k.to_string());
        }
    }
    if on("weather", false) {
        v.insert(0, "weather".into());
    }
    v.truncate(4);
    v
}

pub fn push_widgets(ui: &AppWindow, st: &State) {
    let v: Vec<SharedString> = widgets_of(st).into_iter().map(Into::into).collect();
    ui.global::<Shell>().set_widgets(model(v));
}

fn save_widgets(st: &mut State, v: &[String]) {
    st.store.data.prefs.insert("widgets".into(), v.join(","));
    st.store.save();
}

/// Night Light now: on by hand or on its schedule, with its strength
pub fn update_night(ui: &AppWindow) {
    let Some(st) = shared() else { return };
    let Ok(st) = st.try_borrow() else { return };
    let p = &st.store.data.prefs;
    let manual = p.get("nightlight").map(|v| v == "1").unwrap_or(false);
    let sched = p.get("nightsched").cloned().unwrap_or_else(|| "Off".into());
    let level: f32 = p.get("nightlevel").and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let now = Local::now();
    let mins = now.hour() as i32 * 60 + now.minute() as i32;
    let sun = crate::ctl_weather::current_latlon()
        .and_then(|(la, lo)| crate::night::sun_times(la, lo, now.ordinal(), now.offset().local_minus_utc() / 60));
    let on = crate::night::active(manual, &sched, mins, sun);
    // a light warm veil: 0.08..0.35 was far too yellow even at the minimum
    ui.global::<Sys>().set_night_alpha(if on { 0.025 + 0.125 * level.clamp(0.0, 1.0) } else { 0.0 });
}

pub fn push_all(ui: &AppWindow, st: &State) {
    push_widgets(ui, st);
    push_toggles(ui, st);
    push_apps(ui, st);
    push_recents(ui, st);
    push_calendar(ui, st);
    push_notes(ui, st);
    push_notifs(ui, st);
    crate::ctl_comm::push(ui, st);
    crate::ctl_web::push(ui, st);
    crate::ctl_files::push(ui, st);
}

// ---------- OTA ----------

/// Store: "Check for updates" also asks for a new Cheip OS
pub fn check_os_update(ui: &AppWindow) {
    let live = shared().map(|s| s.borrow().live).unwrap_or(false);
    check_update(ui, live);
}

fn check_update(ui: &AppWindow, live: bool) {
    let s = ui.global::<Sys>();
    if !live {
        s.set_update_available(false);
        s.set_update_state("You're up to date".into());
        return;
    }
    s.set_update_state("Checking…".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = update::fetch(&update::manifest_url());
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let s = ui.global::<Sys>();
            match res {
                Ok(m) if update::is_newer(&m.version, VERSION) && update::supports_device(&m) && m.kind == "apps" => {
                    // an update of single apps: each one is announced and
                    // shown in the Store with its own Update button
                    crate::appinfo::set_remote(&m.apps);
                    APPS_RELEASE.store(true, std::sync::atomic::Ordering::Relaxed);
                    #[cfg(feature = "native")]
                    crate::ctl_store::push(&ui);
                    s.set_update_available(false);
                    s.set_update_state("You're up to date".into());
                    if let Some(st) = shared() {
                        let mut st = st.borrow_mut();
                        // said once for each release
                        if st.store.data.prefs.get("apps_told").map(|v| v.as_str()) != Some(m.version.as_str()) {
                            st.store.data.prefs.insert("apps_told".into(), m.version.clone());
                            st.store.save();
                            let ups: Vec<(String, String)> = SYSTEM_APPS.iter().filter(|a| !removed(a.0)).filter_map(|a| crate::appinfo::update(a.0).map(|i| (a.1.to_string(), i.version))).collect();
                            match ups.len() {
                                0 => {}
                                1 => { post(&ui, &mut st, "store", &format!("{} {}", ups[0].0, ups[0].1), "Update ready. Open the Store to install it", crate::feedback::Sound::Notification); }
                                n => {
                                    let names: Vec<&str> = ups.iter().map(|u| u.0.as_str()).take(4).collect();
                                    post(&ui, &mut st, "store", &format!("{n} app updates"), &names.join(", "), crate::feedback::Sound::Notification);
                                }
                            }
                        }
                    }
                }
                Ok(m) if update::is_newer(&m.version, VERSION) && update::supports_device(&m) => {
                    APPS_RELEASE.store(false, std::sync::atomic::Ordering::Relaxed);
                    crate::appinfo::set_remote(&m.apps);
                    #[cfg(feature = "native")]
                    crate::ctl_store::push(&ui);
                    if !s.get_update_available() {
                        if let Some(st) = shared() {
                            let mut st = st.borrow_mut();
                            st.notify("settings", "System update", &format!("Cheip OS {} is ready to install", m.version));
                            push_notifs(&ui, &st);
                        }
                    }
                    s.set_update_available(true);
                    s.set_update_version(m.version.clone().into());
                    let note = if m.notes.is_empty() { "Ready to install".to_string() } else { m.notes.clone() };
                    s.set_update_state(note.into());
                }
                Ok(_) => {
                    crate::appinfo::clear_remote();
                    s.set_update_available(false);
                    s.set_update_state("You're up to date".into());
                }
                Err(_) => s.set_update_state("Server unreachable".into()),
            }
        });
    });
}

/// The update that is waiting only brings new versions of apps
pub static APPS_RELEASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn apps_release() -> bool {
    APPS_RELEASE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Install the waiting Cheip OS update (the Store's Update on a Cheip app)
pub fn start_os_update(ui: &AppWindow) {
    let live = shared().map(|s| s.borrow().live).unwrap_or(false);
    install_update(ui, live);
}

fn install_update(ui: &AppWindow, live: bool) {
    let s = ui.global::<Sys>();
    if !live {
        s.set_update_available(false);
        s.set_update_ready(true);
        s.set_update_state("Installed, restart to finish".into());
        return;
    }
    s.set_update_state("Downloading…".into());
    s.set_update_progress(0.0);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let _ = std::fs::remove_file("/run/cheip-update-progress");
        let child = std::process::Command::new("doas").args(["/usr/libexec/cheip/cheip-helper", "update"]).spawn();
        let ok = match child {
            Ok(mut c) => loop {
                // apk progress: the last "done/total" line
                let p = std::fs::read_to_string("/run/cheip-update-progress").ok().and_then(|t| {
                    let l = t.lines().last()?.to_string();
                    let (a, b) = l.split_once('/')?;
                    // apk 3 writes "done/total download": the total is the first word
                    let b = b.split_whitespace().next()?;
                    let (a, b) = (a.trim().parse::<f64>().ok()?, b.parse::<f64>().ok()?);
                    (b > 0.0).then(|| (a / b).clamp(0.0, 1.0) as f32)
                });
                if let Some(p) = p {
                    let w = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = w.upgrade() {
                            let s = ui.global::<Sys>();
                            s.set_update_progress(p);
                            s.set_update_state(format!("Installing… {}%", (p * 100.0).round() as i32).into());
                            #[cfg(feature = "native")]
                            crate::ctl_store::push(&ui);
                        }
                    });
                }
                match c.try_wait() {
                    Ok(Some(st)) => break st.success(),
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(300)),
                    Err(_) => break false,
                }
            },
            Err(_) => false,
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            let s = ui.global::<Sys>();
            s.set_update_progress(-1.0);
            if ok {
                crate::appinfo::clear_remote();
            }
            #[cfg(feature = "native")]
            crate::ctl_store::push(&ui);
            if ok && apps_release() {
                // apps only: the new ones are in the interface, which starts
                // again by itself (its service brings it back in two seconds)
                s.set_update_available(false);
                s.set_update_state("You're up to date".into());
                toast(&ui, "Apps updated. The screen comes back in a moment");
                slint::Timer::single_shot(std::time::Duration::from_millis(2200), || {
                    if let Some(st) = shared() {
                        if let Ok(st) = st.try_borrow() {
                            st.store.save();
                        }
                    }
                    planned_restart();
                });
            } else if ok {
                s.set_update_available(false);
                s.set_update_ready(true);
                s.set_update_dialog(true);
                s.set_update_state("Installed, restart to finish".into());
            } else {
                s.set_update_state("Install failed, try again".into());
            }
        });
    });
}

// ---------- collegamento ----------

/// `live = false` per screenshot e test: niente timer, niente comandi di sistema.
fn set_pref_ui(ui: &AppWindow, k: &str, v: i32) {
    let s = ui.global::<Sys>();
    match k {
        "notif_tone" => s.set_notif_tone(v),
        "snd_charge" => s.set_snd_charge(v != 0),
        "snd_lowbat" => s.set_snd_lowbat(v != 0),
        "snd_lock" => s.set_snd_lock(v != 0),
        "kbd_vibrate" => s.set_kbd_vibrate(v != 0),
        "touchvib" => s.set_touch_vib(v != 0),
        "vibrate_ring" => s.set_vibrate_on_ring(v != 0),
        "kbd_preview" => ui.global::<Kbd>().set_preview(v != 0),
        "boost" => s.set_boost(v != 0),
        "saver_auto" => s.set_saver_auto(v),
        "standby_clean" => s.set_standby_clean(v != 0),
        "low_warn" => s.set_low_warn(v),
        "nav_buttons" => s.set_nav_buttons(v != 0),
        "w_show" => s.set_w_show(v != 0),
        // the widgets' look, saved as whole percents
        "hero_alpha" => s.set_hero_alpha(v.clamp(0, 100) as f32 / 100.0),
        "hero_size" => s.set_hero_size(v.clamp(0, 2)),
        "hero_tone" => s.set_hero_tone(v.clamp(0, 3)),
        // the small widgets: colour, text size and what each one shows
        "w_tone" => s.set_w_tone(v.clamp(0, 3)),
        "w_text" => s.set_w_text(v.clamp(0, 2)),
        "w_sub_weather" => s.set_w_sub_weather(v != 0),
        "w_sub_music" => s.set_w_sub_music(v != 0),
        "w_sub_calendar" => s.set_w_sub_calendar(v != 0),
        "w_sub_ram" => s.set_w_sub_ram(v != 0),
        "w_bar_ram" => s.set_w_bar_ram(v != 0),
        "w_bar_bat" => s.set_w_bar_bat(v != 0),
        "w_bar_disk" => s.set_w_bar_disk(v != 0),
        // the home page that holds the big clock and the small widgets
        "w_page" => s.set_w_page(v.clamp(0, 9)),
        "w_alpha" => s.set_w_alpha(v.clamp(0, 100) as f32 / 100.0),
        "w_ram" => s.set_w_ram(v != 0),
        "w_bat" => s.set_w_bat(v != 0),
        "w_disk" => s.set_w_disk(v != 0),
        "w_weather" => {
            s.set_w_weather(v != 0);
            WEATHER_ON.store(v != 0, std::sync::atomic::Ordering::Relaxed);
        }
        _ => {}
    }
}

/// Lite rendering: forced on with software rendering, or chosen in Accessibility
pub fn set_lite_pref(ui: &AppWindow, on: bool) {
    let software = std::env::var("SLINT_BACKEND").map(|b| b.contains("software")).unwrap_or(false)
        || std::env::var("CHEIP_RENDERER").map(|r| r == "software").unwrap_or(false);
    ui.global::<Theme>().set_lite(on || software);
}

/// Display size: small, default, large. A step of this screen's own scale
/// (2 on a 720 px wide phone, 3 on a 1080 px one: what the session set), so
/// the same choice looks the same on every device
pub fn apply_display_size(ui: &AppWindow, i: i32) {
    static BASE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    let base = *BASE.get_or_init(|| {
        std::env::var("CHEIP_SCALE_BASE").or_else(|_| std::env::var("SLINT_SCALE_FACTOR")).ok().and_then(|v| v.parse::<f32>().ok())
            .filter(|v| *v >= 0.5 && *v <= 8.0).unwrap_or_else(|| ui.window().scale_factor().max(0.5))
    });
    // large stops at 1.08: every screen was checked down to that width
    // a tablet: 600 px or more on the shorter side at the default size
    let px = ui.window().size();
    let tablet = px.width.min(px.height) as f32 / base >= 600.0;
    crate::system::TABLET.store(tablet, std::sync::atomic::Ordering::Relaxed);
    ui.global::<Sys>().set_tablet(tablet);
    ui.global::<Sys>().set_dev(crate::system::dev_word().into());
    let scale = base * [0.875f32, 1.0, 1.08][i.clamp(0, 2) as usize];
    ui.global::<Sys>().set_display_size(i.clamp(0, 2));
    // On the phone's own screen the size is set when the interface starts
    // (main.rs reads the choice): changing it while running left the screen
    // laid out for the old size, in a corner or cut. On a PC window it can
    // change at once
    let live = shared().and_then(|s| s.try_borrow().ok().map(|s| s.live)).unwrap_or(false);
    if !live {
        ui.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: scale });
    }
}

/// Where the chosen display size waits for the next start of the interface
pub fn display_size_file() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(".config/cheip/display-size")
}

/// Before the window exists: the scale of the screen times the chosen size
pub fn display_size_env() {
    let Some(base) = std::env::var("SLINT_SCALE_FACTOR").ok().and_then(|v| v.parse::<f32>().ok()).filter(|v| *v >= 0.5 && *v <= 8.0) else { return };
    let i = std::fs::read_to_string(display_size_file()).ok().and_then(|t| t.trim().parse::<usize>().ok()).unwrap_or(1).min(2);
    std::env::set_var("CHEIP_SCALE_BASE", base.to_string());
    if i != 1 {
        std::env::set_var("SLINT_SCALE_FACTOR", format!("{:.3}", base * [0.875f32, 1.0, 1.08][i]));
    }
}

/// A new display size picked in Settings: kept, and on the phone the
/// interface starts again with it (two seconds)
pub fn display_size_picked(ui: &AppWindow, i: i32) {
    let f = display_size_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&f, i.clamp(0, 2).to_string());
    let live = shared().and_then(|s| s.try_borrow().ok().map(|s| s.live)).unwrap_or(false);
    if live {
        toast(ui, "The screen comes back in a moment with the new size");
        slint::Timer::single_shot(std::time::Duration::from_millis(1800), || {
            if let Some(st) = shared() {
                if let Ok(st) = st.try_borrow() {
                    st.store.save();
                }
            }
            planned_restart();
        });
    }
}

/// The interface starts again on purpose (display size, apps update). The
/// session counts quick starts as crashes and after two drops to the CPU
/// renderer until a reboot: three size changes left the Lumia at 15 fps
/// (10/12). This mark tells it the start is not a crash
pub fn planned_restart() -> ! {
    let run = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    let _ = std::fs::write(run.join("gpu-ui-planned"), "1");
    std::process::exit(0);
}

const TIMEOUTS: [u64; 6] = [15, 30, 60, 120, 300, 0];

/// Every second: turn the screen off after the chosen time without touches
fn screen_timeout_tick(ui: &AppWindow) {
    let Some(st) = shared() else { return };
    let idx = ui.global::<Sys>().get_screen_timeout().clamp(0, 5) as usize;
    let limit = TIMEOUTS[idx];
    if limit == 0 {
        return;
    }
    let now = crate::keys::mono_secs();
    let last = crate::keys::LAST_ACTIVITY.load(std::sync::atomic::Ordering::Relaxed);
    let busy = {
        let s = st.borrow();
        s.screen_off || s.ring_timer.is_some() || s.call.is_some()
    };
    // the screen stays on while an Android app opens (Android starting)
    #[cfg(feature = "native")]
    if !busy && crate::ctl_wl::android_pending() {
        return;
    }
    // Detox night clock: the screen stays on, dim, with only the clock
    if crate::ctl_detox::keep_awake(ui, !busy && last > 0 && now.saturating_sub(last) >= limit) {
        return;
    }
    if !busy && last > 0 && now.saturating_sub(last) >= limit {
        on_key(crate::keys::Key::Power);
    }
}

pub fn wire(ui: &AppWindow, store: Store, now: NaiveDateTime, live: bool) -> Shared {
    let st: Shared = Rc::new(RefCell::new(State::new(store, now, live)));
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    STATE.with(|s| *s.borrow_mut() = Some(st.clone()));
    {
        if live {
            let s = ui.global::<Sys>();
            s.set_has_backlight(sys::has_backlight());
            // the screen starts on: so do the lights of the hardware keys
            sys::set_key_lights(true);
            HAS_AUDIO.with(|a| a.set(sys::has_audio()));
            s.set_has_audio(sys::has_audio());
            // Design defaults (78%, Wi-Fi on) are for the demo: on the phone show nothing until read
            s.set_has_battery(false);
            s.set_has_wifi(false);
            s.set_has_cell(false);
        }
        // Simple int/bool settings saved by name
        let w = ui.as_weak();
        ui.global::<Sys>().on_pref(move |k, v| {
            let Some(ui) = w.upgrade() else { return };
            set_pref_ui(&ui, k.as_str(), v);
            if k.as_str() == "boost" {
                sys::helper(&["boost", if v != 0 { "on" } else { "off" }]);
            }
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                if k.as_str() == "detox_night" {
                    s.store.data.prefs.insert("detox_night".into(), v.to_string());
                } else {
                    s.store.data.prefs.insert(format!("p_{k}"), v.to_string());
                }
                s.store.save();
            }
        });
        let w = ui.as_weak();
        ui.global::<Sys>().on_set_weather_city(move |c| {
            let c = c.trim().to_string();
            if let Ok(mut g) = WEATHER_CITY.lock() {
                *g = c.clone();
            }
            if let Some(ui) = w.upgrade() {
                ui.global::<Sys>().set_weather_city(c.clone().into());
            }
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("weather_city".into(), c);
                s.store.save();
            }
        });
        // First boot: welcome, then date and time on dials
        {
            let now = Local::now();
            let g = ui.global::<Setup>();
            g.set_year(now.year().clamp(2024, 2099));
            g.set_month(now.month() as i32);
            g.set_day(now.day() as i32);
            g.set_hour(now.hour() as i32);
            g.set_minute(now.minute() as i32);
            let (fd, nd) = month_shape(now.year(), now.month());
            g.set_first_dow(fd);
            g.set_days(nd);
            let done = shared().map(|st| st.borrow().store.data.prefs.contains_key("setup_done")).unwrap_or(true);
            g.set_show(live && !done);
            let w = ui.as_weak();
            g.on_month_changed(move |y, m| {
                let Some(ui) = w.upgrade() else { return };
                let g = ui.global::<Setup>();
                let (fd, nd) = month_shape(y, m as u32);
                g.set_first_dow(fd);
                g.set_days(nd);
                if g.get_day() > nd {
                    g.set_day(nd);
                }
            });
            let w = ui.as_weak();
            g.on_finish(move || {
                let Some(ui) = w.upgrade() else { return };
                let g = ui.global::<Setup>();
                ui.global::<Sys>().invoke_set_datetime(g.get_year(), g.get_month(), g.get_day(), g.get_hour(), g.get_minute());
                if g.get_editing() {
                    // from Settings: apply and close, no welcome animation
                    g.set_editing(false);
                    g.set_show(false);
                    return;
                }
                if let Some(st) = shared() {
                    let mut s = st.borrow_mut();
                    s.store.data.prefs.insert("setup_done".into(), "1".into());
                    s.store.save();
                }
                // Straight to the home, behind a short "getting ready" animation
                crate::keys::touch_activity();
                g.set_step(4);
                ui.global::<Shell>().set_screen(ScreenId::Home);
                let w = ui.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_millis(1600), move || {
                    if let Some(ui) = w.upgrade() {
                        ui.global::<Setup>().set_show(false);
                    }
                });
            });
        }
        // Date & time: fill the editor with the current time, apply through the root helper
        {
            let now = Local::now();
            ui.global::<Sys>().set_dt(model(vec![now.year(), now.month() as i32, now.day() as i32, now.hour() as i32, now.minute() as i32]));
        }
        let w = ui.as_weak();
        ui.global::<Sys>().on_set_datetime(move |y, mo, d, h, mi| {
            let stamp = format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:00");
            let ok = sys::helper(&["time", &stamp]);
            if let Some(ui) = w.upgrade() {
                push_clock_force(&ui);
                toast(&ui, if ok { "Date and time set" } else { "Could not set the time" });
            }
        });
        let w = ui.as_weak();
        ui.global::<Sys>().on_set_h24(move |on| {
            set_h24(on);
            if let Some(ui) = w.upgrade() {
                ui.global::<Sys>().set_h24_on(on);
            }
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("h24".into(), if on { "1" } else { "0" }.into());
                s.store.save();
            }
        });
        let w = ui.as_weak();
        ui.global::<Sys>().on_refresh_log(move || {
            if let Some(ui) = w.upgrade() {
                set_log(&ui, log_lines());
            }
        });
        ui.global::<Sys>().on_preview_tone(|i| play_system(crate::feedback::Sound::Tone(i), 0.7));
        {
            let w = ui.as_weak();
            ui.global::<Sys>().on_preview_alarm(move |i| {
                if let Some(ui) = w.upgrade() {
                    play_system(crate::feedback::Sound::Alarm(i), ui.global::<Sys>().get_alarm_volume().max(0.2));
                }
            });
        }
        // a tap on the gesture strip belongs to what is under it: given back
        // as a press and release there, with the strip out of the way
        let w = ui.as_weak();
        ui.global::<Shell>().on_tap_through(move |x, y| {
            let w = w.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
                let Some(ui) = w.upgrade() else { return };
                use slint::platform::{PointerEventButton, WindowEvent};
                let position = slint::LogicalPosition::new(x, y);
                ui.global::<Shell>().set_gbar_pass(true);
                ui.window().dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
                ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
                ui.window().dispatch_event(WindowEvent::PointerExited);
                ui.global::<Shell>().set_gbar_pass(false);
            });
        });
        // a short buzz on every tap, unless turned off in Sound & vibration
        ui.global::<Shell>().on_haptic(|| {
            let on = shared().and_then(|st| st.try_borrow().ok().map(|s| s.store.data.prefs.get("p_touchvib").map(|v| v != "0").unwrap_or(true))).unwrap_or(true);
            if on {
                crate::feedback::vibrate(6);
            }
        });
        let w = ui.as_weak();
        ui.global::<Kbd>().on_click(move || {
            if let Some(ui) = w.upgrade() {
                if ui.global::<Sys>().get_kbd_vibrate() {
                    crate::feedback::vibrate(7);
                }
            }
        });
        // Display size: live change of the scale factor, saved in prefs
        let w = ui.as_weak();
        ui.global::<Sys>().on_set_display_size(move |i| {
            let Some(ui) = w.upgrade() else { return };
            apply_display_size(&ui, i);
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("display_size".into(), i.to_string());
                s.store.save();
            }
            display_size_picked(&ui, i);
        });
        let w = ui.as_weak();
        ui.global::<Sys>().on_set_screen_timeout(move |i| {
            let Some(ui) = w.upgrade() else { return };
            ui.global::<Sys>().set_screen_timeout(i);
            crate::keys::touch_activity();
            if let Some(st) = shared() {
                let mut s = st.borrow_mut();
                s.store.data.prefs.insert("screen_timeout".into(), i.to_string());
                s.store.save();
            }
        });
        // Edit bar: Ctrl+A / X / C / V on the focused field (the text input does
        // the selection; the backend keeps the clipboard)
        let w = ui.as_weak();
        ui.global::<Kbd>().on_edit(move |k| {
            if let Some(ui) = w.upgrade() {
                // an outside app (browser page, Android): Ctrl + the key there
                #[cfg(feature = "native")]
                if crate::ctl_wl::edit(&ui, k.as_str()) {
                    return;
                }
                use slint::platform::{Key, WindowEvent};
                let ctrl: slint::SharedString = Key::Control.into();
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: k.clone() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: k });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: ctrl });
            }
        });
        // The keyboard's clipboard: what the shell's fields copy, newest first
        #[cfg(feature = "device")]
        i_slint_backend_linuxkms::set_clipboard_hook(clip_copied);
        let w = ui.as_weak();
        ui.global::<Kbd>().on_paste_clip(move |t| {
            if let Some(ui) = w.upgrade() {
                ui.global::<Kbd>().invoke_key(t);
            }
        });
        // On-screen keyboard: every key becomes a real key event for the focused field
        let w = ui.as_weak();
        ui.global::<Kbd>().on_key(move |t| {
            if let Some(ui) = w.upgrade() {
                #[cfg(feature = "native")]
                if crate::ctl_wl::key(&ui, t.as_str()) {
                    return;
                }
                use slint::platform::WindowEvent;
                ui.window().dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
                ui.window().dispatch_event(WindowEvent::KeyReleased { text: t });
            }
        });
    }
    {
        let s = ui.global::<Sys>();
        s.set_version(VERSION.into());
        if live {
            s.set_model(sys::model().into());
            s.set_kernel(sys::kernel().into());
            if let Some(b) = sys::brightness() {
                s.set_brightness(b);
            }
            if let Some(v) = sys::volume() {
                s.set_volume(v);
            }
        }
        s.set_update_state("Tap Check to look for updates".into());
    }
    push_clock(ui, now);
    if live {
        #[cfg(feature = "native")]
        crate::ctl_wl::start(ui);
        #[cfg(feature = "native")]
        {
            crate::ctl_store::load_prefs(&st.borrow().store.data.prefs);
            crate::ctl_store::wire(ui);
        }
        push_hw(ui);
        st.borrow_mut().entries = crate::files::list(&crate::files::home(), false);
    }
    push_all(ui, &st.borrow());

    // Sistema
    let sysg = ui.global::<Sys>();
    sysg.on_qs_remove(with!(ui, st, |ui, s, id| {
        let mut v = qs_order(&s);
        // at least two tiles stay
        if v.len() > 2 {
            v.retain(|x| x != id.as_str());
            set_qs_order(&mut s, &v);
        }
        push_toggles(&ui, &s);
        if s.live { crate::feedback::vibrate(6); }
    }));
    sysg.on_qs_add(with!(ui, st, |ui, s, id| {
        let mut v = qs_order(&s);
        if !v.iter().any(|x| x == id.as_str()) {
            v.push(id.to_string());
            set_qs_order(&mut s, &v);
        }
        push_toggles(&ui, &s);
        if s.live { crate::feedback::vibrate(6); }
    }));
    sysg.on_qs_move(with!(ui, st, |ui, s, from, to| {
        let mut v = qs_order(&s);
        let (f, t) = (from as usize, to.max(0) as usize);
        if f < v.len() && f != t {
            let x = v.remove(f);
            v.insert(t.min(v.len()), x);
            set_qs_order(&mut s, &v);
        }
        push_toggles(&ui, &s);
    }));
    sysg.on_qs_reset(with!(ui, st, |ui, s| {
        s.store.data.prefs.remove("qs_tiles");
        s.store.save();
        push_toggles(&ui, &s);
    }));
    sysg.on_toggle(with!(ui, st, |ui, s, id| {
        let live = s.live;
        // Android: start or suspend (its state comes back from the readings)
        if id.as_str() == "android" {
            drop(s);
            ui.global::<Sys>().invoke_android_toggle();
            return;
        }
        // Battery Saver: one path for the tile and the Battery page, so both
        // always show the same state
        if id.as_str() == "rot" {
            let on = !s.store.data.prefs.get("autorotate").map(|v| v == "1").unwrap_or(false);
            drop(s);
            crate::ctl_rotate::set(&ui, on);
            return;
        }
        if id.as_str() == "abright" {
            let on = !s.store.data.prefs.get("autobright").map(|v| v == "1").unwrap_or(false);
            drop(s);
            crate::ctl_bright::set(&ui, on);
            return;
        }
        if id.as_str() == "detox" {
            drop(s);
            ui.global::<Shell>().set_controls_open(false);
            ui.global::<crate::DetoxG>().invoke_start();
            return;
        }
        if id.as_str() == "night" {
            let on = !s.store.data.prefs.get("nightlight").map(|v| v == "1").unwrap_or(false);
            s.store.data.prefs.insert("nightlight".into(), if on { "1" } else { "0" }.into());
            s.store.save();
            push_toggles(&ui, &s);
            drop(s);
            update_night(&ui);
            return;
        }
        if id.as_str() == "eco" {
            let on = !s.toggles.iter().find(|t| t.id == "eco").map(|t| t.on).unwrap_or(false);
            drop(s);
            set_saver(&ui, on);
            return;
        }
        if let Some(t) = s.toggles.iter_mut().find(|t| t.id == id.as_str()) {
            t.on = !t.on;
            if live {
                match t.id {
                    "wifi" => sys::radio("wifi", t.on),
                    "dati" => sys::radio("wwan", t.on),
                    "bt" => sys::radio("bluetooth", t.on),
                    "torcia" => sys::set_torch(t.on),
                    "eco" => {
                        let arg = if t.on { "on" } else { "off" };
                        std::thread::spawn(move || {
                            sys::helper(&["saver", arg]);
                        });
                    }
                    "airplane" => {
                        crate::modem::AIRPLANE.store(t.on, std::sync::atomic::Ordering::Relaxed);
                        sys::radio("all", !t.on);
                    }
                    "gps" => {
                        let on = t.on;
                        std::thread::spawn(move || {
                            crate::modem::set_location(on);
                        });
                    }
                    _ => {}
                }
            }
        }
        // Do Not Disturb, Bluetooth, mobile data, airplane: as you left them
        if matches!(id.as_str(), "dnd" | "bt" | "dati" | "airplane" | "gps") {
            let on = s.toggle_on(id.as_str());
            s.store.data.prefs.insert(format!("t_{}", id.as_str()), if on { "1" } else { "0" }.into());
            s.store.save();
        }
        if id.as_str() == "dark" {
            let on = s.toggle_on("dark");
            s.store.data.style.theme_mode = if on { 0 } else { 1 };
            s.store.save();
            crate::ctl_style::apply_from(&ui, &s);
        }
        if id.as_str() == "alarm" {
            drop(s);
            ui.global::<Shell>().set_controls_open(false);
            ui.global::<Shell>().invoke_open_app("clock".into(), 180.0, 60.0, 56.0);
            return;
        }
        push_toggles(&ui, &s);
    }));
    sysg.on_brightness_changed(with!(ui, st, |_ui, s, v| {
        if s.live {
            sys::set_brightness(v);
        }
        drop(s);
        crate::ctl_bright::user_moved(v);
        remember("brightness", format!("{:.3}", v));
    }));
    sysg.on_volume_changed(with!(ui, st, |ui, s, v| {
        drop(s);
        apply_volumes(&ui);
        remember("volume", format!("{:.3}", v));
    }));
    sysg.on_media_volume_changed(with!(ui, st, |ui, s, v| {
        drop(s);
        apply_volumes(&ui);
        remember("media_volume", format!("{:.3}", v));
    }));
    sysg.on_check_update(with!(ui, st, |ui, s| { check_update(&ui, s.live); }));
    sysg.on_install_update(with!(ui, st, |ui, s| { install_update(&ui, s.live); }));
    sysg.on_reboot_now(with!(ui, st, |ui, s| {
        ui.global::<Shell>().set_powering("reboot".into());
        if s.live {
            std::thread::spawn(|| { sys::helper(&["power", "reboot"]); });
        }
    }));
    #[cfg(feature = "native")]
    {
        sysg.set_android_warm(std::path::Path::new(crate::ctl_wl::ANDROID_WARM).exists());
        sysg.on_android_warm_set(with!(ui, st, |ui, s, on| {
            if s.live {
                let ok = crate::system::flag("android-warm", on);
                if !ok {
                    toast(&ui, "Could not change it");
                }
            }
            ui.global::<Sys>().set_android_warm(std::path::Path::new(crate::ctl_wl::ANDROID_WARM).exists() || (!s.live && on));
        }));
    }
    sysg.on_android_toggle(with!(ui, st, |ui, s| {
        if !s.live || !sys::waydroid_installed() {
            toast(&ui, "Android is not part of this system image");
            return;
        }
        let phase = ui.global::<Sys>().get_android_phase();
        if matches!(phase.as_str(), "download" | "setup" | "starting" | "stopping") {
            toast(&ui, "Android is busy, wait a moment");
            return;
        }
        if !android_ready() {
            android_phase(&ui, "download", -1.0, "Starting the download…");
            toast(&ui, "Downloading Android, about 600 MB. Follow it in the notifications");
            std::thread::spawn(|| {
                sys::helper(&["android", "setup"]);
                android_setup_watch();
            });
            return;
        }
        let start = !ui.global::<Sys>().get_android_running();
        if start {
            android_phase(&ui, "starting", -1.0, "Starting, about a minute");
            toast(&ui, "Starting Android");
            work_notif("android", "settings", "Android", "Starting…", Some(0.0));
        } else {
            android_phase(&ui, "stopping", -1.0, "Suspending…");
        }
        #[cfg(feature = "native")]
        std::thread::spawn(move || {
            if start {
                crate::ctl_wl::ensure_android();
                let t = std::time::Instant::now();
                let booted = sys::android_booted;
                let mut ok = false;
                while t.elapsed() < std::time::Duration::from_secs(420) {
                    if booted() {
                        ok = true;
                        break;
                    }
                    let p = (t.elapsed().as_secs_f32() / 240.0).min(0.95);
                    work_notif("android", "settings", "Android", "Starting…", Some(p));
                    std::thread::sleep(std::time::Duration::from_secs(4));
                }
                if ok {
                    work_notif("android", "settings", "Android", "Ready: Android apps open at once", None);
                    toast_any("Android is ready");
                } else {
                    work_notif("android", "settings", "Android", crate::system::dev_str("Android did not start. Try again, or restart the phone"), None);
                    toast_any("Android did not start");
                }
            } else {
                sys::helper(&["android", "stop"]);
                let _ = std::process::Command::new("waydroid").args(["session", "stop"]).status();
                toast_any("Android suspended");
            }
            android_phase_any("", -1.0, "");
            refresh_android_now();
        });
    }));

    // Shell
    let shell = ui.global::<Shell>();
    shell.on_open_app(with!(ui, st, |ui, s, id, x, y, size| {
        // a website from the home: the browser on that page
        if let Some(url) = crate::ctl_browser::shortcut_url(id.as_str()) {
            drop(s);
            ui.global::<crate::WebG>().invoke_go(url.into());
            ui.global::<Shell>().invoke_open_app("browser".into(), x, y, size);
            return;
        }
        let Some((_, name, android, icon)) = catalog().into_iter().find(|(a, _, _, _)| a == id.as_str()) else { return };
        // the app's own icon on its splash (Android: from the APK)
        match icon.as_deref().and_then(|p| Image::load_from_path(p).ok()) {
            Some(img) => {
                ui.global::<Shell>().set_app_picture(img);
                ui.global::<Shell>().set_app_has_picture(true);
            }
            None => ui.global::<Shell>().set_app_has_picture(false),
        }
        // Files shows what the computer copied over the cable since the last
        // look (MTP writes straight to disk, nothing told the index)
        if s.live && id.as_str() == "files" {
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(350), move || {
                if let (Some(ui), Some(st)) = (w.upgrade(), shared()) {
                    crate::ctl_files::index(&ui, &st, true);
                }
            });
        }
        let was_recent = s.recents.iter().any(|r| r.id == id.as_str());
        s.recents.retain(|r| r.id != id.as_str());
        crate::ctl_mem::revived(id.as_str());
        s.recents.insert(0, Recent { id: id.to_string(), name, android });
        // Its last picture (if any) carries the opening animation
        {
            let g = ui.global::<Shell>();
            match SHOTS.with(|m| m.borrow().get(id.as_str()).cloned()) {
                Some(img) => { g.set_app_shot(img); g.set_has_app_shot(true); }
                None => g.set_has_app_shot(false),
            }
        }
        // Android apps open through the compositor (ctl_wl): container, session, window
        if id.as_str() == "phone" {
            s.missed = 0;
            push_apps(&ui, &s);
        }
        // Settings: back where you left it (still in the recent apps), or
        // from the top after it was closed
        if id.as_str() == "settings" {
            if was_recent {
                slint::Timer::single_shot(std::time::Duration::from_millis(0), || {
                    if let Some(ui) = ui_handle() {
                        crate::ctl_settings::refresh(&ui);
                    }
                });
            } else {
                crate::ctl_settings::go(&ui, "");
            }
        }
        let g = ui.global::<Shell>();
        g.set_edit_mode(false);
        g.set_from_x(x);
        g.set_from_y(y);
        g.set_from_size(size);
        g.set_from_h(-1.0);
        g.set_app_glyph(glyph(&ui, id.as_str()));
        // Outside app (the browser: Cheip Web)
        #[cfg(feature = "native")]
        if s.live {
            crate::ctl_wl::open(&ui, id.as_str(), android);
        } else {
            g.set_wl_app(false);
        }
        #[cfg(not(feature = "native"))]
        g.set_wl_app(false);
        g.set_app_id(id);
        g.set_controls_open(false);
        g.set_searching(false);
        g.set_screen(ScreenId::Home);
        g.set_app_open(true);
        push_recents(&ui, &s);
        // the open-app line on the home, after the opening animation
        slint::Timer::single_shot(std::time::Duration::from_millis(700), || {
            if let (Some(ui), Some(st)) = (ui_handle(), shared()) {
                if let Ok(s) = st.try_borrow() {
                    push_apps(&ui, &s);
                }
            }
        });
    }));
    shell.on_close_app(with!(ui, st, |ui, s| {
        // Buttons and back: the app is still full screen, take its picture now
        // (the swipe took it when the finger went down)
        if ui.global::<Shell>().get_close_drag() <= 0.0 {
            capture_app(&ui);
        }
        ui.global::<Shell>().set_app_open(false);
        #[cfg(feature = "native")]
        crate::ctl_wl::hide(&ui);
        push_recents(&ui, &s);
    }));
    shell.on_rotate_screen({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                crate::ctl_rotate::rotate_by_hand(&ui);
            }
        }
    });
    shell.on_capture_app({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                capture_app(&ui);
            }
        }
    });
    shell.on_open_notification(with!(ui, st, |ui, s, id| {
        let Some(n) = s.notifs.iter().find(|n| n.id == id).cloned() else { return };
        s.notifs.retain(|x| x.id != id);
        push_notifs(&ui, &s);
        drop(s);
        let g = ui.global::<Shell>();
        g.set_headsup_shown(false);
        g.set_screen(ScreenId::Home);
        if !n.app_id.is_empty() && n.app_id != "system" && n.app_id != "usb" {
            let w = ui.window().size().to_logical(ui.window().scale_factor());
            g.invoke_open_app(n.app_id.clone(), w.width / 2.0 - 28.0, 60.0, 56.0);
            #[cfg(feature = "native")]
            if n.app_id == "novagram" {
                crate::ctl_novagram::open_note(&ui, n.id);
            }
            if n.app_id == "store" && n.app == "App updates" {
                ui.global::<crate::StoreG>().set_tab(0);
                ui.global::<crate::StoreG>().set_updates_open(true);
            }
        } else if n.app_id == "usb" {
            let w = ui.window().size().to_logical(ui.window().scale_factor());
            g.invoke_open_app("settings".into(), w.width / 2.0 - 28.0, 60.0, 56.0);
            ui.global::<Settings>().invoke_open_page("devices".into());
        } else if n.app_id == "system" {
            let w = ui.window().size().to_logical(ui.window().scale_factor());
            g.invoke_open_app("settings".into(), w.width / 2.0 - 28.0, 60.0, 56.0);
            crate::ctl_settings::go(&ui, "update");
        }
    }));
    // answered or played from the shade: the app does it, the card goes
    shell.on_notif_reply(with!(ui, st, |ui, s, id, text| {
        let Some(n) = s.notifs.iter().find(|n| n.id == id).cloned() else { return };
        s.notifs.retain(|x| x.id != id);
        push_notifs(&ui, &s);
        drop(s);
        #[cfg(feature = "native")]
        if n.app_id == "novagram" {
            crate::ctl_novagram::reply(id, &text);
        }
        let _ = (n, text, &ui);
    }));
    shell.on_notif_play(with!(ui, st, |ui, s, id| {
        let Some(n) = s.notifs.iter().find(|n| n.id == id).cloned() else { return };
        drop(s);
        #[cfg(feature = "native")]
        if n.app_id == "novagram" {
            crate::ctl_novagram::play(id);
        }
        let _ = (n, &ui);
    }));
    shell.on_dismiss_notification(with!(ui, st, |ui, s, id| {
        s.notifs.retain(|x| x.id != id);
        push_notifs(&ui, &s);
    }));
    shell.on_clear_notifications(with!(ui, st, |ui, s| {
        s.notifs.clear();
        push_notifs(&ui, &s);
    }));
    shell.on_volume_step(with!(ui, st, |ui, s, d| { volume_step(&ui, &mut s, d); }));
    shell.on_hud_touch(with!(ui, st, |ui, s| { show_hud(&ui, &mut s); }));
    shell.on_demo_call(with!(ui, st, |_ui, _s| {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2000), || {
            let (Some(ui), Some(st)) = (ui_handle(), shared()) else { return };
            let mut s = st.borrow_mut();
            crate::ctl_comm::simulate_incoming(&ui, &mut s, "+393475567788");
        });
        std::mem::forget(t);
    }));
    shell.on_demo_message(with!(ui, st, |_ui, _s| {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2000), || {
            let (Some(ui), Some(st)) = (ui_handle(), shared()) else { return };
            let mut s = st.borrow_mut();
            crate::ctl_comm::simulate_message(&ui, &mut s, "+393331234567", "Are you on the Lumia yet? Send me a screenshot");
        });
        std::mem::forget(t);
    }));
    let sysg2 = ui.global::<Sys>();
    sysg2.on_set_ringer(with!(ui, st, |ui, s, m| {
        ui.global::<Sys>().set_ringer(m);
        apply_volumes(&ui);
        s.store.data.prefs.insert("ringer".into(), m.to_string());
        s.store.save();
        if m == 1 {
            crate::feedback::vibrate(160);
        }
        if ui.global::<Shell>().get_volume_hud() {
            show_hud(&ui, &mut s);
        }
    }));
    sysg2.on_set_ringtone(with!(ui, st, |ui, _s, t| {
        let sys = ui.global::<Sys>();
        sys.set_ringtone(t);
        _s.store.data.prefs.insert("ringtone".into(), t.to_string());
        _s.store.save();
        play_system(crate::feedback::Sound::Ring(t), sys.get_volume().max(0.3));
    }));
    // The big widget
    {
        let sysg = ui.global::<Sys>();
        sysg.on_hero_set(with!(ui, st, |ui, s, on| {
            ui.global::<Sys>().set_w_hero(on);
            s.store.data.prefs.insert("w_hero".into(), if on { "1" } else { "0" }.into());
            s.store.save();
        }));
        sysg.on_hero_toggle(with!(ui, st, |ui, s, kind| {
            let mut v: Vec<String> = s.store.data.prefs.get("hero_items").map(|v| v.split(',').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_else(|| vec!["weather".into(), "alarm".into(), "ram".into()]);
            if let Some(p) = v.iter().position(|x| x == kind.as_str()) {
                v.remove(p);
            } else if v.len() < 3 {
                v.push(kind.to_string());
            } else {
                drop(s);
                toast(&ui, "Three at most: take one off first");
                return;
            }
            s.store.data.prefs.insert("hero_items".into(), v.join(","));
            s.store.save();
            ui.global::<Sys>().set_hero_items(model(v.into_iter().map(SharedString::from).collect()));
        }));
    }
    shell.on_widget_add(with!(ui, st, |ui, s, kind| {
        let mut v = widgets_of(&s);
        if v.len() < 4 && !v.iter().any(|k| k == kind.as_str()) && WIDGET_KINDS.contains(&kind.as_str()) {
            v.push(kind.to_string());
            save_widgets(&mut s, &v);
            ui.global::<Sys>().set_w_show(true);
            s.store.data.prefs.insert("p_w_show".into(), "1".into());
            s.store.save();
            push_widgets(&ui, &s);
            if kind.as_str() == "weather" {
                // fresh numbers, once this callback let go of the state
                slint::Timer::single_shot(std::time::Duration::from_millis(0), || {
                    if let Some(ui) = ui_handle() {
                        crate::ctl_weather::opened(&ui);
                    }
                });
            }
        }
    }));
    shell.on_widget_remove(with!(ui, st, |ui, s, kind| {
        let mut v = widgets_of(&s);
        v.retain(|k| k != kind.as_str());
        save_widgets(&mut s, &v);
        push_widgets(&ui, &s);
    }));
    shell.on_widget_move(with!(ui, st, |ui, s, from, to| {
        let mut v = widgets_of(&s);
        if (from as usize) < v.len() && (to as usize) < v.len() {
            crate::store::move_item(&mut v, from as usize, to as usize);
            save_widgets(&mut s, &v);
            push_widgets(&ui, &s);
        }
    }));
    shell.on_widget_open(with!(ui, st, |ui, s, kind| {
        let (app, page) = match kind.as_str() {
            "ram" | "disk" => ("settings", "storage"),
            "bat" => ("settings", "battery"),
            "weather" => ("weather", ""),
            "music" => ("music", ""),
            "calendar" => ("calendar", ""),
            "alarm" => ("clock", ""),
            _ => ("notes", ""),
        };
        if !catalog().iter().any(|(id, _, _, _)| id == app) {
            toast(&ui, "Add the app from the Store first");
            return;
        }
        drop(s);
        let w = ui.window().size().to_logical(ui.window().scale_factor());
        if app == "clock" {
            ui.global::<Clock>().set_tab(0);
        }
        ui.global::<Shell>().invoke_open_app(app.into(), w.width / 2.0 - 28.0, 200.0, 56.0);
        if !page.is_empty() {
            if let Some(st) = shared() {
                if let Ok(st) = st.try_borrow() {
                    crate::ctl_settings::push_page(&ui, &st, page);
                }
            }
        }
    }));
    shell.on_move_app(with!(ui, st, |ui, s, from, to| {
        if !s.search.is_empty() {
            return;
        }
        let mut ids: Vec<String> = grid_apps(&s).into_iter().map(|(id, _, _, _)| id).collect();
        crate::store::move_item(&mut ids, from as usize, to as usize);
        s.store.data.app_order = ids;
        s.store.save();
        push_apps(&ui, &s);
    }));
    // Folders, like the Pixel launcher
    shell.on_merge_apps(with!(ui, st, |ui, s, from, to| {
        if !s.search.is_empty() {
            return;
        }
        let ids: Vec<String> = grid_apps(&s).into_iter().map(|(id, _, _, _)| id).collect();
        let (Some(a), Some(b)) = (ids.get(from as usize).cloned(), ids.get(to as usize).cloned()) else { return };
        if a == b || a.starts_with("folder.") {
            return;
        }
        if let Some(f) = s.store.data.folders.iter_mut().find(|f| f.id == b) {
            if !f.apps.contains(&a) {
                f.apps.push(a.clone());
            }
        } else {
            let n = (1..).find(|n| !s.store.data.folders.iter().any(|f| f.id == format!("folder.{n}"))).unwrap_or(1);
            let id = format!("folder.{n}");
            let name = folder_name(&a, &b);
            // the folder takes the place of the app it was dropped on
            let mut order = ids.clone();
            if let Some(p) = order.iter().position(|x| *x == b) {
                order[p] = id.clone();
            }
            s.store.data.app_order = order;
            s.store.data.folders.push(crate::store::Folder { id, name, apps: vec![b, a.clone()] });
        }
        s.store.data.app_order.retain(|x| *x != a);
        s.store.save();
        crate::feedback::vibrate(12);
        push_apps(&ui, &s);
    }));
    shell.on_open_folder(with!(ui, st, |ui, s, id| {
        let cat = catalog();
        let Some(f) = live_folders(&s, &cat).into_iter().find(|f| f.id == id.as_str()) else { return };
        let apps: Vec<AppEntry> = f
            .apps
            .iter()
            .filter_map(|a| cat.iter().find(|(c, _, _, _)| c == a))
            .map(|(a, n, an, icon)| entry(&ui, &s, a, n, *an, icon.clone()))
            .collect();
        let g = ui.global::<Shell>();
        g.set_folder_id(f.id.into());
        g.set_folder_name(f.name.into());
        g.set_folder_apps(model(apps));
        g.set_folder_open(true);
    }));
    shell.on_rename_folder(with!(ui, st, |ui, s, id, name| {
        let name = name.trim();
        if let Some(f) = s.store.data.folders.iter_mut().find(|f| f.id == id.as_str()) {
            f.name = if name.is_empty() { "Folder".into() } else { name.to_string() };
            ui.global::<Shell>().set_folder_name(f.name.clone().into());
        }
        s.store.save();
        push_apps(&ui, &s);
    }));
    shell.on_folder_delete(with!(ui, st, |ui, s, fid| {
        let apps = s.store.data.folders.iter().find(|f| f.id == fid.as_str()).map(|f| f.apps.clone()).unwrap_or_default();
        s.store.data.folders.retain(|f| f.id != fid.as_str());
        match s.store.data.app_order.iter().position(|x| *x == fid.as_str()) {
            Some(p) => {
                s.store.data.app_order.splice(p..p + 1, apps);
            }
            None => s.store.data.app_order.extend(apps),
        }
        ui.global::<Shell>().set_folder_open(false);
        s.store.save();
        push_apps(&ui, &s);
    }));
    shell.on_folder_remove(with!(ui, st, |ui, s, app| {
        let fid = ui.global::<Shell>().get_folder_id().to_string();
        let mut left = 0;
        if let Some(f) = s.store.data.folders.iter_mut().find(|f| f.id == fid) {
            f.apps.retain(|a| *a != app.as_str());
            left = f.apps.len();
        }
        // back on the home, right after the folder
        let pos = s.store.data.app_order.iter().position(|x| *x == fid).map(|p| p + 1).unwrap_or(s.store.data.app_order.len());
        s.store.data.app_order.insert(pos, app.to_string());
        if left < 2 {
            // one app left: the folder goes, the app takes its place
            let last = s.store.data.folders.iter().find(|f| f.id == fid).and_then(|f| f.apps.first().cloned());
            s.store.data.folders.retain(|f| f.id != fid);
            if let Some(p) = s.store.data.app_order.iter().position(|x| *x == fid) {
                match last {
                    Some(l) => s.store.data.app_order[p] = l,
                    None => {
                        s.store.data.app_order.remove(p);
                    }
                }
            }
            ui.global::<Shell>().set_folder_open(false);
        }
        s.store.save();
        push_apps(&ui, &s);
        if left >= 2 {
            drop(s);
            ui.global::<Shell>().invoke_open_folder(fid.into());
        }
    }));
    shell.on_pin(with!(ui, st, |ui, s, id| {
        if s.store.data.dock.len() < crate::store::DOCK_MAX && !s.store.data.dock.iter().any(|d| d == id.as_str()) {
            s.store.data.dock.push(id.to_string());
            s.store.save();
        }
        push_apps(&ui, &s);
    }));
    shell.on_dock_move(with!(ui, st, |ui, s, from, to| {
        let n = s.store.data.dock.len() as i32;
        if from < 0 || to < 0 || from >= n || to >= n || from == to {
            return;
        }
        let id = s.store.data.dock.remove(from as usize);
        s.store.data.dock.insert(to as usize, id);
        s.store.save();
        push_apps(&ui, &s);
    }));
    shell.on_unpin(with!(ui, st, |ui, s, id| {
        s.store.data.dock.retain(|d| d != id.as_str());
        if !s.store.data.app_order.iter().any(|o| o == id.as_str()) {
            s.store.data.app_order.push(id.to_string());
        }
        s.store.save();
        push_apps(&ui, &s);
    }));
    shell.on_app_info(with!(ui, st, |ui, s, id| {
        // Cheip apps: their own options and info page, over the home
        if SYSTEM_APPS.iter().any(|a| a.0 == id.as_str()) {
            drop(s);
            crate::ctl_appopts::show(&ui, id.as_str());
            return;
        }
        let Some((_, name, android, _)) = catalog().into_iter().find(|(a, _, _, _)| a == id.as_str()) else { return };
        let set = ui.global::<Settings>();
        set.set_info_id(id.clone());
        set.set_info_name(name.into());
        set.set_info_android(android);
        set.set_info_kind((if android { "Android app" } else if id.as_str().starts_with("linux.") { "Linux app" } else { "System app" }).into());
        set.set_info_glyph(glyph(&ui, &id));
        drop(s);
        let w = ui.window().size().to_logical(ui.window().scale_factor());
        ui.global::<Shell>().invoke_open_app("settings".into(), w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
        ui.global::<Settings>().invoke_open_page("appinfo".into());
    }));
    shell.on_uninstall(with!(ui, st, |ui, s, id| {
        if id.starts_with("web:") {
            crate::ctl_browser::remove_shortcut(id.as_str());
            s.store.data.dock.retain(|d| d != id.as_str());
            s.store.data.app_order.retain(|d| d != id.as_str());
            s.store.save();
            push_apps(&ui, &s);
            return;
        }
        let system = SYSTEM_APPS.iter().any(|(a, _, _)| *a == id.as_str());
        if system {
            // a Cheip app: off the home, back from the Store (Cheip tab)
            drop(s);
            if !FIXED_APPS.contains(&id.as_str()) {
                #[cfg(feature = "native")]
                crate::ctl_store::remove_system(&ui, id.as_str());
            }
        } else if s.live && id.starts_with("linux.") {
            drop(s);
            #[cfg(feature = "native")]
            crate::ctl_store::uninstall_linux(id.as_str());
        } else if s.live {
            // the real removal runs in the background with its own feedback
            drop(s);
            #[cfg(feature = "native")]
            crate::ctl_store::uninstall_android(id.as_str());
        } else {
            remove_demo_android(&id);
            s.store.data.app_order.retain(|o| o != id.as_str());
            s.store.data.dock.retain(|d| d != id.as_str());
            s.recents.retain(|r| r.id != id.as_str());
            s.store.save();
            push_apps(&ui, &s);
            push_recents(&ui, &s);
        }
        let set = ui.global::<Settings>();
        if set.get_info_id() == id {
            crate::ctl_settings::go(&ui, "");
            ui.global::<Shell>().set_app_open(false);
        }
    }));
    shell.on_power_action(|id| {
        match id.as_str() {
            // the dark screen with the wheel first, the helper off the UI
            // thread (it saves the boot files before the power goes)
            "off" | "reboot" => {
                let how = if id.as_str() == "off" { "off" } else { "reboot" };
                if let Some(ui) = ui_handle() {
                    ui.global::<Shell>().set_powering(how.into());
                }
                std::thread::spawn(move || { sys::helper(&["power", how]); });
            }
            _ => on_key(crate::keys::Key::Power),
        }
    });
    shell.on_unlock(with!(ui, st, |ui, _s| {
        ui.global::<Shell>().set_screen(ScreenId::Home);
        if ui.global::<Sys>().get_snd_lock() && ui.global::<Sys>().get_ringer() == 0 {
            play_system(crate::feedback::Sound::Unlock, 0.4);
        }
    }));
    shell.on_search(with!(ui, st, |ui, s, q| {
        s.search = q.to_string();
        push_apps(&ui, &s);
    }));
    shell.on_refresh_mem(with!(ui, st, |ui, s| { crate::ctl_mem::refresh(&ui, &s); }));
    shell.on_close_recent(with!(ui, st, |ui, s, id| {
        if let Some(r) = s.recents.iter().find(|r| r.id == id.as_str()) {
            crate::ctl_mem::closed(&[(r.id.clone(), r.android)], s.live);
        }
        // closing the player app stops the sound and takes it out of the shade
        if matches!(id.as_str(), "music" | "radio") && !s.recents.iter().any(|r| r.id != id.as_str() && matches!(r.id.as_str(), "music" | "radio")) {
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
                if let Some(ui) = w.upgrade() {
                    ui.global::<crate::Audio>().invoke_stop();
                }
            });
        }
        // Closing from the recent apps ends the app and frees its memory
        #[cfg(feature = "native")]
        if s.live {
            if s.recents.iter().any(|r| r.id == id.as_str() && r.android) {
                let last = !s.recents.iter().any(|r| r.android && r.id != id.as_str());
                crate::ctl_wl::stop_android_apps(vec![id.to_string()], last);
            } else {
                crate::ctl_wl::kill_app(id.as_str());
            }
        }
        s.recents.retain(|r| r.id != id.as_str());
        SHOTS.with(|m| m.borrow_mut().remove(id.as_str()));
        push_recents(&ui, &s);
        push_apps(&ui, &s);
    }));
    shell.on_close_all(with!(ui, st, |ui, s| {
        let gone: Vec<(String, bool)> = s.recents.iter().map(|r| (r.id.clone(), r.android)).collect();
        crate::ctl_mem::closed(&gone, s.live);
        if s.recents.iter().any(|r| matches!(r.id.as_str(), "music" | "radio")) {
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
                if let Some(ui) = w.upgrade() {
                    ui.global::<crate::Audio>().invoke_stop();
                }
            });
        }
        #[cfg(feature = "native")]
        if s.live {
            let android: Vec<String> = s.recents.iter().filter(|r| r.android).map(|r| r.id.clone()).collect();
            if !android.is_empty() {
                crate::ctl_wl::stop_android_apps(android, true);
            }
            for r in s.recents.iter().filter(|r| !r.android) {
                crate::ctl_wl::kill_app(&r.id);
            }
        }
        s.recents.clear();
        SHOTS.with(|m| m.borrow_mut().clear());
        push_recents(&ui, &s);
        push_apps(&ui, &s);
        ui.global::<Shell>().set_screen(ScreenId::Home);
    }));

    // Calendario
    let calg = ui.global::<Cal>();
    calg.on_prev_month(with!(ui, st, |ui, s| {
        (s.cal_year, s.cal_month) = cal::shift_month(s.cal_year, s.cal_month, -1);
        s.cal_sel = 1;
        push_calendar(&ui, &s);
    }));
    calg.on_next_month(with!(ui, st, |ui, s| {
        (s.cal_year, s.cal_month) = cal::shift_month(s.cal_year, s.cal_month, 1);
        s.cal_sel = 1;
        push_calendar(&ui, &s);
    }));
    calg.on_select(with!(ui, st, |ui, s, d| {
        s.cal_sel = d.max(1) as u32;
        push_calendar(&ui, &s);
    }));
    calg.on_today(with!(ui, st, |ui, s| {
        s.cal_year = s.today.year();
        s.cal_month = s.today.month();
        s.cal_sel = s.today.day();
        push_calendar(&ui, &s);
    }));
    calg.on_save_event(with!(ui, st, |ui, s, id, time, title, remind| {
        let title = title.trim().to_string();
        if title.is_empty() {
            drop(s);
            toast(&ui, "Give the event a title");
            return;
        }
        let r = REMIND_MINUTES[remind.clamp(0, 3) as usize];
        let time = cal::normalize_time(&time);
        if id < 0 {
            let date = cal::iso(s.cal_year, s.cal_month, s.cal_sel);
            s.store.add_event_full(&date, &time, &title, r);
            s.store.data.prefs.insert("cal_remind".into(), remind.clamp(0, 3).to_string());
        } else {
            s.store.update_event(id as i64, &time, &title, r);
        }
        s.store.save();
        push_calendar(&ui, &s);
    }));
    calg.on_delete_event(with!(ui, st, |ui, s, id| {
        if s.store.delete_event(id as i64) {
            s.store.save();
            push_calendar(&ui, &s);
            drop(s);
            toast(&ui, "Event deleted");
        }
    }));
    calg.on_add_event(with!(ui, st, |ui, s, time, title| {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let date = cal::iso(s.cal_year, s.cal_month, s.cal_sel);
        s.store.add_event(&date, &cal::normalize_time(&time), &title);
        s.store.save();
        push_calendar(&ui, &s);
    }));

    // Calcolatrice
    {
        let calc = std::rc::Rc::new(std::cell::RefCell::new(crate::calc::Calc::default()));
        let w = ui.as_weak();
        ui.global::<Calc>().on_key(move |k| {
            let Some(ui) = w.upgrade() else { return };
            let mut c = calc.borrow_mut();
            c.key(&k);
            let g = ui.global::<Calc>();
            g.set_expr(c.expr.clone().into());
            g.set_result(c.result.clone().into());
            if ui.global::<Sys>().get_kbd_vibrate() {
                crate::feedback::vibrate(7);
            }
        });
    }

    // Note
    let notes = ui.global::<Notes>();
    notes.on_set_filter(with!(ui, st, |ui, s, f| {
        s.note_filter = f;
        push_notes(&ui, &s);
    }));
    notes.on_save(with!(ui, st, |ui, s, id, title, body| {
        let title = if title.trim().is_empty() { SharedString::from("Untitled") } else { title };
        s.store.upsert_note(id, &title, &body, Local::now().timestamp());
        s.store.save();
        push_notes(&ui, &s);
    }));
    notes.on_toggle_pin(with!(ui, st, |ui, s, id| {
        s.store.toggle_pin(id);
        s.store.save();
        push_notes(&ui, &s);
    }));
    notes.on_remove(with!(ui, st, |ui, s, id| {
        s.store.remove_note(id);
        s.store.save();
        push_notes(&ui, &s);
    }));
    notes.on_open(with!(ui, st, |ui, s, id| {
        push_open_note(&ui, &s, id);
    }));
    {
        let w = ui.as_weak();
        let st2 = st.clone();
        notes.on_new_list(move || {
            let Some(ui) = w.upgrade() else { return -1 };
            let mut s = st2.borrow_mut();
            let id = s.store.new_checklist(Local::now().timestamp());
            s.store.save();
            push_open_note(&ui, &s, id);
            push_notes(&ui, &s);
            id
        });
    }
    notes.on_set_title(with!(ui, st, |ui, s, id, title| {
        s.store.set_note_title(id, title.trim(), Local::now().timestamp());
        s.store.save();
        push_notes(&ui, &s);
    }));
    notes.on_add_item(with!(ui, st, |ui, s, id, text| {
        s.store.check_add(id, &text, Local::now().timestamp());
        s.store.save();
        push_open_note(&ui, &s, id);
        push_notes(&ui, &s);
    }));
    notes.on_toggle_item(with!(ui, st, |ui, s, id, idx| {
        s.store.check_toggle(id, idx.max(0) as usize, Local::now().timestamp());
        s.store.save();
        push_open_note(&ui, &s, id);
        push_notes(&ui, &s);
    }));
    notes.on_edit_item(with!(ui, st, |ui, s, id, idx, text| {
        let same = s.store.note(id).and_then(|n| n.items.get(idx.max(0) as usize)).is_some_and(|c| c.text == text.trim());
        if same {
            return;
        }
        s.store.check_edit(id, idx.max(0) as usize, &text, Local::now().timestamp());
        s.store.save();
        push_open_note(&ui, &s, id);
        push_notes(&ui, &s);
    }));
    notes.on_delete_item(with!(ui, st, |ui, s, id, idx| {
        s.store.check_remove(id, idx.max(0) as usize, Local::now().timestamp());
        s.store.save();
        push_open_note(&ui, &s, id);
        push_notes(&ui, &s);
    }));
    notes.on_close_list(with!(ui, st, |ui, s, id| {
        let empty = s.store.note(id).is_some_and(|n| n.title.trim().is_empty() && n.items.is_empty());
        if empty {
            s.store.remove_note(id);
        } else if s.store.note(id).is_some_and(|n| n.title.trim().is_empty()) {
            s.store.set_note_title(id, "Checklist", Local::now().timestamp());
        }
        s.store.save();
        push_notes(&ui, &s);
    }));

    // Camera: the sensors libcamera can drive (none on the Lumias in mainline)
    #[cfg(feature = "native")]
    if live && crate::ctl_camera_helper::available() {
        crate::ctl_camera_helper::wire(ui);
    } else {
        crate::ctl_camera::wire(ui, live);
    }
    #[cfg(not(feature = "native"))]
    ui.global::<Cam>().set_available(false);

    crate::ctl_comm::wire(ui, &st);
    crate::ctl_comm::wire_sim(ui);
    crate::ctl_web::wire(ui, &st);
    crate::ctl_files::wire(ui, &st);
    crate::ctl_settings::wire(ui, &st);
    crate::ctl_files::wire_apk(ui, &st);
    crate::ctl_style::wire(ui, &st);
    crate::ctl_clock::wire(ui, &st);
    crate::ctl_detox::wire(ui, &st);
    crate::ctl_share::wire(ui, &st);
    crate::ctl_games::wire(ui, &st);
    crate::ctl_appopts::wire(ui, &st);
    crate::ctl_weather::wire(ui, &st);
    #[cfg(not(target_arch = "wasm32"))]
    if live {
        crate::ctl_remote::wire(ui, &st);
    }
    #[cfg(feature = "native")]
    crate::ctl_mail::wire(ui, &st);
    #[cfg(feature = "native")]
    crate::ctl_novagram::wire(ui);
    #[cfg(feature = "native")]
    crate::ctl_maps::wire(ui);
    #[cfg(feature = "native")]
    crate::ctl_code::wire(ui);
    crate::ctl_audio::wire(ui, &st);
    #[cfg(feature = "native")]
    crate::ctl_browser::wire(ui);
    #[cfg(feature = "native")]
    crate::ctl_pick::wire(ui);
    ui.global::<Sys>().on_standby_pick(|id| {
        let Some(ui) = ui_handle() else { return };
        let Some(st) = shared() else { return };
        {
            let Ok(mut s) = st.try_borrow_mut() else { return };
            let mut keep = standby_keep(&s);
            if matches!(id.as_str(), "phone" | "messages") {
                return;
            }
            if let Some(p) = keep.iter().position(|x| x.as_str() == id.as_str()) {
                keep.remove(p);
            } else {
                keep.push(id.to_string());
            }
            s.store.data.prefs.insert("standby_keep".into(), keep.join(","));
            s.store.save();
        }
        push_standby(&ui);
    });
    push_standby(ui);
    crate::ctl_battery::start();
    // device tree settings on test (deep sleep, graphics overclock): ten
    // minutes up and they are kept; and a read only scan of the I2C buses
    // for the phone report (where the light sensor sits)
    if st.borrow().live {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(40));
            sys::helper(&["i2cscan"]);
            let pending = ["ds-booted", "oc-gpu-booted"].iter().any(|f| std::path::Path::new(&format!("/var/lib/cheip/{f}")).exists());
            if pending {
                std::thread::sleep(std::time::Duration::from_secs(560));
                sys::helper(&["stable"]);
            }
        });
    }
    {
        let s = st.borrow();
        let h24 = s.store.data.prefs.get("h24").map(|v| v == "1").unwrap_or(true);
        set_h24(h24);
        ui.global::<Sys>().set_h24_on(h24);
        let size = s.store.data.prefs.get("display_size").and_then(|v| v.parse().ok()).unwrap_or(1);
        // the saved display size, and whether this is a phone or a tablet
        apply_display_size(ui, size);
        let timeout = s.store.data.prefs.get("screen_timeout").and_then(|v| v.parse().ok()).unwrap_or(1);
        ui.global::<Sys>().set_screen_timeout(timeout);
        if s.store.data.prefs.get("noanim").map(|v| v == "1").unwrap_or(false) {
            set_lite_pref(ui, true);
        }
        ui.global::<Style>().set_labels(s.store.data.prefs.get("labels").map(|v| v == "1").unwrap_or(false));
        // Battery Saver as the system left it (it survives a reboot)
        let saver = s.live && sys::saver_on();
        drop(s);
        if let Ok(mut s) = st.try_borrow_mut() {
            if let Some(t) = s.toggles.iter_mut().find(|t| t.id == "eco") {
                t.on = saver;
            }
            // 0.6.12: the new tiles join an arranged shade once
            if !s.store.data.prefs.contains_key("qs_612") {
                if let Some(v) = s.store.data.prefs.get("qs_tiles").cloned() {
                    let mut v: Vec<String> = v.split(',').map(String::from).collect();
                    for id in ["rot", "abright", "detox"] {
                        if !v.iter().any(|x| x == id) {
                            v.push(id.into());
                        }
                    }
                    s.store.data.prefs.insert("qs_tiles".into(), v.join(","));
                }
                s.store.data.prefs.insert("qs_612".into(), "1".into());
                s.store.save();
            }
        }
        ui.global::<Sys>().set_eco_on(saver);
        let s = st.borrow();
        if let Some(c) = s.store.data.prefs.get("weather_city") {
            ui.global::<Sys>().set_weather_city(c.clone().into());
            if let Ok(mut g) = WEATHER_CITY.lock() { *g = c.clone(); }
        }
        for (k, v) in s.store.data.prefs.iter() {
            if let (Some(name), Ok(v)) = (k.strip_prefix("p_"), v.parse::<i32>()) {
                set_pref_ui(ui, name, v);
            }
        }
        // Sound mode, ringtone, volume and brightness as you left them
        let sysg = ui.global::<Sys>();
        let pf = |k: &str| s.store.data.prefs.get(k).and_then(|v| v.parse::<f32>().ok());
        if let Some(r) = pf("ringer") {
            sysg.set_ringer(r as i32);
        }
        if let Some(v) = pf("alarm_vol") {
            sysg.set_alarm_volume((v as f32 / 100.0).clamp(0.05, 1.0));
        }
        if let Some(v) = pf("alarm_tone") {
            sysg.set_alarm_tone((v as i32).clamp(0, 2));
        }
        if let Some(r) = pf("ringtone") {
            sysg.set_ringtone(r as i32);
        }
        if let Some(v) = pf("volume") {
            sysg.set_volume(v);
        }
        sysg.set_w_hero(pf("w_hero").map(|v| v > 0.5).unwrap_or(false));
        if let Some(v) = s.store.data.prefs.get("hero_items") {
            sysg.set_hero_items(model(v.split(',').filter(|x| !x.is_empty()).map(SharedString::from).collect()));
        }
        let rot = pf("autorotate").map(|v| v > 0.5).unwrap_or(false);
        sysg.set_auto_rotate(rot);
        if rot && s.live {
            crate::ctl_rotate::apply(ui, true);
        }
        let ab = pf("autobright").map(|v| v > 0.5).unwrap_or(false);
        sysg.set_auto_bright(ab);
        sysg.set_has_light(crate::system::has_light_sensor());
        if ab && s.live {
            crate::ctl_bright::apply(ui, true);
        }
        // media starts where the single volume was before 0.6.12
        sysg.set_media_volume(pf("media_volume").or(pf("volume")).unwrap_or(0.6));
        LIVE_AUDIO.with(|l| l.set(s.live));
        apply_volumes(&ui);
        if let Some(b) = pf("brightness") {
            sysg.set_brightness(b);
            if s.live {
                sys::set_brightness(b);
            }
        }
        let saved: Vec<(String, bool)> = ["dnd", "bt", "dati", "airplane", "gps"]
            .iter()
            .filter_map(|t| s.store.data.prefs.get(&format!("t_{t}")).map(|v| (t.to_string(), v == "1")))
            .collect();
        let live = s.live;
        drop(s);
        if let Ok(mut s) = st.try_borrow_mut() {
            for (id, on) in &saved {
                if let Some(t) = s.toggles.iter_mut().find(|t| t.id == id.as_str()) {
                    t.on = *on;
                }
            }
            push_toggles(ui, &s);
        }
        if live {
            for (id, on) in saved {
                match id.as_str() {
                    "bt" => sys::radio("bluetooth", on),
                    "dati" => sys::radio("wwan", on),
                    "airplane" if on => {
                        crate::modem::AIRPLANE.store(true, std::sync::atomic::Ordering::Relaxed);
                        sys::radio("all", false)
                    }
                    "gps" if on => {
                        std::thread::spawn(|| {
                            // the modem comes up a while after the shell
                            for _ in 0..20 {
                                if crate::modem::set_location(true) {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_secs(15));
                            }
                        });
                    }
                    _ => {}
                }
            }
            // Sound output follows the Bluetooth headphones: they reconnect on
            // their own once trusted, so check every 15 s (bluetoothctl is cheap)
            std::thread::spawn(|| loop {
                sys::audio_route();
                std::thread::sleep(std::time::Duration::from_secs(15));
            });
        }
        let _ = size; // display size option removed: the default scale stays
    }
    st
}

/// Timer di sistema: orologio ogni secondo, hardware ogni 5, modem in ctl_comm
pub fn start_timers(ui: &AppWindow, st: &Shared) -> Vec<slint::Timer> {
    let clock = slint::Timer::default();
    let w = ui.as_weak();
    let live_t = st.borrow().live;
    clock.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(1), move || {
        if let Some(ui) = w.upgrade() {
            // screen off: the clock once every 20 s (alarms and reminders
            // keep their own timers), nothing to draw in between
            thread_local! { static OFF_TICK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
            if ui.global::<Shell>().get_screen_off() && live_t {
                let n = OFF_TICK.with(|t| { let n = t.get().wrapping_add(1); t.set(n); n });
                if n % 20 != 0 {
                    return;
                }
            }
            if live_t {
                screen_timeout_tick(&ui);
                // calendar reminders: twice a minute is on time and costs nothing
                thread_local! { static TICK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
                if TICK.with(|t| { let n = t.get().wrapping_add(1); t.set(n); n % 20 == 1 }) || ui.global::<Shell>().get_screen_off() {
                    calendar_reminders(&ui);
                }
            }
            push_clock(&ui, Local::now().naive_local());
            // Night Light on its schedule: checked every 30 s
            thread_local! { static NL: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
            if NL.with(|t| { let n = t.get().wrapping_add(1); t.set(n); n % 30 == 1 }) {
                update_night(&ui);
            }
            // frame rate overlay: the renderer's own measure (every 120 frames)
            let on = shared().map(|st| st.borrow().store.data.prefs.get("fps").map(|v| v == "1").unwrap_or(false)).unwrap_or(false);
            let sys = ui.global::<Sys>();
            sys.set_show_fps(on);
            if on {
                let run = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
                let r = std::fs::read_to_string(run.join("cheip-renderer.txt")).or_else(|_| std::fs::read_to_string("/run/cheip-renderer.txt")).unwrap_or_default();
                let renderer = if std::env::var("CHEIP_RENDERER").map(|v| v == "software").unwrap_or(false) {
                    "CPU".to_string()
                } else if r.starts_with("skia") {
                    "Skia".to_string()
                } else {
                    "FemtoVG".to_string()
                };
                let f = std::fs::read_to_string(run.join("cheip-frames.txt")).or_else(|_| std::fs::read_to_string("/run/cheip-frames.txt")).unwrap_or_default();
                let ms: Option<f64> = f.split("interval ").nth(1).and_then(|t| t.split(' ').next()).and_then(|v| v.parse().ok());
                let cpu: Option<f64> = f.split("cpu ").nth(1).and_then(|t| t.split(' ').next()).and_then(|v| v.parse().ok());
                sys.set_fps_text(match ms {
                    Some(ms) if ms > 0.0 => format!("{} · {:.0} fps · cpu {:.0} ms", renderer, 1000.0 / ms, cpu.unwrap_or(0.0)).into(),
                    _ => format!("{renderer} · move something").into(),
                });
            }
        }
    });
    let hw = slint::Timer::default();
    let w = ui.as_weak();
    let live = st.borrow().live;
    if live { start_hw_thread(); }
    if live { hw.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(5), move || {
        if let Some(ui) = w.upgrade() {
            thread_local! { static HW_OFF: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
            if ui.global::<Shell>().get_screen_off() && HW_OFF.with(|t| { let n = t.get().wrapping_add(1); t.set(n); n % 6 != 0 }) {
                return;
            }
            push_hw(&ui);
        }
    }); }
    let plug = slint::Timer::default();
    if live {
        start_plug_watch();
        let w = ui.as_weak();
        plug.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(250), move || {
            if let Some(ui) = w.upgrade() {
                thread_local! { static PL_OFF: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
                if ui.global::<Shell>().get_screen_off() && PL_OFF.with(|t| { let n = t.get().wrapping_add(1); t.set(n); n % 4 != 0 }) {
                    return;
                }
                check_plug(&ui);
            }
        });
    }
    // OTA: look for an update 2 minutes after boot, then every 6 hours
    let ota = slint::Timer::default();
    if live {
        let w = ui.as_weak();
        let n = std::cell::Cell::new(0u32);
        ota.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(120), move || {
            let k = n.get();
            n.set(k + 1);
            if k % 180 == 0 {
                if let Some(ui) = w.upgrade() {
                    if !ui.global::<Sys>().get_update_ready() && ui.global::<Sys>().get_update_progress() < 0.0 {
                        check_update(&ui, true);
                    }
                }
            }
        });
    }
    let mut v = vec![clock, hw, plug, ota];
    v.extend(crate::ctl_comm::timers(ui, st));
    v.push(crate::ctl_files::timer(ui, st));
    #[cfg(feature = "native")]
    v.push(crate::ctl_sleep::timer(ui, st));
    v
}


thread_local! {
    static CLIPS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The newest text of the keyboard's clipboard
pub fn clip_latest() -> Option<String> {
    CLIPS.with(|c| c.borrow().first().cloned())
}

/// A text copied (Copy or Cut in a field): first in the keyboard's
/// clipboard, the same text only once, five at most
pub fn clip_copied(t: &str) {
    let t = t.trim_end_matches('\0').to_string();
    if t.trim().is_empty() {
        return;
    }
    let list = CLIPS.with(|c| {
        let mut c = c.borrow_mut();
        c.retain(|x| *x != t);
        c.insert(0, t);
        c.truncate(5);
        c.clone()
    });
    // the backend calls this from inside a key event: update after it
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui_handle() {
            let v: Vec<slint::SharedString> = list.iter().map(|s| s.as_str().into()).collect();
            ui.global::<Kbd>().set_clips(slint::ModelRc::new(slint::VecModel::from(v)));
        }
    });
}
