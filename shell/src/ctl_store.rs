//! Cheip Store: Android apps from a curated F-Droid list (catalog built by the
//! site workflow, scripts/store-catalog.py), the system apps that can be
//! removed and put back, the Linux apps for touch.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;

use serde::Deserialize;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::controller::{self, removed, FIXED_APPS, REMOVED, SYSTEM_APPS};
use crate::{AppWindow, StoreG, StoreItem};

const CATALOG: &str = "https://cheipstudio-cmyk.github.io/cheip-os/store/catalog.json";

#[derive(Deserialize, Clone, Default)]
struct App {
    id: String,
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    size: u64,
    apk: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    license: String,
    #[serde(default)]
    shots: Vec<String>,
    /// Android versionCode of the catalog's APK (updates: newer than installed)
    #[serde(default)]
    code: u64,
}

#[derive(Deserialize, Clone, Default)]
struct Catalog {
    apps: Vec<App>,
}

#[derive(Default)]
struct St {
    cat: Catalog,
    /// package -> (status text, progress 0..1)
    busy: HashMap<String, (String, f32)>,
    icons: HashMap<String, Image>,
    loaded: bool,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
}

fn dir() -> PathBuf {
    let d = crate::media::cache_dir().join("store");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// versionCode of every installed Android app, read from Android when it
/// runs and kept on the card (Android sleeps most of the time)
static CODES: std::sync::Mutex<Option<HashMap<String, u64>>> = std::sync::Mutex::new(None);

fn codes() -> HashMap<String, u64> {
    let mut g = CODES.lock().unwrap();
    if g.is_none() {
        let mut m = HashMap::new();
        if let Ok(t) = std::fs::read_to_string(dir().join("codes.txt")) {
            for l in t.lines() {
                if let Some((k, v)) = l.split_once(' ') {
                    if let Ok(v) = v.parse() {
                        m.insert(k.to_string(), v);
                    }
                }
            }
        }
        *g = Some(m);
    }
    g.clone().unwrap_or_default()
}

/// Ask Android for the installed versions (only when it is up: never wakes it)
fn read_codes() -> bool {
    let Some(t) = crate::system::helper_out(&["android", "pkgs"]) else { return false };
    let mut m = HashMap::new();
    for l in t.lines() {
        let Some(rest) = l.trim().strip_prefix("package:") else { continue };
        let mut it = rest.split_whitespace();
        let Some(pkg) = it.next() else { continue };
        let code = it.find_map(|w| w.strip_prefix("versionCode:")).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        m.insert(pkg.to_string(), code);
    }
    if m.is_empty() {
        return false;
    }
    let txt: String = m.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
    let _ = std::fs::write(dir().join("codes.txt"), txt);
    *CODES.lock().unwrap() = Some(m);
    true
}

fn has_update(a: &App, inst: &[String], codes: &HashMap<String, u64>) -> bool {
    a.code > 0 && inst.contains(&a.id) && codes.get(&a.id).is_some_and(|c| *c > 0 && a.code > *c)
}

/// One install at a time (1 GB of RAM): Install, Update and Update all queue here
static QUEUE: std::sync::Mutex<std::collections::VecDeque<App>> = std::sync::Mutex::new(std::collections::VecDeque::new());
static WORKER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn enqueue(app: App) {
    {
        let mut q = QUEUE.lock().unwrap();
        if q.iter().any(|a| a.id == app.id) {
            return;
        }
        set_busy(&app.id, Some(("Waiting…".into(), 0.0)));
        q.push_back(app);
    }
    if WORKER.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        let next = {
            let mut q = QUEUE.lock().unwrap();
            let n = q.pop_front();
            if n.is_none() {
                WORKER.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            n
        };
        let Some(app) = next else { break };
        install_blocking(app);
    });
}

fn size_text(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.0} MB", b as f64 / 1048576.0)
    } else {
        format!("{} KB", (b / 1024).max(1))
    }
}

fn installed_android() -> Vec<String> {
    crate::system::android_apps().into_iter().map(|(p, _, _)| p).collect()
}

/// Load the removed system apps from prefs (call at start)
pub fn load_prefs(prefs: &std::collections::BTreeMap<String, String>) {
    if let (Some(v), Ok(mut o)) = (prefs.get("optional_on"), controller::OPTIONAL_ON.lock()) {
        *o = v.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
    }
    if let Some(v) = prefs.get("removed_apps") {
        if let Ok(mut r) = REMOVED.lock() {
            // a built-in app removed by an older version comes back (Clock)
            *r = v.split(',').filter(|s| !s.is_empty() && !FIXED_APPS.contains(s)).map(String::from).collect();
        }
    }
}

/// The Android app catalog (F-Droid apps run in Waydroid)
const ANDROID_CATALOG: bool = true;

