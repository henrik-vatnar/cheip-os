//! Cheip Web, the shell side: the native bar, address field, tabs and menu
//! drive the page engine (system/cheip-web) over its socket, one JSON line
//! per command; the engine answers with its state after every change.
//! History for the address suggestions lives here.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;

use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{controller, AppWindow, WebG, WebTab};

static CONN: Mutex<Option<UnixStream>> = Mutex::new(None);
static CONNECTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HISTORY: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// a command given before the engine was up (the first address typed)
static QUEUED: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn sock() -> String {
    format!("{}/cheip-web.sock", std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/0".into()))
}

fn history_file() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".local/share/cheip-web/history.json"))
}

// ---- bookmarks and home shortcuts ----

fn data_file(name: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".local/share/cheip-web").join(name))
}

fn read_list(name: &str) -> Vec<Value> {
    data_file(name)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
        .unwrap_or_default()
}

fn write_list(name: &str, v: &[Value]) {
    if let Some(p) = data_file(name) {
        let _ = std::fs::create_dir_all(p.parent().unwrap_or(std::path::Path::new("/")));
        let _ = std::fs::write(p, serde_json::to_string(v).unwrap_or_default());
    }
}

fn field(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn push_bookmarks(ui: &AppWindow) {
    let list = read_list("bookmarks.json");
    let url = ui.global::<WebG>().get_url().to_string();
    let rows: Vec<WebTab> = list
        .iter()
        .map(|b| {
            let u = field(b, "url");
            let t = field(b, "title");
            WebTab { title: if t.is_empty() { host_of(&u).into() } else { t.into() }, host: host_of(&u).into(), url: u.into() }
        })
        .collect();
    let g = ui.global::<WebG>();
    g.set_bookmarked(!url.is_empty() && list.iter().any(|b| field(b, "url") == url));
    g.set_bookmarks(ModelRc::new(VecModel::from(rows)));
}

/// Websites put on the home screen: (id, name, url, icon picture)
pub fn shortcuts() -> Vec<(String, String, String, Option<std::path::PathBuf>)> {
    read_list("shortcuts.json")
        .iter()
        .map(|s| {
            let icon = field(s, "icon");
            let pic = if icon.starts_with('/') && std::path::Path::new(&icon).exists() { Some(std::path::PathBuf::from(icon)) } else { None };
            (field(s, "id"), field(s, "name"), field(s, "url"), pic)
        })
        .filter(|(id, _, u, _)| id.starts_with("web:") && !u.is_empty())
        .collect()
}

/// The glyph chosen for a shortcut with no site icon ("globe" by default)
pub fn shortcut_glyph(id: &str) -> String {
    read_list("shortcuts.json").iter().find(|s| field(s, "id") == id).map(|s| field(s, "glyph")).unwrap_or_default()
}

pub fn shortcut_url(id: &str) -> Option<String> {
    shortcuts().into_iter().find(|(i, _, _, _)| i == id).map(|(_, _, u, _)| u)
}

pub fn remove_shortcut(id: &str) {
    let mut l = read_list("shortcuts.json");
    l.retain(|s| field(s, "id") != id);
    write_list("shortcuts.json", &l);
}

fn host_of(url: &str) -> String {
    let u = url.split("://").nth(1).unwrap_or(url);
    let h = u.split(['/', '?', '#']).next().unwrap_or("");
    h.strip_prefix("www.").unwrap_or(h).to_string()
}

fn send(v: Value) {
    let mut g = CONN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = g.as_mut() {
        let line = format!("{v}\n");
        if c.write_all(line.as_bytes()).is_ok() {
            return;
        }
        *g = None;
    }
    drop(g);
    QUEUED.lock().unwrap_or_else(|e| e.into_inner()).push(v);
    connect();
}

/// Connect to the engine (it may still be starting): retries for a minute
/// The browser is being opened: an engine started ahead of time loads its
/// page now (nothing happens for one that is already awake)
pub fn wake() {
    send(serde_json::json!({ "wake": 1 }));
}

pub fn connect() {
    if CONN.lock().map(|c| c.is_some()).unwrap_or(false) || CONNECTING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let t = std::time::Instant::now();
        let stream = loop {
            if let Ok(s) = UnixStream::connect(sock()) {
                break Some(s);
            }
            if t.elapsed() > std::time::Duration::from_secs(60) {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        };
        CONNECTING.store(false, std::sync::atomic::Ordering::SeqCst);
        let Some(s) = stream else { return };
        let Ok(reader) = s.try_clone() else { return };
        {
            let mut w = s.try_clone().ok();
            if let Some(w) = w.as_mut() {
                for v in QUEUED.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
                    let _ = w.write_all(format!("{v}\n").as_bytes());
                }
            }
        }
        *CONN.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(st) = v.get("state").cloned() {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = controller::ui_handle() {
                        apply(&ui, &st);
                    }
                });
            }
            if let Some(sel) = v.get("selection").and_then(|x| x.as_str()).map(|x| x.to_string()) {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = controller::ui_handle() {
                        ui.global::<WebG>().set_selection(sel.trim().to_string().into());
                    }
                });
            }
            // a site wants files (upload): the Cheip OS picker, the answer
            // goes back to the page
            if let Some(pk) = v.get("pick").cloned() {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = controller::ui_handle() else { return };
                    let id = pk.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
                    let multiple = pk.get("multiple").and_then(|x| x.as_bool()).unwrap_or(false);
                    let title = if multiple { "Choose files to send" } else { "Choose a file to send" };
                    crate::ctl_pick::ask(&ui, title, false, multiple, "Downloads", move |files| {
                        send(serde_json::json!({ "picked": { "id": id, "files": files } }));
                    });
                });
            }
            // a download asks where it goes: the picker on folders, Downloads
            // first; closing it cancels the download
            if let Some(ad) = v.get("ask_dest").cloned() {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = controller::ui_handle() else { return };
                    let id = ad.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
                    let name = ad.get("name").and_then(|x| x.as_str()).unwrap_or("download").to_string();
                    let start = match crate::files::kind_of(&name, false) {
                        crate::files::Kind::Image | crate::files::Kind::Video => "Pictures",
                        crate::files::Kind::Audio => "Music",
                        crate::files::Kind::Pdf | crate::files::Kind::Doc | crate::files::Kind::Text => "Documents",
                        _ => "Downloads",
                    };
                    crate::ctl_pick::ask(&ui, &format!("Save {name}"), true, false, start, move |dir| {
                        let folder = dir.and_then(|d| d.into_iter().next());
                        send(serde_json::json!({ "dest": { "id": id, "folder": folder } }));
                    });
                });
            }
            // a download: a word when it starts, a notification when it is in
            // Downloads (Files)
            if let Some(d) = v.get("download").cloned() {
                // one card in the shade per download: its progress while it
                // runs, then where the file is
                let name = d.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let key = format!("web-dl-{}", d.get("id").and_then(|x| x.as_i64()).unwrap_or(0));
                if let Some(e) = d.get("failed").and_then(|x| x.as_str()) {
                    controller::work_notif(&key, "files", "Download failed", e, None);
                    controller::toast_any(&format!("Download failed: {e}"));
                } else if d.get("done").and_then(|x| x.as_bool()).unwrap_or(false) {
                    let folder = d.get("path").and_then(|x| x.as_str()).and_then(|p| std::path::Path::new(p).parent().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().to_string())).unwrap_or_else(|| "Downloads".into());
                    controller::work_notif(&key, "files", "Download complete", &format!("{name} is in {folder}"), None);
                    controller::toast_any(&format!("{name} is in {folder}"));
                } else if let Some(p) = d.get("progress").and_then(|x| x.as_f64()) {
                    let mb = d.get("bytes").and_then(|x| x.as_f64()).unwrap_or(0.0) / 1_048_576.0;
                    controller::work_notif(&key, "files", &name, &format!("Downloading, {:.0}%  ·  {mb:.1} MB", p * 100.0), Some(p as f32));
                } else {
                    controller::work_notif(&key, "files", &name, "Downloading…", Some(0.0));
                    controller::toast_any(&format!("Downloading {name}"));
                }
            }
        }
        *CONN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    });
}

