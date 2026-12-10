//! Music, Radio & Podcasts on one GStreamer player. Music: the audio files
//! on the phone with their tags and covers. Radio: radio-browser.info (free,
//! community list of stations, top voted in your country first (from the time zone), search). Podcasts:
//! the iTunes directory to find them, their RSS feed for the episodes
use std::cell::RefCell;
use std::path::{Path, PathBuf};

use serde_json::Value;
use slint::{ComponentHandle, Image, ModelRc, VecModel};

use crate::controller::{self, Shared};
use crate::player::{Event, Player};
use crate::{Audio, AppWindow, MediaRow, Music, Radio};

#[derive(Clone)]
struct Track {
    path: PathBuf,
    title: String,
    artist: String,
    secs: u64,
    cover: Option<PathBuf>,
}

#[derive(Clone)]
struct Station {
    name: String,
    sub: String,
    url: String,
    icon: String,
}

#[derive(Clone)]
struct Episode {
    title: String,
    sub: String,
    url: String,
}

#[derive(Clone, PartialEq)]
enum Now {
    Track(usize),
    Station(usize),
    Episode(usize),
}

thread_local! {
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
    static TRACKS: RefCell<Vec<Track>> = const { RefCell::new(Vec::new()) };
    static STATIONS: RefCell<Vec<Station>> = const { RefCell::new(Vec::new()) };
    static PODS: RefCell<Vec<Station>> = const { RefCell::new(Vec::new()) };
    static EPISODES: RefCell<Vec<Episode>> = const { RefCell::new(Vec::new()) };
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
    static ORDER: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

fn cache() -> PathBuf {
    let d = crate::media::cache_dir().with_file_name("audio");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn letter(s: &str) -> slint::SharedString {
    s.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "♪".into()).into()
}

fn mmss(s: u64) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(feature = "native")]
fn get_json(url: &str) -> Option<Value> {
    if !crate::perms::allowed("radio", "net") {
        return None;
    }
    ureq::get(url).set("User-Agent", "CheipOS/0.5 (radio)").timeout(std::time::Duration::from_secs(20)).call().ok()?.into_json().ok()
}
#[cfg(not(feature = "native"))]
fn get_json(_url: &str) -> Option<Value> {
    None
}

#[cfg(feature = "native")]
fn get_text(url: &str) -> Option<String> {
    ureq::get(url).set("User-Agent", "CheipOS/0.5 (podcasts)").timeout(std::time::Duration::from_secs(30)).call().ok()?.into_string().ok()
}
#[cfg(not(feature = "native"))]
fn get_text(_url: &str) -> Option<String> {
    None
}

/// a picture from the network, kept on the card
#[cfg(feature = "native")]
fn fetch_image(url: &str) -> Option<PathBuf> {
    if url.is_empty() {
        return None;
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    let dst = cache().join(format!("{:x}.png", h.finish()));
    if dst.exists() {
        return Some(dst);
    }
    use std::io::Read;
    let r = ureq::get(url).timeout(std::time::Duration::from_secs(15)).call().ok()?;
    let mut bytes = Vec::new();
    r.into_reader().take(2_000_000).read_to_end(&mut bytes).ok()?;
    crate::media::cover_thumb(&bytes, &dst, 160).then_some(dst)
}
#[cfg(not(feature = "native"))]
fn fetch_image(_url: &str) -> Option<PathBuf> {
    None
}

fn img(p: &Option<PathBuf>) -> (Image, bool) {
    match p.as_ref().and_then(|p| Image::load_from_path(p).ok()) {
        Some(i) => (i, true),
        None => (Image::default(), false),
    }
}

// ---------------------------------------------------------------- now playing

fn play_uri(ui: &AppWindow, what: Now, uri: &str, local: Option<&Path>) {
    let ok = PLAYER.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            *p = Player::new(64, |_, _, _| {}).ok();
        }
        let Some(pl) = p.as_mut() else { return false };
        match local {
            Some(path) => pl.load(path).is_ok(),
            None => pl.load_uri(uri).is_ok(),
        }
    });
    if !ok {
        controller::toast(ui, "Can't play this. The sound system is not ready");
        return;
    }
    NOW.with(|n| *n.borrow_mut() = Some(what));
    let a = ui.global::<Audio>();
    a.set_active(true);
    a.set_playing(true);
    a.set_buffering(local.is_none());
    push_now(ui);
    push_lists(ui);
}