pub fn push(ui: &AppWindow) {
    let g = ui.global::<StoreG>();
    let inst = if ANDROID_CATALOG { installed_android() } else { Vec::new() };
    let codes = codes();
    ST.with(|st| {
        let st = st.borrow();
        let apps: Vec<StoreItem> = st
            .cat
            .apps
            .iter()
            .map(|a| {
                let (action, busy, progress) = match st.busy.get(&a.id) {
                    Some((t, p)) => (t.clone(), true, *p),
                    None if has_update(a, &inst, &codes) => ("Update".to_string(), false, 0.0),
                    None if inst.contains(&a.id) => ("Open".to_string(), false, 0.0),
                    None => ("Install".to_string(), false, 0.0),
                };
                let icon = st.icons.get(&a.id).cloned();
                StoreItem {
                    id: a.id.clone().into(),
                    glyph: SharedString::default(),
                    name: a.name.clone().into(),
                    summary: a.summary.clone().into(),
                    category: a.category.clone().into(),
                    version: a.version.clone().into(),
                    size: size_text(a.size).into(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    action: action.into(),
                    busy,
                    progress,
                    fixed: false,
                }
            })
            .collect();
        // grouped by category (one heading each), in the catalog's order
        let mut apps = apps;
        let order: Vec<String> = {
            let mut o: Vec<String> = Vec::new();
            for a in &apps {
                if !o.contains(&a.category.to_string()) {
                    o.push(a.category.to_string());
                }
            }
            o
        };
        apps.sort_by_key(|a| order.iter().position(|c| c.as_str() == a.category.as_str()).unwrap_or(usize::MAX));
        // updates: installed apps with a newer version in the catalog (and
        // the ones updating right now, so the page keeps their progress)
        let ups: Vec<StoreItem> = apps
            .iter()
            .filter(|a| a.action.as_str() == "Update" || (a.busy && st.cat.apps.iter().any(|c| c.id == a.id.as_str() && has_update(c, &inst, &codes))))
            .cloned()
            .collect();
        g.set_updates(ModelRc::new(VecModel::from(ups)));
        // Linux apps: curated, from the system's repositories
        let ic = ui.global::<crate::Icons>();
        let glyph_for = |pkg: &str| match pkg {
            "amberol" => ic.get_music_f(),
            "foliate" => ic.get_doc_f(),
            "tuba" => ic.get_message_f(),
            "dialect" => ic.get_language_f(),
            "gnome-text-editor" => ic.get_edit_f(),
            "gnome-console" => ic.get_code_f(),
            "gnome-chess" => ic.get_star_f(),
            "loupe" => ic.get_picture_f(),
            "gnome-weather" => ic.get_sun_f(),
            "gnome-sudoku" => ic.get_keypad_f(),
            "gnome-mines" => ic.get_flag_f(),
            "warp" => ic.get_send_f(),
            "flare" | "dino" => ic.get_message_f(),
            "komikku" => ic.get_doc_f(),
            "solanum" => ic.get_timer_f(),
            _ => ic.get_code_f(),
        };
        let linux: Vec<StoreItem> = crate::linux_apps::CURATED
            .iter()
            .filter(|c| !c.hidden || crate::linux_apps::installed(c))
            .map(|c| {
                let id = crate::linux_apps::shell_id(c.pkg);
                let inst = crate::linux_apps::installed(c);
                let (action, busy, progress) = match st.busy.get(&id) {
                    Some((t, p)) => (t.clone(), true, *p),
                    None if inst => ("Open".to_string(), false, 0.0),
                    None => ("Install".to_string(), false, 0.0),
                };
                let icon = if inst { crate::linux_apps::icon(c).and_then(|p| slint::Image::load_from_path(&p).ok()) } else { None };
                StoreItem {
                    id: id.into(),
                    glyph: glyph_for(c.pkg),
                    name: c.name.into(),
                    summary: c.summary.into(),
                    category: c.category.into(),
                    version: SharedString::default(),
                    size: SharedString::default(),
                    has_icon: icon.is_some(),
                    icon: icon.unwrap_or_default(),
                    action: action.into(),
                    busy,
                    progress,
                    fixed: false,
                }
            })
            .collect();
        g.set_linux(ModelRc::new(VecModel::from(linux.clone())));
        // the open app page follows its row (progress, Open after install)
        if g.get_detail_open() {
            let cur = g.get_detail().id.to_string();
            if let Some(it) = apps.iter().chain(linux.iter()).find(|a| a.id.as_str() == cur) {
                g.set_detail(it.clone());
            }
        }
        g.set_apps(ModelRc::new(VecModel::from(apps)));
    });
    // Cheip apps: the ones not on the phone first (to add), then the rest.
    // Each has its own version; its update comes with Cheip OS
    let sys = ui.global::<crate::Sys>();
    let os_busy = sys.get_update_progress() >= 0.0;
    let os_p = sys.get_update_progress().max(0.0);
    let mut order: Vec<&(&str, &str, bool)> = SYSTEM_APPS.iter().filter(|a| removed(a.0)).collect();
    order.extend(SYSTEM_APPS.iter().filter(|a| !removed(a.0)));
    let system: Vec<StoreItem> = order.into_iter().filter(|a| controller::supported(a.0)).map(|(id, name, _)| sys_item(ui, id, name, os_busy, os_p)).collect();
    // their updates on the Updates page too, after the Android ones
    let mut ups: Vec<StoreItem> = g.get_updates().iter().collect();
    ups.extend(system.iter().filter(|a| a.action.as_str() == "Update" || (a.busy && crate::appinfo::update(&a.id[4..]).is_some())).cloned());
    g.set_updates(ModelRc::new(VecModel::from(ups)));
    if g.get_detail_open() {
        let cur = g.get_detail().id.to_string();
        if let Some(it) = system.iter().find(|a| a.id.as_str() == cur) {
            g.set_detail(it.clone());
        }
    }
    // search: Android, System and Linux apps together
    let q = g.get_query().to_lowercase();
    let hit = |a: &StoreItem| q.is_empty() || a.name.to_lowercase().contains(&q) || a.summary.to_lowercase().contains(&q) || a.category.to_lowercase().contains(&q);
    let results: Vec<StoreItem> = g.get_apps().iter().chain(system.iter().cloned()).chain(g.get_linux().iter()).filter(|a| hit(a)).collect();
    g.set_results(ModelRc::new(VecModel::from(results)));
    g.set_system(ModelRc::new(VecModel::from(system)));
}

/// One Cheip app as a Store row: Open, Install (not on the phone) or Update
fn sys_item(ui: &AppWindow, id: &str, name: &str, os_busy: bool, os_p: f32) -> StoreItem {
    let info = crate::appinfo::local(id);
    let up = crate::appinfo::update(id);
    let gone = removed(id);
    let (action, busy, progress) = if gone {
        ("Install", false, 0.0)
    } else if up.is_some() && os_busy {
        (if controller::apps_release() { "Updating" } else { "Updating with Cheip OS" }, true, os_p)
    } else if up.is_some() {
        ("Update", false, 0.0)
    } else {
        ("Open", false, 0.0)
    };
    let summary = info.about.split(". ").next().unwrap_or("").trim_end_matches('.').to_string();
    StoreItem {
        id: format!("sys:{id}").into(),
        glyph: controller::glyph(ui, id),
        name: name.into(),
        summary: summary.into(),
        category: if controller::OPTIONAL_APPS.contains(&id) { "System app" } else { "System app  ·  built in" }.into(),
        version: info.version.clone().into(),
        size: format!("v{}", up.as_ref().map(|u| format!("{} → {}", info.version, u.version)).unwrap_or(info.version)).into(),
        icon: Image::default(),
        has_icon: false,
        action: action.into(),
        busy,
        progress,
        fixed: FIXED_APPS.contains(&id),
    }
}

/// Pictures of a Cheip app for its Store page: rendered from the shell itself
/// at build time (/usr/share/cheip/shots, or CHEIP_SHOTS in the previews)
fn sys_shots(id: &str) -> Vec<Image> {
    let dir = std::env::var("CHEIP_SHOTS").unwrap_or_else(|_| "/usr/share/cheip/shots".into());
    (0..4)
        .filter_map(|i| {
            ["jpg", "png"].iter().find_map(|e| {
                let p = std::path::Path::new(&dir).join(format!("{id}-{i}.{e}"));
                p.exists().then(|| Image::load_from_path(&p).ok()).flatten()
            })
        })
        .collect()
}

/// Store: Check for updates, from a Cheip app's options
pub fn check_now(ui: &AppWindow) {
    ST.with(|st| st.borrow_mut().loaded = false);
    refresh(ui);
    controller::check_os_update(ui);
}

fn with_ui(f: impl FnOnce(&AppWindow) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = controller::ui_handle() {
            f(&ui);
        }
    });
}