fn apply(ui: &AppWindow, st: &Value) {
    let g = ui.global::<WebG>();
    let s = |k: &str| st.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let b = |k: &str| st.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    let url = s("url");
    let title = s("title");
    g.set_url(url.clone().into());
    g.set_host(host_of(&url).into());
    g.set_title(title.clone().into());
    g.set_progress(st.get("progress").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32);
    let loading = b("loading");
    g.set_loading(loading);
    g.set_full(b("full"));
    g.set_can_back(b("can_back"));
    g.set_can_forward(b("can_forward"));
    g.set_secure(b("secure") || url.is_empty());
    g.set_lite(b("lite"));
    g.set_cur(st.get("cur").and_then(|v| v.as_i64()).unwrap_or(0) as i32);
    let tabs: Vec<WebTab> = st
        .get("tabs")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .map(|t| {
                    let u = t.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let ti = t.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    WebTab { title: if ti.is_empty() { host_of(&u).into() } else { ti.into() }, host: host_of(&u).into(), url: u.into() }
                })
                .collect()
        })
        .unwrap_or_default();
    g.set_tabs(ModelRc::new(VecModel::from(tabs)));
    push_bookmarks(ui);
    // history: a page that finished loading
    if !loading && url.starts_with("http") {
        let mut h = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
        h.retain(|(u, _)| *u != url);
        h.insert(0, (url, if title.is_empty() { String::new() } else { title }));
        h.truncate(300);
        if let Some(p) = history_file() {
            let _ = std::fs::create_dir_all(p.parent().unwrap_or(std::path::Path::new("/")));
            let _ = std::fs::write(p, serde_json::to_string(&*h).unwrap_or_default());
        }
    }
}