/// A song opened from Files: played by the same player as Music, so it shows
/// on the lock screen and in the shade, stops with Music, and Music can
/// play it again. Songs Music has not found yet join its list
pub fn play_file(ui: &AppWindow, path: &Path) {
    let i = TRACKS.with(|t| t.borrow().iter().position(|x| x.path == path));
    let i = match i {
        Some(i) => i,
        None => {
            let m = crate::media::audio_meta(path);
            let n = TRACKS.with(|t| {
                let mut t = t.borrow_mut();
                t.push(Track { path: path.to_path_buf(), title: m.title, artist: m.artist, secs: m.secs, cover: None });
                t.len() - 1
            });
            ORDER.with(|o| o.borrow_mut().push(n));
            n
        }
    };
    play_uri(ui, Now::Track(i), "", Some(path));
}

fn push_now(ui: &AppWindow) {
    let a = ui.global::<Audio>();
    let Some(now) = NOW.with(|n| n.borrow().clone()) else {
        a.set_active(false);
        return;
    };
    let (title, sub, art, live, source) = match now {
        Now::Track(i) => TRACKS.with(|t| {
            let t = t.borrow();
            match t.get(i) {
                Some(x) => (x.title.clone(), x.artist.clone(), x.cover.clone(), false, "Music".to_string()),
                None => (String::new(), String::new(), None, false, "Music".to_string()),
            }
        }),
        Now::Station(i) => STATIONS.with(|s| {
            let s = s.borrow();
            let x = s.get(i).cloned().unwrap_or(Station { name: String::new(), sub: String::new(), url: String::new(), icon: String::new() });
            let icon = if x.icon.is_empty() { None } else { Some(PathBuf::from(&x.icon)) };
            (x.name, x.sub, icon, true, "Radio".to_string())
        }),
        Now::Episode(i) => EPISODES.with(|e| {
            let e = e.borrow();
            let x = e.get(i).cloned().unwrap_or(Episode { title: String::new(), sub: String::new(), url: String::new() });
            (x.title, x.sub, None, false, "Podcast".to_string())
        }),
    };
    a.set_title(title.into());
    a.set_sub(sub.into());
    let (im, has) = img(&art);
    a.set_art(im);
    a.set_has_art(has);
    a.set_live(live);
    a.set_source(source.into());
}

fn tick(ui: &AppWindow) {
    let a = ui.global::<Audio>();
    if !a.get_active() {
        return;
    }
    let (pos, dur, ev) = PLAYER.with(|p| {
        let p = p.borrow();
        p.as_ref().map(|p| (p.position(), p.duration(), p.poll())).unwrap_or((0, 0, Event::None))
    });
    if pos > 0 {
        a.set_buffering(false);
    }
    a.set_progress(if dur > 0 { pos as f32 / dur as f32 } else { 0.0 });
    a.set_pos(mmss(pos).into());
    a.set_dur(if dur > 0 { mmss(dur).into() } else { "".into() });
    match ev {
        Event::Eos => next(ui, 1),
        Event::Error(e) => {
            a.set_playing(false);
            a.set_buffering(false);
            controller::toast(ui, &format!("Playback stopped: {}", e.chars().take(60).collect::<String>()));
        }
        Event::None => {}
    }
}