fn set_busy(id: &str, text: Option<(String, f32)>) {
    let id = id.to_string();
    with_ui(move |ui| {
        ST.with(|st| {
            let mut st = st.borrow_mut();
            match text {
                Some(t) => st.busy.insert(id, t),
                None => st.busy.remove(&id),
            };
        });
        push(ui);
    });
}

fn refresh(ui: &AppWindow) {
    push(ui);
    if !ANDROID_CATALOG {
        return;
    }
    let g = ui.global::<StoreG>();
    if ST.with(|s| s.borrow().loaded) {
        return;
    }
    g.set_loading(true);
    let online = crate::perms::allowed("store", "net");
    std::thread::spawn(move || {
        let cat: Option<Catalog> = if !online { None } else { ureq::get(CATALOG).timeout(std::time::Duration::from_secs(20)).call().ok().and_then(|r| r.into_json().ok()) };
        let Some(cat) = cat else {
            with_ui(|ui| {
                let g = ui.global::<StoreG>();
                g.set_loading(false);
                g.set_state("The Store needs the internet: connect to Wi-Fi".into());
            });
            return;
        };
        // icons, cached on the card
        let mut icons: Vec<(String, PathBuf)> = Vec::new();
        for a in &cat.apps {
            if a.icon.is_empty() {
                continue;
            }
            // v2: small PNGs from the site (the old F-Droid files could be WebP)
            let p = dir().join(format!("{}-v2.png", a.id));
            if !p.exists() {
                if let Ok(r) = ureq::get(&a.icon).timeout(std::time::Duration::from_secs(15)).call() {
                    let mut buf = Vec::new();
                    if r.into_reader().take(2 << 20).read_to_end(&mut buf).is_ok() {
                        let _ = std::fs::write(&p, &buf);
                    }
                }
            }
            if p.exists() {
                icons.push((a.id.clone(), p));
            }
        }
        with_ui(move |ui| {
            ST.with(|st| {
                let mut st = st.borrow_mut();
                st.cat = cat;
                st.loaded = true;
                for (id, p) in icons {
                    match Image::load_from_path(&p) {
                        Ok(img) => {
                            st.icons.insert(id, img);
                        }
                        // unreadable: fetched again next time
                        Err(_) => {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            });
            let g = ui.global::<StoreG>();
            g.set_loading(false);
            g.set_state("".into());
            push(ui);
        });
    });
}

/// Download an APK with progress, check it, install it in Android
/// Android is up when its session runs and it says it finished booting
fn android_booted() -> bool {
    crate::system::android_booted()
}

/// A Linux app from the Store: apk through the helper, progress from apk's
/// own progress lines, the app on the home when it is done
pub fn install_linux(pkg: &str) {
    let Some(c) = crate::linux_apps::CURATED.iter().find(|c| c.pkg == pkg) else { return };
    let id = crate::linux_apps::shell_id(c.pkg);
    let (pkg, name) = (c.pkg.to_string(), c.name.to_string());
    set_busy(&id, Some(("Downloading…".into(), 0.02)));
    controller::toast_any(&format!("Installing {name}"));
    controller::work_notif(&id, "store", &name, "Downloading…", Some(0.0));
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        // progress: apk writes "done/total" to the progress file
        let (done, id, name, pkg) = (done.clone(), id.clone(), name.clone(), pkg.clone());
        std::thread::spawn(move || {
            let f = crate::linux_apps::progress_file(&pkg);
            let _ = std::fs::remove_file(&f);
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(700));
                let t = std::fs::read_to_string(&f).unwrap_or_default();
                let p = t.lines().rev().find_map(|l| {
                    let (a, b) = l.trim().split_once('/')?;
                    let (a, b): (f32, f32) = (a.parse().ok()?, b.parse().ok()?);
                    (b > 0.0).then_some(a / b)
                });
                if let Some(p) = p {
                    let p = p.clamp(0.02, 0.98);
                    let text = if p < 0.9 { "Downloading…" } else { "Installing…" };
                    set_busy(&id, Some((text.into(), p)));
                    controller::work_notif(&id, "store", &name, text, Some(p));
                }
            }
        });
    }
    std::thread::spawn(move || {
        let ok = crate::system::helper(&["linux", "add", &pkg]);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        let ok = ok && crate::linux_apps::CURATED.iter().any(|c| c.pkg == pkg && crate::linux_apps::installed(c));
        set_busy(&id, None);
        if ok {
            controller::work_notif(&id, "store", &name, "Installed. Find it on the home screen", None);
            controller::toast_any(&format!("{name} installed"));
        } else {
            controller::work_notif(&id, "store", &name, "Install failed. Check the Wi-Fi and try again", None);
            controller::toast_any(&format!("{name}: install failed"));
        }
        with_ui(|ui| {
            if let Some(st) = controller::shared() {
                controller::push_apps(ui, &st.borrow());
            }
            push(ui);
        });
    });
}