fn suggest(ui: &AppWindow, q: &str) {
    let q = q.trim().to_lowercase();
    let mut v: Vec<WebTab> = Vec::new();
    if !q.is_empty() {
        // first: what was typed, as a search or an address
        v.push(WebTab { title: q.clone().into(), host: if q.contains('.') && !q.contains(' ') { "Go to address".into() } else { "Search".into() }, url: "".into() });
    }
    let h = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    for (u, t) in h.iter() {
        if v.len() >= 8 {
            break;
        }
        if q.is_empty() || u.to_lowercase().contains(&q) || t.to_lowercase().contains(&q) {
            v.push(WebTab { title: if t.is_empty() { host_of(u).into() } else { t.clone().into() }, host: host_of(u).into(), url: u.clone().into() });
        }
    }
    ui.global::<WebG>().set_suggestions(ModelRc::new(VecModel::from(v)));
}

/// Forget every visited page
pub fn clear_history() {
    HISTORY.lock().unwrap_or_else(|e| e.into_inner()).clear();
    if let Some(p) = history_file() {
        let _ = std::fs::remove_file(p);
    }
}

pub fn wire(ui: &AppWindow) {
    if let Some(p) = history_file() {
        if let Ok(t) = std::fs::read_to_string(p) {
            if let Ok(h) = serde_json::from_str::<Vec<(String, String)>>(&t) {
                *HISTORY.lock().unwrap_or_else(|e| e.into_inner()) = h;
            }
        }
    }
    let g = ui.global::<WebG>();
    g.on_go(|t| send(json!({ "go": t.as_str() })));
    g.on_back(|| send(json!({ "back": 1 })));
    g.on_forward(|| send(json!({ "forward": 1 })));
    g.on_reload(|| send(json!({ "reload": 1 })));
    g.on_stop(|| send(json!({ "stop": 1 })));
    g.on_new_tab(|| {
        send(json!({ "new_tab": "" }));
        if let Some(ui) = controller::ui_handle() {
            ui.global::<WebG>().set_editing(true);
        }
    });
    g.on_select(|i| send(json!({ "select": i })));
    g.on_close(|i| send(json!({ "close": i })));
    g.on_set_lite(|on| {
        send(json!({ "lite": on }));
        if let Some(ui) = controller::ui_handle() {
            ui.global::<WebG>().set_lite(on);
            controller::toast(&ui, if on { "Lite on: no ads, no trackers" } else { "Lite off: full pages, slower" });
        }
    });
    g.on_typed(|t| {
        if let Some(ui) = controller::ui_handle() {
            suggest(&ui, t.as_str());
        }
    });
    g.on_copy_link(|| send(json!({ "go": "" })));
    push_bookmarks(ui);
    // the star in the menu: this page in the bookmarks, or out of them
    g.on_toggle_bookmark(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let g = ui.global::<WebG>();
        let url = g.get_url().to_string();
        if !url.starts_with("http") {
            return;
        }
        let mut l = read_list("bookmarks.json");
        if l.iter().any(|b| field(b, "url") == url) {
            l.retain(|b| field(b, "url") != url);
            controller::toast(&ui, "Removed from bookmarks");
        } else {
            l.insert(0, json!({ "url": url, "title": g.get_title().to_string() }));
            controller::toast(&ui, "Added to bookmarks");
        }
        write_list("bookmarks.json", &l);
        push_bookmarks(&ui);
    });
    g.on_remove_bookmark(|i| {
        let mut l = read_list("bookmarks.json");
        if (i as usize) < l.len() {
            l.remove(i as usize);
            write_list("bookmarks.json", &l);
        }
        if let Some(ui) = controller::ui_handle() {
            push_bookmarks(&ui);
        }
    });
    // Add to home screen: the name and the icon chosen in the sheet; the
    // site's own icon is saved by the engine next to the list
    g.on_sel_copy(|| {
        send(serde_json::json!({ "copy": 1 }));
        if let Some(ui) = controller::ui_handle() {
            let g = ui.global::<WebG>();
            let t = g.get_selection().to_string();
            // in the keyboard's clipboard list at once (the page copy reaches
            // the system clipboard too)
            crate::controller::clip_copied(&t);
            g.set_selection("".into());
            controller::toast(&ui, "Copied");
        }
    });
    g.on_sel_all(|| send(serde_json::json!({ "select_all": 1 })));
    g.on_sel_search(|| {
        if let Some(ui) = controller::ui_handle() {
            let g = ui.global::<WebG>();
            let t = g.get_selection().to_string();
            g.set_selection("".into());
            send(serde_json::json!({ "unselect": 1 }));
            send(serde_json::json!({ "new_tab": t }));
        }
    });
    g.on_sel_clear(|| {
        send(serde_json::json!({ "unselect": 1 }));
        if let Some(ui) = controller::ui_handle() {
            ui.global::<WebG>().set_selection("".into());
        }
    });
    g.on_add_home(|name, glyph| {
        let Some(ui) = controller::ui_handle() else { return };
        let url = ui.global::<WebG>().get_url().to_string();
        if !url.starts_with("http") {
            return;
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        url.hash(&mut h);
        let id = format!("web:{:x}", h.finish());
        let icon = if glyph.is_empty() {
            data_file(&format!("icons/{:x}.png", { let mut h2 = std::collections::hash_map::DefaultHasher::new(); url.hash(&mut h2); h2.finish() }))
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        if !icon.is_empty() {
            send(json!({ "save_icon": icon }));
        }
        let mut l = read_list("shortcuts.json");
        l.retain(|s| field(s, "id") != id);
        let name = if name.trim().is_empty() { host_of(&url) } else { name.trim().to_string() };
        l.push(json!({ "id": id, "name": name, "url": url, "icon": icon, "glyph": glyph.to_string() }));
        write_list("shortcuts.json", &l);
        controller::toast(&ui, &format!("{name} is on the home screen"));
        // the site icon is written a moment later by the engine
        let w = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(1200), move || {
            if let (Some(ui), Some(st)) = (w.upgrade(), controller::shared()) {
                if let Ok(s) = st.try_borrow() {
                    controller::push_apps(&ui, &s);
                }
            }
        });
        if let Some(st) = controller::shared() {
            if let Ok(s) = st.try_borrow() {
                controller::push_apps(&ui, &s);
            }
        }
    });
}