fn next(ui: &AppWindow, step: i32) {
    let Some(now) = NOW.with(|n| n.borrow().clone()) else { return };
    match now {
        Now::Track(i) => {
            let order = ORDER.with(|o| o.borrow().clone());
            let n = TRACKS.with(|t| t.borrow().len());
            if n == 0 {
                return;
            }
            let pos = order.iter().position(|&x| x == i).unwrap_or(0) as i32;
            let nxt = (pos + step).rem_euclid(order.len().max(1) as i32) as usize;
            let k = order.get(nxt).copied().unwrap_or(0);
            let path = TRACKS.with(|t| t.borrow()[k].path.clone());
            play_uri(ui, Now::Track(k), "", Some(&path));
        }
        Now::Episode(i) => {
            let n = EPISODES.with(|e| e.borrow().len());
            let k = (i as i32 + step).clamp(0, n as i32 - 1) as usize;
            if k != i {
                let url = EPISODES.with(|e| e.borrow()[k].url.clone());
                play_uri(ui, Now::Episode(k), &url, None);
            }
        }
        Now::Station(_) => {}
    }
}

// ---------------------------------------------------------------- lists

fn push_lists(ui: &AppWindow) {
    let now = NOW.with(|n| n.borrow().clone());
    TRACKS.with(|t| {
        let t = t.borrow();
        let rows: Vec<MediaRow> = t
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let (art, has) = img(&x.cover);
                MediaRow {
                    id: i.to_string().into(),
                    title: x.title.clone().into(),
                    sub: if x.secs > 0 { format!("{}  ·  {}", if x.artist.is_empty() { "Unknown artist" } else { &x.artist }, mmss(x.secs)).into() } else { x.artist.clone().into() },
                    art,
                    has_art: has,
                    letter: letter(&x.title),
                    playing: now == Some(Now::Track(i)),
                }
            })
            .collect();
        let m = ui.global::<Music>();
        m.set_summary(if rows.is_empty() { "".into() } else if rows.len() == 1 { "1 song".into() } else { format!("{} songs", rows.len()).into() });
        m.set_tracks(ModelRc::new(VecModel::from(rows)));
    });
    let r = ui.global::<Radio>();
    let st = |list: &[Station], kind: fn(usize) -> Now| -> Vec<MediaRow> {
        list.iter()
            .enumerate()
            .map(|(i, x)| {
                let p = if x.icon.is_empty() { None } else { Some(PathBuf::from(&x.icon)) };
                let (art, has) = img(&p);
                MediaRow { id: i.to_string().into(), title: x.name.clone().into(), sub: x.sub.clone().into(), art, has_art: has, letter: letter(&x.name), playing: now == Some(kind(i)) }
            })
            .collect()
    };
    STATIONS.with(|s| r.set_stations(ModelRc::new(VecModel::from(st(&s.borrow(), Now::Station)))));
    PODS.with(|s| r.set_pods(ModelRc::new(VecModel::from(st(&s.borrow(), |_| Now::Track(usize::MAX))))));
    EPISODES.with(|e| {
        let rows: Vec<MediaRow> = e
            .borrow()
            .iter()
            .enumerate()
            .map(|(i, x)| MediaRow { id: i.to_string().into(), title: x.title.clone().into(), sub: x.sub.clone().into(), art: Image::default(), has_art: false, letter: letter(&x.title), playing: now == Some(Now::Episode(i)) })
            .collect();
        r.set_episodes(ModelRc::new(VecModel::from(rows)));
    });
}

pub fn scan_music(ui: &AppWindow) {
    ui.global::<Music>().set_scanning(true);
    crate::bg(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let mut found = Vec::new();
        for d in ["Music", "Downloads", "Documents", ""] {
            let root = home.join(d);
            let depth = if d.is_empty() { 1 } else { 6 };
            walk(&root, depth, &mut found);
        }
        found.sort();
        found.dedup();
        let tracks: Vec<Track> = found
            .into_iter()
            .take(2000)
            .map(|p| {
                let m = crate::media::audio_meta(&p);
                let cover = m.cover.as_ref().and_then(|b| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    p.hash(&mut h);
                    let dst = cache().join(format!("c{:x}.png", h.finish()));
                    (dst.exists() || crate::media::cover_thumb(b, &dst, 160)).then_some(dst)
                });
                Track { path: p, title: m.title, artist: m.artist, secs: m.secs, cover }
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = controller::ui_handle() else { return };
            let n = tracks.len();
            TRACKS.with(|t| *t.borrow_mut() = tracks);
            ORDER.with(|o| *o.borrow_mut() = (0..n).collect());
            ui.global::<Music>().set_scanning(false);
            push_lists(&ui);
        });
    });
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            if depth > 1 {
                walk(&p, depth - 1, out);
            }
        } else if let Some(ext) = p.extension().map(|x| x.to_string_lossy().to_lowercase()) {
            if matches!(ext.as_str(), "mp3" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "flac" | "wav") {
                out.push(p);
            }
        }
    }
}