pub fn uninstall_linux(id: &str) {
    let Some(c) = crate::linux_apps::by_id(id) else { return };
    let (id, pkg, name) = (id.to_string(), c.pkg.to_string(), c.name.to_string());
    set_busy(&id, Some(("Removing…".into(), 1.0)));
    controller::toast_any(&format!("Removing {name}"));
    #[cfg(feature = "native")]
    crate::ctl_wl::kill_app(&id);
    std::thread::spawn(move || {
        crate::system::helper(&["linux", "del", &pkg]);
        let gone = !crate::linux_apps::CURATED.iter().any(|c| c.pkg == pkg && crate::linux_apps::installed(c));
        // its private home goes with it (settings, logins, caches)
        if gone {
            if let Some(home) = std::env::var_os("HOME") {
                let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect();
                let _ = std::fs::remove_dir_all(std::path::Path::new(&home).join(".local/share/cheip-apps").join(name));
            }
        }
        controller::toast_any(&if gone { format!("{name} removed") } else { format!("Couldn't remove {name}, try again") });
        set_busy(&id, None);
        with_ui(move |ui| {
            if let Some(st) = controller::shared() {
                let mut s = st.borrow_mut();
                if gone {
                    s.store.data.app_order.retain(|o| *o != id);
                    s.store.data.dock.retain(|d| *d != id);
                    s.recents.retain(|r| r.id.as_str() != id);
                    s.store.save();
                }
                controller::push_apps(ui, &s);
                controller::push_recents(ui, &s);
            }
            push(ui);
        });
    });
}