fn load_stations(query: Option<String>) {
    let r = |ui: &AppWindow| {
        let g = ui.global::<Radio>();
        g.set_loading(true);
        g.set_error("".into());
    };
    if let Some(ui) = controller::ui_handle() {
        r(&ui);
    }
    crate::bg(move || {
        let url = match &query {
            Some(q) => format!("https://de1.api.radio-browser.info/json/stations/search?name={}&limit=40&hidebroken=true&order=votes&reverse=true", enc(q)),
            None => format!("https://de1.api.radio-browser.info/json/stations/bycountrycodeexact/{}?limit=40&hidebroken=true&order=votes&reverse=true", crate::system::country_code()),
        };
        let list: Vec<Station> = get_json(&url)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|x| {
                let u = x["url_resolved"].as_str().or_else(|| x["url"].as_str())?.to_string();
                let tags = x["tags"].as_str().unwrap_or("").split(',').take(3).collect::<Vec<_>>().join(", ");
                Some(Station { name: x["name"].as_str().unwrap_or("").trim().to_string(), sub: if tags.is_empty() { x["country"].as_str().unwrap_or("").to_string() } else { tags }, url: u, icon: x["favicon"].as_str().unwrap_or("").to_string() })
            })
            .collect();
        let ok = !list.is_empty();
        let shown = list.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = controller::ui_handle() else { return };
            let g = ui.global::<Radio>();
            g.set_loading(false);
            if !ok {
                g.set_error(crate::i18n::tr("No stations found. Check the connection").into());
            }
            STATIONS.with(|s| *s.borrow_mut() = shown.iter().map(|x| Station { icon: String::new(), ..x.clone() }).collect());
            push_lists(&ui);
        });
        // their logos, one by one
        for (i, s) in list.iter().enumerate() {
            if let Some(p) = fetch_image(&s.icon) {
                let p = p.to_string_lossy().to_string();
                let _ = slint::invoke_from_event_loop(move || {
                    STATIONS.with(|st| {
                        if let Some(x) = st.borrow_mut().get_mut(i) {
                            x.icon = p;
                        }
                    });
                    if i % 6 == 5 {
                        if let Some(ui) = controller::ui_handle() {
                            push_lists(&ui);
                        }
                    }
                });
            }
        }
        let _ = slint::invoke_from_event_loop(|| {
            if let Some(ui) = controller::ui_handle() {
                push_lists(&ui);
            }
        });
    });
}

fn enc(q: &str) -> String {
    q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn load_pods(query: Option<String>) {
    if let Some(ui) = controller::ui_handle() {
        let g = ui.global::<Radio>();
        g.set_loading(true);
        g.set_error("".into());
    }
    crate::bg(move || {
        let url = match &query {
            Some(q) => format!("https://itunes.apple.com/search?media=podcast&limit=30&term={}", enc(q)),
            None => format!("https://itunes.apple.com/search?media=podcast&limit=30&country={}&term=podcast", crate::system::country_code()),
        };
        let list: Vec<Station> = get_json(&url)
            .and_then(|v| v["results"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|x| {
                Some(Station {
                    name: x["collectionName"].as_str()?.to_string(),
                    sub: x["artistName"].as_str().unwrap_or("").to_string(),
                    url: x["feedUrl"].as_str()?.to_string(),
                    icon: fetch_image(x["artworkUrl100"].as_str().unwrap_or("")).map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                })
            })
            .collect();
        let ok = !list.is_empty();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = controller::ui_handle() else { return };
            let g = ui.global::<Radio>();
            g.set_loading(false);
            if !ok {
                g.set_error(crate::i18n::tr("No podcasts found. Check the connection").into());
            }
            PODS.with(|s| *s.borrow_mut() = list);
            push_lists(&ui);
        });
    });
}

/// the text between <tag> and </tag>, CDATA unwrapped
fn tag(s: &str, t: &str) -> Option<String> {
    let a = s.find(&format!("<{t}"))?;
    let a = a + s[a..].find('>')? + 1;
    let b = a + s[a..].find(&format!("</{t}>"))?;
    let v = s[a..b].trim();
    let v = v.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")).unwrap_or(v);
    Some(v.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">"))
}

fn open_pod(i: usize) {
    let Some(p) = PODS.with(|s| s.borrow().get(i).cloned()) else { return };
    if let Some(ui) = controller::ui_handle() {
        let g = ui.global::<Radio>();
        g.set_pod_title(p.name.clone().into());
        g.set_pod_art(img(&(!p.icon.is_empty()).then(|| PathBuf::from(&p.icon))).0);
        g.set_pod_open(true);
        g.set_loading(true);
        EPISODES.with(|e| e.borrow_mut().clear());
        push_lists(&ui);
    }
    crate::bg(move || {
        let xml = get_text(&p.url).unwrap_or_default();
        let mut eps = Vec::new();
        for item in xml.split("<item").skip(1).take(60) {
            let Some(enc_at) = item.find("<enclosure") else { continue };
            let e = &item[enc_at..];
            let Some(u) = e.split("url=\"").nth(1).and_then(|x| x.split('"').next()) else { continue };
            let date = tag(item, "pubDate").map(|d| d.split(' ').skip(1).take(3).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            let dur = tag(item, "itunes:duration").unwrap_or_default();
            eps.push(Episode { title: tag(item, "title").unwrap_or_default(), sub: [date, dur].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("  ·  "), url: u.replace("&amp;", "&") });
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = controller::ui_handle() else { return };
            let g = ui.global::<Radio>();
            g.set_loading(false);
            if eps.is_empty() {
                g.set_error(crate::i18n::tr("This podcast has no episodes to play").into());
            }
            EPISODES.with(|e| *e.borrow_mut() = eps);
            push_lists(&ui);
        });
    });
}