/// Remove an Android app for real: wake Android, `pm uninstall` inside it,
/// check it is gone, drop its launcher entry and icon, then refresh the home
/// and the Store. Feedback at every step; a failure says so (0.5.2 called
/// `waydroid app remove` on a frozen container and nothing happened)
pub fn uninstall_android(pkg: &str) {
    let pkg = pkg.to_string();
    let name = crate::system::android_apps().into_iter().find(|(p, _, _)| *p == pkg).map(|(_, n, _)| n).unwrap_or_else(|| pkg.clone());
    set_busy(&pkg, Some(("Removing…".into(), 1.0)));
    controller::toast_any(&format!("Removing {name}"));
    std::thread::spawn(move || {
        let _awake = crate::ctl_wl::AndroidWork::begin();
        let present = || crate::system::helper(&["android", "has", &pkg]);
        crate::ctl_wl::ensure_android();
        let mut waited = 0;
        while !android_booted() && waited < 300 {
            std::thread::sleep(std::time::Duration::from_secs(5));
            waited += 5;
        }
        let mut gone = false;
        if android_booted() {
            for _ in 0..3 {
                crate::system::helper(&["android", "uninstall", &pkg]);
                if !present() {
                    gone = true;
                    break;
                }
                crate::system::run("waydroid", &["app", "remove", &pkg]);
                std::thread::sleep(std::time::Duration::from_secs(2));
                if !present() {
                    gone = true;
                    break;
                }
            }
        }
        if gone {
            // waydroid removes these only while its user service runs: do it here
            if let Some(home) = std::env::var_os("HOME") {
                let home = std::path::Path::new(&home);
                let _ = std::fs::remove_file(home.join(format!(".local/share/applications/waydroid.{pkg}.desktop")));
                let _ = std::fs::remove_file(home.join(format!(".local/share/waydroid/data/icons/{pkg}.png")));
            }
            let _ = std::fs::remove_file(dir().join(format!("{pkg}.apk")));
            controller::toast_any(&format!("{name} removed"));
        } else {
            controller::toast_any(&format!("Couldn't remove {name}. Android isn't responding, try again"));
        }
        set_busy(&pkg, None);
        with_ui(move |ui| {
            if let Some(st) = controller::shared() {
                let mut s = st.borrow_mut();
                if gone {
                    s.store.data.app_order.retain(|o| *o != pkg);
                    s.store.data.dock.retain(|d| *d != pkg);
                    s.recents.retain(|r| r.id.as_str() != pkg);
                    s.store.save();
                }
                controller::push_apps(ui, &s);
                controller::push_recents(ui, &s);
            }
            push(ui);
        });
    });
}

fn install(app: App) {
    enqueue(app);
}