pub fn wire(ui: &AppWindow, _st: &Shared) {
    let a = ui.global::<Audio>();
    a.on_toggle(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let on = PLAYER.with(|p| {
            let mut p = p.borrow_mut();
            let Some(p) = p.as_mut() else { return false };
            let on = !p.is_playing();
            p.set_playing(on);
            on
        });
        ui.global::<Audio>().set_playing(on);
    });
    a.on_next(|| {
        if let Some(ui) = controller::ui_handle() {
            next(&ui, 1);
        }
    });
    a.on_prev(|| {
        if let Some(ui) = controller::ui_handle() {
            // more than 4 s in: back to the start of the same one
            let pos = PLAYER.with(|p| p.borrow().as_ref().map(|p| p.position()).unwrap_or(0));
            if pos > 4 {
                PLAYER.with(|p| {
                    if let Some(p) = p.borrow().as_ref() {
                        p.seek_fraction(0.0);
                    }
                });
            } else {
                next(&ui, -1);
            }
        }
    });
    a.on_seek(|f| {
        PLAYER.with(|p| {
            if let Some(p) = p.borrow().as_ref() {
                p.seek_fraction(f);
            }
        });
    });
    a.on_stop(|| {
        let Some(ui) = controller::ui_handle() else { return };
        PLAYER.with(|p| {
            if let Some(p) = p.borrow_mut().as_mut() {
                p.stop();
            }
        });
        NOW.with(|n| *n.borrow_mut() = None);
        let a = ui.global::<Audio>();
        a.set_active(false);
        a.set_playing(false);
        a.set_full(false);
        push_lists(&ui);
    });
    let m = ui.global::<Music>();
    m.on_play(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        let Some(path) = TRACKS.with(|t| t.borrow().get(i as usize).map(|t| t.path.clone())) else { return };
        play_uri(&ui, Now::Track(i as usize), "", Some(&path));
    });
    m.on_shuffle(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let n = TRACKS.with(|t| t.borrow().len());
        if n == 0 {
            return;
        }
        let mut order: Vec<usize> = (0..n).collect();
        crate::games::Rng::new().shuffle(&mut order);
        let first = order[0];
        ORDER.with(|o| *o.borrow_mut() = order);
        let path = TRACKS.with(|t| t.borrow()[first].path.clone());
        play_uri(&ui, Now::Track(first), "", Some(&path));
    });
    m.on_rescan(|| {
        if let Some(ui) = controller::ui_handle() {
            scan_music(&ui);
        }
    });
    let r = ui.global::<Radio>();
    r.on_load(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let tab = ui.global::<Radio>().get_tab();
        // an error belongs to the tab it came from
        ui.global::<Radio>().set_error("".into());
        if tab == 0 && STATIONS.with(|s| s.borrow().is_empty()) {
            load_stations(None);
        }
        if tab == 1 && PODS.with(|s| s.borrow().is_empty()) {
            load_pods(None);
        }
    });
    r.on_search(|q| {
        let Some(ui) = controller::ui_handle() else { return };
        let q = q.trim().to_string();
        let q = (!q.is_empty()).then_some(q);
        if ui.global::<Radio>().get_tab() == 0 {
            load_stations(q);
        } else {
            load_pods(q);
        }
    });
    r.on_play_station(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        let Some(s) = STATIONS.with(|s| s.borrow().get(i as usize).cloned()) else { return };
        play_uri(&ui, Now::Station(i as usize), &s.url, None);
    });
    r.on_open_pod(|i| open_pod(i as usize));
    r.on_play_episode(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        let Some(e) = EPISODES.with(|e| e.borrow().get(i as usize).cloned()) else { return };
        play_uri(&ui, Now::Episode(i as usize), &e.url, None);
    });
    // the music list once at start (in the background), progress twice a second
    scan_music(ui);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(500), || {
        if let Some(ui) = controller::ui_handle() {
            tick(&ui);
        }
    });
    std::mem::forget(t);
}

/// Sample rows for the screenshots
pub fn preview(ui: &AppWindow) {
    let t = |a: &str, b: &str, s: u64| Track { path: PathBuf::from(a), title: a.into(), artist: b.into(), secs: s, cover: None };
    TRACKS.with(|x| *x.borrow_mut() = vec![t("Blue Hour", "Lena Moro", 214), t("Lago Maggiore", "Ticino Sound", 187), t("Nightstand", "Cheip Trio", 241), t("Seven Thirty-Five", "Lumia Beats", 198), t("Old Phones, New Tricks", "Second Dream", 222)]);
    ORDER.with(|o| *o.borrow_mut() = (0..5).collect());
    let s = |n: &str, d: &str| Station { name: n.into(), sub: d.into(), url: String::new(), icon: String::new() };
    STATIONS.with(|x| *x.borrow_mut() = vec![s("BBC World Service", "news, talk"), s("Radio Paradise", "eclectic, rock"), s("FIP", "jazz, groove"), s("KEXP", "indie, alternative"), s("SomaFM Groove Salad", "ambient, chill")]);
    NOW.with(|n| *n.borrow_mut() = Some(Now::Track(2)));
    let a = ui.global::<Audio>();
    a.set_active(true);
    a.set_playing(true);
    a.set_progress(0.37);
    a.set_pos("1:29".into());
    a.set_dur("4:01".into());
    ui.global::<Music>().set_scanning(false);
    push_now(ui);
    push_lists(ui);
}