fn install_blocking(app: App) {
    #[cfg(feature = "native")]
    let _awake = crate::ctl_wl::AndroidWork::begin();
    let updating = installed_android().contains(&app.id);
    {
        let id = app.id.clone();
        let key = format!("install:{id}");
        let name = app.name.clone();
        let note = |text: &str, p: Option<f32>| controller::work_notif(&key, "store", &name, text, p);
        set_busy(&id, Some(("Downloading…".into(), 0.0)));
        note("Downloading…", Some(0.0));
        controller::toast_any(&format!("Downloading {name}"));
        let path = dir().join(format!("{id}.apk"));
        let ok = (|| -> Option<()> {
            let r = ureq::get(&app.apk).timeout(std::time::Duration::from_secs(600)).call().ok()?;
            let total = r.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).unwrap_or(app.size.max(1));
            let mut rd = r.into_reader();
            let mut f = std::fs::File::create(&path).ok()?;
            let mut buf = vec![0u8; 64 * 1024];
            let mut got = 0u64;
            let mut last = 0u64;
            use sha2::Digest;
            let mut h = sha2::Sha256::new();
            loop {
                let n = rd.read(&mut buf).ok()?;
                if n == 0 {
                    break;
                }
                f.write_all(&buf[..n]).ok()?;
                h.update(&buf[..n]);
                got += n as u64;
                if got - last > 256 * 1024 {
                    last = got;
                    let text = format!("Downloading {} of {}", size_text(got), size_text(total));
                    let p = got as f32 / total as f32;
                    set_busy(&id, Some((text.clone(), p)));
                    note(&text, Some(p * 0.7));
                }
            }
            let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if !app.sha256.is_empty() && hex != app.sha256.to_lowercase() {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            Some(())
        })();
        if ok.is_none() {
            set_busy(&id, None);
            note("Download failed. Check the Wi-Fi and try again", None);
            controller::toast_any(&format!("{name}: download failed"));
            with_ui(|ui| ui.global::<StoreG>().set_state("Download failed, try again".into()));
            return;
        }
        // Android must be running and booted (first start: about 4 minutes
        // on the Lumia 735, measured 01/12)
        let wait = "Starting Android (the first time takes a few minutes)";
        set_busy(&id, Some((format!("{wait}…"), 0.75)));
        note(&format!("{wait}…"), Some(0.75));
        crate::ctl_wl::ensure_android();
        let t = std::time::Instant::now();
        while !android_booted() && t.elapsed() < std::time::Duration::from_secs(420) {
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        let verb = if updating { "Updating…" } else { "Installing…" };
        set_busy(&id, Some((verb.into(), 0.9)));
        note(verb, Some(0.9));
        let mut done = false;
        for _ in 0..3 {
            if crate::system::run("waydroid", &["app", "install", &path.to_string_lossy()]) {
                done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
        let _ = std::fs::remove_file(&path);
        set_busy(&id, None);
        if !done {
            note("Android did not take the app. Try again", None);
            controller::toast_any(&format!("{name} was not installed"));
            with_ui(|ui| ui.global::<StoreG>().set_state("Android did not take the app: try again in a minute".into()));
        } else {
            read_codes();
            // the home icon comes from the .desktop file Waydroid writes a
            // few seconds after the install: wait for it, or the app was
            // installed with no icon anywhere (04/12, Aurora)
            if let Some(home) = std::env::var_os("HOME") {
                let f = std::path::Path::new(&home).join(format!(".local/share/applications/waydroid.{}.desktop", app.id));
                for _ in 0..30 {
                    if f.exists() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            if updating {
                note("Updated", None);
                controller::toast_any(&format!("{name} updated"));
            } else {
                note("Installed. Tap Open in the Store or find it on the home screen", None);
                controller::toast_any(&format!("{name} installed"));
            }
            with_ui(|ui| {
                if let Some(st) = controller::shared() {
                    controller::push_apps(ui, &st.borrow());
                }
                push(ui);
            });
        }
    }
}

/// The app page: everything about it, its screenshots loaded from the card
/// cache (fetched once in the background)
pub fn open_detail(ui: &AppWindow, id: &str) {
    let g = ui.global::<StoreG>();
    g.set_detail_perms(false);
    if let Some(sid) = id.strip_prefix("sys:") {
        push(ui);
        let Some(item) = g.get_system().iter().find(|a| a.id.as_str() == id) else { return };
        let info = crate::appinfo::local(sid);
        let mut desc = info.about.clone();
        if let Some(u) = crate::appinfo::update(sid) {
            desc.push_str(&format!("\n\nComing in version {}: {}", u.version, if u.new.is_empty() { "fixes and improvements" } else { u.new.as_str() }));
        }
        desc.push_str(&format!("\n\nNew in version {}: {}", info.version, info.new));
        g.set_detail(item);
        g.set_detail_desc(desc.into());
        g.set_detail_meta(
            format!(
                "Version {}  ·  Cheip Studio  ·  {}  ·  Updates come with Cheip OS",
                info.version,
                if FIXED_APPS.contains(&sid) { "Built in" } else { "Can be removed" }
            )
            .into(),
        );
        g.set_detail_shots(ModelRc::new(VecModel::from(sys_shots(sid))));
        g.set_detail_open(true);
        return;
    }
    if let Some(c) = crate::linux_apps::by_id(id) {
        push(ui);
        let Some(item) = g.get_linux().iter().find(|a| a.id.as_str() == id) else { return };
        g.set_detail(item);
        g.set_detail_perms(true);
        g.set_perm_cam(crate::perms::allowed(id, "cam"));
        g.set_perm_mic(crate::perms::allowed(id, "mic"));
        g.set_detail_desc(c.about.into());
        g.set_detail_meta(format!("Linux app  ·  {}  ·  from the Alpine repositories, signed", c.pkg).into());
        g.set_detail_shots(ModelRc::default());
        g.set_detail_open(true);
        return;
    }
    let app = ST.with(|st| st.borrow().cat.apps.iter().find(|a| a.id == id).cloned());
    let Some(app) = app else { return };
    push(ui);
    let item = g.get_apps().iter().find(|a| a.id.as_str() == id);
    let Some(item) = item else { return };
    g.set_detail(item);
    g.set_detail_desc(if app.description.is_empty() { app.summary.clone().into() } else { app.description.clone().into() });
    let mut meta = Vec::new();
    if !app.version.is_empty() {
        meta.push(format!("Version {}", app.version));
    }
    if app.size > 0 {
        meta.push(size_text(app.size));
    }
    if !app.author.is_empty() {
        meta.push(app.author.clone());
    }
    if !app.license.is_empty() {
        meta.push(app.license.clone());
    }
    g.set_detail_meta(meta.join("  ·  ").into());
    g.set_detail_shots(ModelRc::default());
    g.set_detail_open(true);
    let shots = app.shots.clone();
    let id = app.id.clone();
    std::thread::spawn(move || {
        let mut paths = Vec::new();
        for (i, u) in shots.iter().enumerate() {
            let p = dir().join(format!("{id}-shot{i}.jpg"));
            if !p.exists() {
                if let Ok(r) = ureq::get(u).timeout(std::time::Duration::from_secs(30)).call() {
                    let mut buf = Vec::new();
                    if r.into_reader().take(1 << 20).read_to_end(&mut buf).is_ok() {
                        let _ = std::fs::write(&p, &buf);
                    }
                }
            }
            if p.exists() {
                paths.push(p);
            }
        }
        with_ui(move |ui| {
            let g = ui.global::<StoreG>();
            if g.get_detail().id.as_str() != id {
                return;
            }
            let imgs: Vec<Image> = paths.iter().filter_map(|p| Image::load_from_path(p).ok()).collect();
            g.set_detail_shots(ModelRc::new(VecModel::from(imgs)));
        });
    });
}

/// Put a Cheip app back on the home (its options page, Install)
pub fn add_system(ui: &AppWindow, id: &str) {
    set_removed(ui, id, false);
}

/// Remove a Cheip app from the home (long press, Remove)
pub fn remove_system(ui: &AppWindow, id: &str) {
    set_removed(ui, id, true);
}

/// Cheip apps that are packages of their own (shell id -> package): the
/// Store really downloads or removes them. Until one is installed the
/// built-in copy of the app keeps working
// The Calculator package (0.6.5) did not open on the phone: back to the
// built-in one until separate apps are proven there
pub const PACKAGED: &[(&str, &str, &str)] = &[];

fn package_job(ui: &AppWindow, id: &str, gone: bool) {
    let Some(pkg) = PACKAGED.iter().find(|p| p.0 == id).map(|p| p.1) else { return };
    let live = controller::shared().map(|st| st.borrow().live).unwrap_or(false);
    if !live {
        return;
    }
    if !gone {
        controller::toast(ui, "Downloading…");
    }
    std::thread::spawn(move || {
        let ok = crate::system::helper(&["app", if gone { "del" } else { "add" }, pkg]);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = controller::ui_handle() {
                if !gone {
                    controller::toast(&ui, if ok { "Installed" } else { "Download failed: the app works anyway, try again later" });
                }
            }
        });
    });
}

fn set_removed(ui: &AppWindow, id: &str, gone: bool) {
    package_job(ui, id, gone);
    if controller::OPTIONAL_APPS.contains(&id) {
        let list = {
            let mut o = controller::OPTIONAL_ON.lock().unwrap_or_else(|e| e.into_inner());
            o.retain(|x| x != id);
            if !gone {
                o.push(id.to_string());
            }
            o.join(",")
        };
        if let Some(st) = controller::shared() {
            let mut s = st.borrow_mut();
            s.store.data.prefs.insert("optional_on".into(), list);
            s.store.data.dock.retain(|d| d != id);
            if gone {
                controller::wipe_app_data(&mut s.store.data, id);
            }
            s.store.save();
            controller::push_apps(ui, &s);
        }
        let name = controller::SYSTEM_APPS.iter().find(|a| a.0 == id).map(|a| a.1).unwrap_or(id);
        controller::toast(ui, &if gone { format!("{name} uninstalled. Get it again from the Store") } else { format!("{name} added to the home screen") });
        push(ui);
        return;
    }
    let list = {
        let mut r = REMOVED.lock().unwrap_or_else(|e| e.into_inner());
        r.retain(|x| x != id);
        if gone {
            r.push(id.to_string());
        }
        r.join(",")
    };
    if let Some(st) = controller::shared() {
        let mut s = st.borrow_mut();
        s.store.data.prefs.insert("removed_apps".into(), list);
        // uninstalled for real: its data goes too
        s.store.data.dock.retain(|d| d != id);
        if gone {
            controller::wipe_app_data(&mut s.store.data, id);
        }
        s.store.save();
        controller::push_apps(ui, &s);
    }
    let name = controller::SYSTEM_APPS.iter().find(|a| a.0 == id).map(|a| a.1).unwrap_or(id);
    controller::toast(ui, &if gone { format!("{name} uninstalled. Get it again from the Store") } else { format!("{name} is back on the home screen") });
    push(ui);
}

pub fn wire(ui: &AppWindow) {
    // Phones updated from an older Cheip OS have the built-in copies only:
    // two minutes after start (network up), the packaged apps that are on
    // the home are fetched once in the background
    if controller::shared().map(|st| st.borrow().live).unwrap_or(false) {
        let want: Vec<&'static str> = PACKAGED
            .iter()
            .filter(|(id, _, bin)| !removed(id) && !std::path::Path::new(bin).exists())
            .filter(|(id, _, _)| !std::path::Path::new(&format!("/var/lib/cheip/pkg-tried-{id}")).exists())
            .map(|p| p.1)
            .collect();
        if !want.is_empty() {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(120));
                for pkg in want {
                    let id = PACKAGED.iter().find(|p| p.1 == pkg).map(|p| p.0).unwrap_or(pkg);
                    if std::path::Path::new("/var/lib/cheip").exists() {
                        crate::system::flag(&format!("pkg-tried-{id}"), true);
                    }
                    crate::system::helper(&["app", "add", pkg]);
                }
            });
        }
    }
    let g = ui.global::<StoreG>();
    let w = ui.as_weak();
    g.on_refresh(move || {
        if let Some(ui) = w.upgrade() {
            refresh(&ui);
        }
    });
    let w = ui.as_weak();
    g.on_act(move |id| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(sys_id) = id.strip_prefix("sys:") {
            if removed(sys_id) {
                set_removed(&ui, sys_id, false);
            } else if crate::appinfo::update(sys_id).is_some() {
                if ui.global::<crate::Sys>().get_update_progress() < 0.0 {
                    controller::start_os_update(&ui);
                    controller::toast(&ui, if controller::apps_release() { "Downloading the update" } else { "Updating with Cheip OS" });
                }
            } else {
                let w = ui.window().size().to_logical(ui.window().scale_factor());
                ui.global::<crate::Shell>().invoke_open_app(sys_id.into(), w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
            }
            return;
        }
        if let Some(c) = crate::linux_apps::by_id(&id) {
            if crate::linux_apps::installed(c) {
                let w = ui.window().size().to_logical(ui.window().scale_factor());
                ui.global::<crate::Shell>().invoke_open_app(id.clone(), w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
            } else {
                install_linux(c.pkg);
            }
            return;
        }
        if !crate::ctl_wl::android_ready() {
            ui.global::<StoreG>().set_state("Android apps need Android: set it up in Settings, Android apps".into());
            crate::ctl_settings::go(&ui, "android");
            let w = ui.window().size().to_logical(ui.window().scale_factor());
            ui.global::<crate::Shell>().invoke_open_app("settings".into(), w.width / 2.0 - 28.0, 60.0, 56.0);
            return;
        }
        let app = ST.with(|st| st.borrow().cat.apps.iter().find(|a| a.id == id.as_str()).cloned());
        let Some(app) = app else { return };
        let inst = installed_android();
        if has_update(&app, &inst, &codes()) {
            install(app);
            return;
        }
        if inst.contains(&app.id) {
            // installed: the button opens it (remove is the small bin)
            let w = ui.window().size().to_logical(ui.window().scale_factor());
            ui.global::<crate::Shell>().invoke_open_app(app.id.clone().into(), w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
            return;
        }
        install(app);
    });
    let w = ui.as_weak();
    g.on_remove(move |id| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(sys_id) = id.strip_prefix("sys:") {
            if !FIXED_APPS.contains(&sys_id) {
                set_removed(&ui, sys_id, true);
            }
            return;
        }
        if id.starts_with("linux.") {
            uninstall_linux(id.as_str());
            return;
        }
        if installed_android().contains(&id.to_string()) {
            uninstall_android(id.as_str());
        }
    });
    g.on_update_all(move || {
        let ui = controller::ui_handle();
        let Some(ui) = ui else { return };
        let ids: Vec<String> = ui.global::<StoreG>().get_updates().iter().filter(|a| !a.busy).map(|a| a.id.to_string()).collect();
        if ids.iter().any(|i| i.starts_with("sys:")) && ui.global::<crate::Sys>().get_update_progress() < 0.0 {
            controller::start_os_update(&ui);
        }
        let apps: Vec<App> = ST.with(|st| st.borrow().cat.apps.iter().filter(|a| ids.contains(&a.id)).cloned().collect());
        if apps.is_empty() {
            return;
        }
        controller::toast_any(&format!("Updating {} apps, one at a time", apps.len()));
        for a in apps {
            enqueue(a);
        }
    });
    // updates check: two minutes after start, then every 6 hours. The
    // catalog comes from the site; installed versions come from Android only
    // if it is already running
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(120));
        let mut told = 0usize;
        loop {
            if crate::ctl_wl::android_session() && android_booted() {
                read_codes();
            }
            with_ui(|ui| {
                ST.with(|st| st.borrow_mut().loaded = false);
                refresh(ui);
            });
            std::thread::sleep(std::time::Duration::from_secs(60));
            let (tx, rx) = std::sync::mpsc::channel();
            with_ui(move |ui| {
                let names: Vec<String> = ui.global::<StoreG>().get_updates().iter().map(|a| a.name.to_string()).collect();
                let _ = tx.send(names);
            });
            if let Ok(names) = rx.recv_timeout(std::time::Duration::from_secs(10)) {
                let off = controller::shared().map(|s| controller::notif_off(&s.borrow(), "store")).unwrap_or(false);
                if !off && !names.is_empty() && names.len() != told {
                    let text = if names.len() == 1 { format!("{} has an update. Tap to update", names[0]) } else { format!("{} apps can be updated: {}", names.len(), names.join(", ")) };
                    controller::work_notif("store-updates", "store", "App updates", &text, None);
                }
                told = names.len();
            }
            std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
        }
    });
    let w = ui.as_weak();
    g.on_search(move |q| {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<StoreG>().set_query(q);
        push(&ui);
    });
    let w = ui.as_weak();
    g.on_set_perm(|id, what, on| {
        let Some(ui) = controller::ui_handle() else { return };
        if !matches!(what.as_str(), "cam" | "mic") {
            return;
        }
        crate::perms::set(id.as_str(), what.as_str(), on);
        let g = ui.global::<StoreG>();
        g.set_perm_cam(crate::perms::allowed(id.as_str(), "cam"));
        g.set_perm_mic(crate::perms::allowed(id.as_str(), "mic"));
    });
    g.on_open_detail(move |id| {
        let Some(ui) = w.upgrade() else { return };
        open_detail(&ui, id.as_str());
    });
}
