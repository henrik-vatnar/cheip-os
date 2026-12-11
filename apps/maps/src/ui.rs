//! Maps on screen: where the map looks (a point and a zoom kept in full
//! precision here), the tiles around it, the names, you, the place picked,
//! the way there, and the guidance turn by turn while driving or walking.
//!
//! The interface moves the map by itself under the finger (pan and scale
//! from an anchor point); when the finger lifts, the anchor moves here and
//! the tiles are laid out again around it. Numbers on screen stay small, so
//! the map is as sharp at street level as it is for the whole world.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::nav3d;
use super::net::{self, Place, Route};
use super::tiles::{Done, Key, Tiles};
use super::Win;
use crate::{MapLabel, MapMark, MapPlace, MapStep, MapTile, Maps};

/// What the system gives the app: position, voice, language
pub struct Host {
    pub location: fn() -> Option<(f64, f64)>,
    /// the screen is on (with it off the map asks for no position, unless guiding)
    pub awake: fn() -> bool,
    pub gps_on: fn() -> bool,
    pub gps_enable: fn(&Win),
    pub speak: fn(&str),
    pub lang: fn() -> String,
    pub tr: fn(&str) -> String,
    pub net_ok: fn() -> bool,
    /// a saved setting of the app (Settings > Apps > Maps)
    pub pref: fn(&str) -> Option<String>,
    /// the app's settings page
    pub settings: fn(&Win),
    /// the system's Share sheet: title, text
    pub share: fn(&Win, &str, &str),
}

fn pref(k: &str) -> Option<String> {
    HOST.get().and_then(|h| (h.pref)(k))
}

/// The map's colours: the system's, or always light, or always dark
fn want_dark(ui: &Win) -> bool {
    match pref("maps_look").as_deref() {
        Some("1") => false,
        Some("2") => true,
        _ => ui.global::<Maps>().get_system_dark(),
    }
}

/// The settings, applied: voice, the way of travel, the colours
pub fn apply_prefs(ui: &Win) {
    let m = ui.global::<Maps>();
    m.set_voice(pref("maps_voice").as_deref() != Some("0"));
    if !m.get_route_shown() {
        m.set_mode(pref("maps_mode").and_then(|v| v.parse().ok()).unwrap_or(0));
    }
    let dark = want_dark(ui);
    m.set_dark(dark);
    let changed = {
        let sw = st();
        let mut s = sw.borrow_mut();
        let c = s.dark != dark;
        if c {
            s.dark = dark;
            s.cache.clear();
        }
        c
    };
    if changed {
        refresh(ui, true);
    }
}

pub static HOST: std::sync::OnceLock<Host> = std::sync::OnceLock::new();

fn tr(s: &str) -> String {
    HOST.get().map(|h| (h.tr)(s)).unwrap_or_else(|| s.to_string())
}

fn lang() -> String {
    HOST.get().map(|h| (h.lang)()).unwrap_or_else(|| "en".into())
}

// ---- the sphere on a square: Web Mercator, 0 to 1 on both sides ----

fn merc(lat: f64, lon: f64) -> (f64, f64) {
    let lat = lat.clamp(-85.05, 85.05).to_radians();
    ((lon + 180.0) / 360.0, (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0)
}

fn unmerc(x: f64, y: f64) -> (f64, f64) {
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y)).sinh().atan().to_degrees();
    (lat, x * 360.0 - 180.0)
}

/// metres between two points, near enough for a phone
fn meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let r = 6_371_000.0;
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let dla = la2 - la1;
    let dlo = (b.1 - a.1).to_radians();
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * r * h.sqrt().asin()
}

/// the point of segment a-b nearest to p, and how far along (0..1)
fn nearest(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> ((f64, f64), f64) {
    let k = p.0.to_radians().cos();
    let (ax, ay, bx, by, px, py) = (a.1 * k, a.0, b.1 * k, b.0, p.1 * k, p.0);
    let (dx, dy) = (bx - ax, by - ay);
    let l = dx * dx + dy * dy;
    let t = if l == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / l).clamp(0.0, 1.0) };
    ((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), t)
}

pub fn dist_text(m: f64) -> String {
    let comma = lang() != "en";
    if m < 950.0 {
        let r = if m < 100.0 { (m / 5.0).round() * 5.0 } else { (m / 10.0).round() * 10.0 };
        format!("{} m", r as i64)
    } else if m < 10_000.0 {
        let s = format!("{:.1} km", m / 1000.0);
        if comma { s.replace('.', ",") } else { s }
    } else {
        format!("{} km", (m / 1000.0).round() as i64)
    }
}

pub fn time_text(s: f64) -> String {
    let min = (s / 60.0).round() as i64;
    if min < 60 {
        format!("{} min", min.max(1))
    } else {
        format!("{} h {:02}", min / 60, min % 60)
    }
}

fn clock_in(s: f64) -> String {
    let t = chrono::Local::now() + chrono::Duration::seconds(s as i64);
    t.format("%H:%M").to_string()
}

const MIN_Z: f64 = 2.0;
const MAX_Z: f64 = 19.0;
const KEEP: usize = 56;

#[derive(Default)]
struct Nav {
    /// the turn already announced (and the alert said before it)
    said: i64,
    alerted: i64,
    off: u32,
    last_reroute: Option<std::time::Instant>,
}

struct St {
    /// the anchor: centre of the map in Mercator units, and the zoom
    c: (f64, f64),
    z: f64,
    w: f64,
    h: f64,
    cache: HashMap<Key, (slint::Image, Vec<super::render::Label>, u64)>,
    tick: u64,
    tiles: Option<Tiles>,
    /// asked and not come back: shown as missing, asked again on the next look
    failed: HashMap<Key, std::time::Instant>,
    me: Option<(f64, f64)>,
    pin: Option<Place>,
    results: Vec<Place>,
    /// the results stand on the map as red dots
    marks: bool,
    route: Option<Route>,
    dest: Option<Place>,
    nav: Nav,
    dark: bool,
    alive: Option<std::time::Instant>,
    located_once: bool,
    /// the tiles the last look needed
    last_want: Vec<Key>,
}

impl Default for St {
    fn default() -> Self {
        // Italy, until the phone knows better
        St {
            c: merc(42.5, 12.5),
            z: 5.5,
            w: 360.0,
            h: 640.0,
            cache: HashMap::new(),
            tick: 0,
            tiles: None,
            failed: HashMap::new(),
            me: None,
            pin: None,
            results: Vec::new(),
            marks: false,
            route: None,
            dest: None,
            nav: Nav::default(),
            dark: false,
            alive: None,
            located_once: false,
            last_want: Vec::new(),
        }
    }
}

thread_local! {
    static ST: Rc<RefCell<St>> = Rc::new(RefCell::new(St::default()));
    static SOON: slint::Timer = slint::Timer::default();
    static TOAST: slint::Timer = slint::Timer::default();
    /// a 3D picture is on its way to the screen: the painter waits for it
    static SHOWN: std::sync::Arc<std::sync::atomic::AtomicBool> = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
}

fn st() -> Rc<RefCell<St>> {
    ST.with(|s| s.clone())
}

fn scale_px(z: f64) -> f64 {
    256.0 * 2f64.powf(z)
}

/// A point of the world in the anchor's pixels
fn ap(s: &St, lat: f64, lon: f64) -> (f32, f32) {
    let (x, y) = merc(lat, lon);
    let k = scale_px(s.z);
    (((x - s.c.0) * k) as f32, ((y - s.c.1) * k) as f32)
}

fn toast(ui: &Win, t: &str) {
    let m = ui.global::<Maps>();
    m.set_toast(t.into());
    let w = ui.as_weak();
    let t = t.to_string();
    TOAST.with(|tm| {
        tm.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(3000), move || {
            if let Some(ui) = w.upgrade() {
                let m = ui.global::<Maps>();
                if m.get_toast() == t.as_str() {
                    m.set_toast("".into());
                }
            }
        })
    });
}

/// The map again, after a move, a zoom or a tile that came in. With
/// `anchor`, the finger has lifted: the anchor moves to where the map is
fn refresh(ui: &Win, anchor: bool) {
    let m = ui.global::<Maps>();
    let sw = st();
    let mut s = sw.borrow_mut();
    s.w = (m.get_view_w() as f64).max(100.0);
    s.h = (m.get_view_h() as f64).max(100.0);
    let (px, py, sc) = (m.get_pan_x() as f64, m.get_pan_y() as f64, (m.get_scale() as f64).max(0.01));
    // where the eye is now: the anchor plus the move not yet taken in
    let k0 = scale_px(s.z);
    let mut eye = (s.c.0 + px / k0, s.c.1 + py / k0);
    let mut ez = (s.z + sc.log2()).clamp(MIN_Z, MAX_Z);
    eye.1 = eye.1.clamp(0.0, 1.0);
    eye.0 = eye.0.rem_euclid(1.0);
    if anchor {
        s.c = eye;
        s.z = ez;
        m.set_pan_x(0.0);
        m.set_pan_y(0.0);
        m.set_scale(1.0);
    } else {
        ez = ez.clamp(MIN_Z, MAX_Z);
    }
    let level = (ez + 0.3).floor().clamp(0.0, MAX_Z) as u32;
    let n = 1u32 << level;
    let tile_px = 256.0 * 2f64.powf(ez - level as f64);
    let (cx, cy) = (eye.0 * n as f64, eye.1 * n as f64);
    let hx = s.w / 2.0 / tile_px + 1.0;
    let hy = s.h / 2.0 / tile_px + 1.0;
    let k = scale_px(s.z);
    let mut want: Vec<(f64, Key)> = Vec::new();
    let dark = s.dark;
    for ty in ((cy - hy).floor() as i64)..=((cy + hy).floor() as i64) {
        if ty < 0 || ty >= n as i64 {
            continue;
        }
        for tx in ((cx - hx).floor() as i64)..=((cx + hx).floor() as i64) {
            let x = tx.rem_euclid(n as i64) as u32;
            let d = (tx as f64 + 0.5 - cx).powi(2) + (ty as f64 + 0.5 - cy).powi(2);
            want.push((d, Key { z: level, x, y: ty as u32, dark }));
        }
    }
    // the farthest first: the queue does the last asked first
    want.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    s.tick += 1;
    let tick = s.tick;
    let mut out: Vec<MapTile> = Vec::new();
    let mut missing = Vec::new();
    let (c0, c1) = s.c;
    let place = move |z: u32, x: u32, y: u32, wrap: f64| -> (f32, f32, f32) {
        let nn = (1u32 << z) as f64;
        let ax = ((x as f64 / nn + wrap - c0) * k) as f32;
        let ay = ((y as f64 / nn - c1) * k) as f32;
        (ax, ay, (k / nn) as f32)
    };
    // what is missing is covered by a bigger tile already drawn, blurred
    // for a moment instead of an empty square
    let mut under: Vec<MapTile> = Vec::new();
    for (_, key) in &want {
        if s.cache.contains_key(key) {
            continue;
        }
        missing.push(*key);
        for up in 1..=4u32 {
            if up > key.z {
                break;
            }
            let pk = Key { z: key.z - up, x: key.x >> up, y: key.y >> up, dark };
            if let Some((img, _, _)) = s.cache.get(&pk) {
                let wrap = tile_wrap(cx, key.x, n) as f64;
                let (ax, ay, size) = place(pk.z, pk.x, pk.y, wrap);
                if !under.iter().any(|t| t.ax == ax && t.ay == ay && t.size == size) {
                    under.push(MapTile { ax, ay, size, img: img.clone() });
                }
                break;
            }
        }
    }
    out.extend(under);
    let mut labels: Vec<(f32, f32, String, i32)> = Vec::new();
    let keys: Vec<Key> = want.iter().map(|w| w.1).collect();
    s.last_want = keys.clone();
    for key in &keys {
        let wrap = tile_wrap(cx, key.x, n) as f64;
        let (ax, ay, size) = place(key.z, key.x, key.y, wrap);
        if let Some(e) = s.cache.get_mut(key) {
            e.2 = tick;
            out.push(MapTile { ax, ay, size, img: e.0.clone() });
            for l in &e.1 {
                labels.push((ax + l.x * size, ay + l.y * size, l.text.clone(), l.kind));
            }
        }
    }
    // names: the most important first, none on top of another
    labels.sort_by_key(|l| l.3);
    let mut placed: Vec<(f32, f32, f32)> = Vec::new();
    let mut lab = Vec::new();
    let sc32 = if anchor { 1.0 } else { sc as f32 };
    for (x, y, t, kind) in labels {
        let wdt = (t.chars().count() as f32 * if kind <= 1 { 9.0 } else { 7.0 } + 12.0) / sc32;
        if placed.iter().any(|(px, py, pw)| (px - x).abs() < (pw + wdt) / 2.0 && (py - y).abs() < 22.0 / sc32) {
            continue;
        }
        placed.push((x, y, wdt));
        lab.push(MapLabel { ax: x, ay: y, text: t.into(), kind });
        if lab.len() >= 48 {
            break;
        }
    }
    m.set_tiles(ModelRc::new(VecModel::from(out)));
    m.set_labels(ModelRc::new(VecModel::from(lab)));
    m.set_level_hint(ez as f32);
    // you, the pin and the way, in the anchor's pixels
    if let Some((la, lo)) = s.me {
        let (x, y) = ap(&s, la, lo);
        m.set_me_x(x);
        m.set_me_y(y);
        m.set_has_me(true);
    } else {
        m.set_has_me(false);
    }
    let mk: Vec<MapMark> = if s.marks && !m.get_navigating() {
        s.results.iter().map(|p| {
            let (x, y) = ap(&s, p.lat, p.lon);
            MapMark { x, y }
        }).collect()
    } else {
        Vec::new()
    };
    m.set_marks(ModelRc::new(VecModel::from(mk)));
    if let Some(p) = s.pin.clone().or_else(|| s.dest.clone()) {
        let (x, y) = ap(&s, p.lat, p.lon);
        m.set_pin_x(x);
        m.set_pin_y(y);
        m.set_has_pin(true);
    } else {
        m.set_has_pin(false);
    }
    if anchor || m.get_route_path().is_empty() {
        let path = s.route.as_ref().map(|r| route_path(&s, r)).unwrap_or_default();
        m.set_has_route(!path.is_empty());
        m.set_route_path(path.into());
    }
    // the cache stays small: the tiles not seen for longest go
    if s.cache.len() > KEEP {
        let mut ages: Vec<(u64, Key)> = s.cache.iter().map(|(k, v)| (v.2, *k)).collect();
        ages.sort_by_key(|a| a.0);
        let drop = s.cache.len() - KEEP;
        for (_, k) in ages.into_iter().take(drop) {
            s.cache.remove(&k);
        }
    }
    // tiles that failed (no network) are asked again after a while
    let now = std::time::Instant::now();
    missing.retain(|k| s.failed.get(k).is_none_or(|t| now.duration_since(*t).as_secs() > 8));
    let mut ask: Vec<Key> = keys.iter().filter(|k| missing.contains(k)).copied().collect();
    // the next level in too, around the middle, while zooming in
    if !anchor && sc > 1.2 {
        ask.retain(|k| k.z == level);
    }
    if let Some(t) = s.tiles.as_ref() {
        if HOST.get().is_none_or(|h| (h.net_ok)()) {
            t.want(&ask);
        }
    }
}

/// Which copy of the world a tile column belongs to, near the eye (the map
/// goes round: east of Japan comes America again)
fn tile_wrap(cx: f64, x: u32, n: u32) -> i64 {
    let base = (cx / n as f64).floor() as i64;
    let mut best = base;
    let mut bd = f64::MAX;
    for w in [base - 1, base, base + 1] {
        let d = ((w as f64 * n as f64 + x as f64 + 0.5) - cx).abs();
        if d < bd {
            bd = d;
            best = w;
        }
    }
    best
}

/// The way, as a line in the anchor's pixels, without points closer than a
/// pixel to the one before
fn route_path(s: &St, r: &Route) -> String {
    let mut out = String::new();
    let mut last: Option<(f32, f32)> = None;
    for (i, (la, lo)) in r.points.iter().enumerate() {
        let (x, y) = ap(s, *la, *lo);
        if let Some((lx, ly)) = last {
            if (lx - x).abs() < 1.5 && (ly - y).abs() < 1.5 && i + 1 < r.points.len() {
                continue;
            }
        }
        out.push_str(&format!("{}{:.1} {:.1} ", if last.is_none() { "M" } else { "L" }, x, y));
        last = Some((x, y));
    }
    out
}

/// Look at a point (with a zoom), from the next move on
fn go_to(ui: &Win, lat: f64, lon: f64, z: Option<f64>) {
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        s.c = merc(lat, lon);
        if let Some(z) = z {
            s.z = z.clamp(MIN_Z, MAX_Z);
        }
    }
    let m = ui.global::<Maps>();
    m.set_pan_x(0.0);
    m.set_pan_y(0.0);
    m.set_scale(1.0);
    refresh(ui, true);
}

fn soon(ui: &Win) {
    let w = ui.as_weak();
    SOON.with(|t| {
        if !t.running() {
            t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(60), move || {
                if let Some(ui) = w.upgrade() {
                    let gest = ui.global::<Maps>().get_gesturing();
                    refresh(&ui, !gest);
                }
            });
        }
    });
}

fn tile_done(ui: &Win, d: Done) {
    let sw = st();
    {
        let mut s = sw.borrow_mut();
        match d.pixels {
            Some(px) => {
                s.failed.remove(&d.key);
                let img = slint::Image::from_rgba8_premultiplied(px);
                let t = s.tick;
                s.cache.insert(d.key, (img, d.labels, t));
            }
            None => {
                s.failed.insert(d.key, std::time::Instant::now());
                drop(s);
                let m = ui.global::<Maps>();
                if m.get_tiles().row_count() == 0 {
                    m.set_offline(true);
                }
                return;
            }
        }
    }
    ui.global::<Maps>().set_offline(false);
    soon(ui);
}

// ---- you, on the map ----

fn location_loop(ui: &Win) {
    let w = ui.as_weak();
    std::thread::spawn(move || loop {
        let Some(h) = HOST.get() else { return };
        let nav = NAV_ON.load(std::sync::atomic::Ordering::Relaxed);
        let alive = ALIVE.load(std::sync::atomic::Ordering::Relaxed);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        // only while the app is on screen with the screen lit, or guiding:
        // left open under a dark screen it kept the GPS and Wi-Fi lookups
        // going all night (10/12, the 735 flat by the morning)
        if nav || (now.saturating_sub(alive) < 8 && (h.awake)()) {
            if let Some(p) = (h.location)().filter(|(a, b)| *a != 0.0 || *b != 0.0) {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        fix(&ui, p);
                    }
                });
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(if nav { 1000 } else { 2500 }));
    });
}

static NAV_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ALIVE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LOOP: std::sync::Once = std::sync::Once::new();

fn fix(ui: &Win, p: (f64, f64)) {
    let m = ui.global::<Maps>();
    let first;
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        first = !s.located_once;
        s.located_once = true;
        s.me = Some(p);
    }
    m.set_locating(false);
    if first && m.get_want_locate() {
        m.set_want_locate(false);
        go_to(ui, p.0, p.1, Some(16.0));
    } else if m.get_follow() {
        let z = if m.get_navigating() { Some(17.0) } else { None };
        go_to(ui, p.0, p.1, z);
    } else {
        refresh(ui, false);
    }
    if m.get_navigating() {
        guide(ui, p);
    }
}

// ---- the way and the guidance ----

fn steps_model(r: &Route) -> ModelRc<MapStep> {
    let v: Vec<MapStep> = r.steps.iter().map(|s| MapStep { text: s.text.clone().into(), dist: if s.meters > 0.0 { dist_text(s.meters).into() } else { "".into() }, kind: s.kind }).collect();
    ModelRc::new(VecModel::from(v))
}

fn ask_route(ui: &Win, quiet: bool) {
    let m = ui.global::<Maps>();
    let (from, to, mode) = {
        let sw = st();
        let s = sw.borrow();
        let Some(d) = s.dest.clone() else { return };
        let Some(me) = s.me else {
            drop(s);
            m.set_routing(false);
            toast(ui, &tr("Waiting for your position: turn on the location and step outside"));
            m.invoke_locate();
            return;
        };
        (me, (d.lat, d.lon), m.get_mode())
    };
    m.set_routing(true);
    let w = ui.as_weak();
    let lg = lang();
    std::thread::spawn(move || {
        let r = net::route(from, to, mode, &lg);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let m = ui.global::<Maps>();
            m.set_routing(false);
            match r {
                Ok(r) => {
                    m.set_route_time(time_text(r.secs).into());
                    m.set_route_dist(dist_text(r.meters).into());
                    m.set_route_eta(clock_in(r.secs).into());
                    m.set_steps(steps_model(&r));
                    m.set_route_shown(true);
                    let fit = !quiet;
                    let pts = r.points.clone();
                    {
                        let sw = st();
                        let mut s = sw.borrow_mut();
                        s.route = Some(r);
                        s.nav.said = -1;
                        s.nav.alerted = -1;
                        s.nav.off = 0;
                    }
                    m.set_route_path("".into());
                    if fit {
                        fit_points(&ui, &pts);
                    } else {
                        refresh(&ui, false);
                    }
                    if m.get_navigating() {
                        if let Some(me) = st().borrow().me {
                            guide(&ui, me);
                        }
                    }
                }
                Err(e) => {
                    if !quiet {
                        let e = if e.to_lowercase().contains("no path") || e.to_lowercase().contains("no route") || e.contains("442") { tr("No way found between these two points") } else { tr("Directions are not available now. Check the connection") };
                        toast(&ui, &e);
                    }
                }
            }
        });
    });
}

/// The whole way on screen
fn fit_points(ui: &Win, pts: &[(f64, f64)]) {
    if pts.is_empty() {
        return;
    }
    let ms: Vec<(f64, f64)> = pts.iter().map(|p| merc(p.0, p.1)).collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in &ms {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    let (w, h) = {
        let s = st();
        let s = s.borrow();
        (s.w, s.h)
    };
    // room for the search bar on top and the sheet below
    let zx = ((w - 60.0) / 256.0 / (x1 - x0).max(1e-9)).log2();
    let zy = ((h * 0.5) / 256.0 / (y1 - y0).max(1e-9)).log2();
    let z = zx.min(zy).clamp(MIN_Z, 17.0);
    let (lat, lon) = unmerc((x0 + x1) / 2.0, (y0 + y1) / 2.0 + (h * 0.12) / scale_px(z));
    go_to(ui, lat, lon, Some(z));
}

/// One position while guiding: which turn comes, how far, what to say
fn guide(ui: &Win, me: (f64, f64)) {
    let m = ui.global::<Maps>();
    let sw = st();
    let mut s = sw.borrow_mut();
    let Some(r) = s.route.clone() else { return };
    // the nearest point of the way
    let (mut best, mut bi, mut bt) = (f64::MAX, 0usize, 0.0);
    for i in 0..r.points.len().saturating_sub(1) {
        let (p, t) = nearest(me, r.points[i], r.points[i + 1]);
        let d = meters(me, p);
        if d < best {
            best = d;
            bi = i;
            bt = t;
        }
    }
    let walk = m.get_mode() == 1;
    feed_3d(ui, &s, &r, bi, bt);
    // off the way: three positions in a row, then a new way from here
    if best > if walk { 35.0 } else { 50.0 } {
        s.nav.off += 1;
        if s.nav.off >= 3 && s.nav.last_reroute.is_none_or(|t| t.elapsed().as_secs() > 12) {
            s.nav.off = 0;
            s.nav.last_reroute = Some(std::time::Instant::now());
            drop(s);
            m.set_nav_then(tr("Finding a new way…").into());
            if let Some(h) = HOST.get() {
                if m.get_voice() {
                    (h.speak)(&tr("Recalculating"));
                }
            }
            ask_route(ui, true);
            return;
        }
    } else {
        s.nav.off = 0;
    }
    // the turn after where you are
    let along = |from_i: usize, from_t: f64, to_i: usize| -> f64 {
        let mut d = 0.0;
        if to_i <= from_i {
            return 0.0;
        }
        d += meters(r.points[from_i], r.points[from_i + 1]) * (1.0 - from_t);
        for i in from_i + 1..to_i.min(r.points.len() - 1) {
            d += meters(r.points[i], r.points[i + 1]);
        }
        d
    };
    let next = r.steps.iter().enumerate().find(|(_, st)| st.begin > bi).map(|(i, _)| i);
    let left_m = along(bi, bt, r.points.len() - 1);
    // arrived
    if left_m < 25.0 || next.is_none() {
        drop(s);
        m.set_nav_text(tr("You have arrived").into());
        m.set_nav_dist("".into());
        m.set_nav_kind(4);
        if let Some(h) = HOST.get() {
            if m.get_voice() {
                (h.speak)(&tr("You have arrived"));
            }
        }
        stop_nav(ui);
        toast(ui, &tr("You have arrived"));
        return;
    }
    let ni = next.unwrap_or(0);
    let st = &r.steps[ni];
    let to_turn = along(bi, bt, st.begin);
    let total_secs: f64 = r.steps[ni..].iter().map(|x| x.secs).sum::<f64>() + if r.meters > 0.0 { r.secs * (to_turn / r.meters) } else { 0.0 };
    m.set_nav_text(st.text.clone().into());
    m.set_nav_dist(dist_text(to_turn).into());
    m.set_nav_kind(st.kind);
    m.set_nav_then(r.steps.get(ni + 1).map(|x| x.text.clone()).unwrap_or_default().into());
    m.set_nav_left(format!("{} · {}", time_text(total_secs), dist_text(left_m)).into());
    m.set_nav_eta(clock_in(total_secs).into());
    // what is said, and when
    let (alert_at, say_at) = if walk { (120.0, 25.0) } else { (600.0, 160.0) };
    let mut say = None;
    if to_turn < say_at && s.nav.said != ni as i64 {
        s.nav.said = ni as i64;
        say = Some(if st.say_before.is_empty() { st.text.clone() } else { st.say_before.clone() });
    } else if to_turn < alert_at && to_turn > say_at * 1.6 && s.nav.alerted != ni as i64 && !st.say_alert.is_empty() {
        s.nav.alerted = ni as i64;
        say = Some(format!("{} {}", tr("In"), dist_text(to_turn)) + ", " + &st.say_alert);
    }
    drop(s);
    if let (Some(t), Some(h)) = (say, HOST.get()) {
        if m.get_voice() {
            (h.speak)(&t);
        }
    }
}

/// The 3D view follows the car along the way: where it is on it now, and
/// how fast it goes (from the last two fixes)
fn feed_3d(ui: &Win, s: &St, r: &Route, bi: usize, bt: f64) {
    let m = ui.global::<Maps>();
    let Ok(mut f) = nav3d::follow().lock() else { return };
    let same = f.route.len() == r.points.len() && f.route.first() == r.points.first() && f.route.last() == r.points.last();
    if !same {
        f.route = std::sync::Arc::new(r.points.clone());
        f.cum = std::sync::Arc::new(nav3d::cumulative(&r.points));
        f.t0 = None;
        f.v = 0.0;
    }
    let seg = if bi + 1 < f.cum.len() { f.cum[bi + 1] - f.cum[bi] } else { 0.0 };
    let d = f.cum.get(bi).copied().unwrap_or(0.0) + seg * bt;
    let now = std::time::Instant::now();
    if let Some(t0) = f.t0 {
        let dt = now.duration_since(t0).as_secs_f64();
        if dt > 0.2 {
            let v = ((d - f.d0) / dt).clamp(0.0, 70.0);
            f.v = if d < f.d0 { 0.0 } else { f.v * 0.5 + v * 0.5 };
        }
    }
    f.d0 = d;
    f.t0 = Some(now);
    f.on = m.get_navigating() && m.get_view_3d();
    f.awake = HOST.get().is_none_or(|h| (h.awake)());
    f.dark = s.dark;
    f.w = m.get_view_w().max(1.0) as u32;
    f.h = m.get_view_h().max(1.0) as u32;
    drop(f);
    let shown = SHOWN.with(|x| x.clone());
    let w = ui.as_weak();
    nav3d::start(shown.clone(), move |buf| {
        let w = w.clone();
        let shown = shown.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = w.upgrade() {
                let m = ui.global::<Maps>();
                m.set_nav_frame(slint::Image::from_rgba8_premultiplied(buf));
                m.set_nav_3d_ready(true);
            }
            shown.store(false, std::sync::atomic::Ordering::Release);
        });
    });
}

fn stop_nav(ui: &Win) {
    let m = ui.global::<Maps>();
    m.set_navigating(false);
    m.set_nav_3d_ready(false);
    if let Ok(mut f) = nav3d::follow().lock() {
        f.on = false;
    }
    NAV_ON.store(false, std::sync::atomic::Ordering::Relaxed);
    let sw = st();
    let mut s = sw.borrow_mut();
    s.nav = Nav::default();
}

fn push_results(ui: &Win, s: &St) {
    let here = s.me.unwrap_or_else(|| unmerc(s.c.0, s.c.1));
    let v: Vec<MapPlace> = s.results.iter().map(|p| MapPlace { name: p.name.clone().into(), sub: p.sub.clone().into(), dist: dist_text(meters(here, (p.lat, p.lon))).into() }).collect();
    ui.global::<Maps>().set_results(ModelRc::new(VecModel::from(v)));
}

fn show_place(ui: &Win, p: Place) {
    let m = ui.global::<Maps>();
    m.set_place_name(p.name.clone().into());
    m.set_place_sub(p.sub.clone().into());
    let d = st().borrow().me.map(|me| dist_text(meters(me, (p.lat, p.lon)))).unwrap_or_default();
    m.set_place_dist(d.into());
    m.set_place_open(true);
    m.set_route_shown(false);
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        s.pin = Some(p.clone());
        s.route = None;
    }
    m.set_route_path("".into());
    let z = st().borrow().z.max(15.0);
    go_to(ui, p.lat, p.lon, Some(z));
}

/// Look somewhere and start there (the screenshots, the first opening)
pub fn wire(ui: &Win) {
    let m = ui.global::<Maps>();
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        s.dark = want_dark(ui);
        if s.tiles.is_none() {
            let w = ui.as_weak();
            s.tiles = Some(Tiles::start(move |d| {
                let w = w.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        tile_done(&ui, d);
                    }
                });
            }));
        }
    }
    let w = ui.as_weak();
    m.on_opened(move || {
        let Some(ui) = w.upgrade() else { return };
        apply_prefs(&ui);
        ALIVE.store(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
        let w2 = ui.as_weak();
        LOOP.call_once(|| {
            if let Some(ui) = w2.upgrade() {
                location_loop(&ui);
            }
        });
        if HOST.get().is_some_and(|h| !(h.net_ok)()) {
            toast(&ui, &tr("Network is turned off for Maps in Settings > Apps"));
        }
        // the first time: where you are, if the location is on
        let first = !st().borrow().located_once && st().borrow().alive.is_none();
        st().borrow_mut().alive = Some(std::time::Instant::now());
        if first && HOST.get().is_some_and(|h| (h.gps_on)()) {
            ui.global::<Maps>().set_want_locate(true);
        }
        refresh(&ui, true);
    });
    m.on_alive(|| {
        ALIVE.store(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    });
    let w = ui.as_weak();
    m.on_moved(move || {
        if let Some(ui) = w.upgrade() {
            ui.global::<Maps>().set_follow(false);
            soon(&ui);
        }
    });
    let w = ui.as_weak();
    m.on_settle(move || {
        if let Some(ui) = w.upgrade() {
            refresh(&ui, true);
        }
    });
    let w = ui.as_weak();
    m.on_zoom_by(move |f, fx, fy| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        refresh(&ui, true);
        // the point under the finger stays where it is
        let f = f as f64;
        let (dx, dy) = (fx as f64, fy as f64);
        {
            let sw = st();
            let mut s = sw.borrow_mut();
            let k = scale_px(s.z);
            let nz = (s.z + f.log2()).clamp(MIN_Z, MAX_Z);
            let k2 = scale_px(nz);
            s.c.0 += dx / k - dx / k2;
            s.c.1 += dy / k - dy / k2;
            s.z = nz;
        }
        m.set_pan_x(0.0);
        m.set_pan_y(0.0);
        m.set_scale(1.0);
        refresh(&ui, true);
    });
    let w = ui.as_weak();
    m.on_locate(move || {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        let Some(h) = HOST.get() else { return };
        if !(h.gps_on)() {
            m.set_gps_ask(true);
            return;
        }
        m.set_follow(true);
        let me = st().borrow().me;
        match me {
            Some((la, lo)) => {
                let z = st().borrow().z.max(16.0);
                go_to(&ui, la, lo, Some(z));
            }
            None => {
                m.set_locating(true);
                m.set_want_locate(true);
                toast(&ui, &tr("Finding your position. Outdoors it takes less"));
            }
        }
    });
    let w = ui.as_weak();
    m.on_gps_allow(move || {
        let Some(ui) = w.upgrade() else { return };
        ui.global::<Maps>().set_gps_ask(false);
        if let Some(h) = HOST.get() {
            (h.gps_enable)(&ui);
        }
        let m = ui.global::<Maps>();
        m.set_locating(true);
        m.set_want_locate(true);
        m.set_follow(true);
    });
    let w = ui.as_weak();
    m.on_search(move |q| {
        let Some(ui) = w.upgrade() else { return };
        let q = q.trim().to_string();
        if q.is_empty() {
            return;
        }
        let m = ui.global::<Maps>();
        m.set_busy(true);
        let near = {
            let s = st();
            let s = s.borrow();
            s.me.unwrap_or_else(|| unmerc(s.c.0, s.c.1))
        };
        let w = ui.as_weak();
        let lg = lang();
        std::thread::spawn(move || {
            let r = net::search(&q, near, &lg);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let m = ui.global::<Maps>();
                m.set_busy(false);
                match r {
                    Ok(list) => {
                        m.set_no_results(list.is_empty());
                        let sw = st();
                        let mut s = sw.borrow_mut();
                        s.results = list;
                        s.marks = true;
                        m.set_near_kind(-1);
                        push_results(&ui, &s);
                    }
                    Err(_) => toast(&ui, &tr("Search is not available now. Check the connection")),
                }
            });
        });
    });
    let w = ui.as_weak();
    m.on_near(move |k| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        // the same chip again: the dots go away
        if m.get_near_kind() == k {
            m.set_near_kind(-1);
            m.set_query("".into());
            {
                let sw = st();
                let mut s = sw.borrow_mut();
                s.results.clear();
                s.marks = false;
                push_results(&ui, &s);
            }
            refresh(&ui, true);
            return;
        }
        const TAGS: [&str; 7] = ["amenity=restaurant", "amenity=cafe", "shop=supermarket", "amenity=fuel", "amenity=pharmacy", "amenity=parking", "tourism=hotel"];
        let Some(tag) = TAGS.get(k as usize).copied() else { return };
        m.set_near_kind(k);
        m.set_busy(true);
        // around you when the phone knows where it is, else around the map
        let near = {
            let s = st();
            let s = s.borrow();
            s.me.unwrap_or_else(|| {
                let k0 = scale_px(s.z);
                unmerc(s.c.0 + m.get_pan_x() as f64 / k0, s.c.1 + m.get_pan_y() as f64 / k0)
            })
        };
        let label = m.get_query().to_string();
        let w = ui.as_weak();
        std::thread::spawn(move || {
            let r = net::nearby(tag, near);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = w.upgrade() else { return };
                let m = ui.global::<Maps>();
                m.set_busy(false);
                if m.get_near_kind() != k {
                    return;
                }
                match r {
                    Ok(mut list) if !list.is_empty() => {
                        for p in list.iter_mut() {
                            if p.name.is_empty() {
                                p.name = label.trim_end_matches('s').to_string();
                            }
                        }
                        // the map shows you and the nearest ones
                        let (mut la0, mut la1, mut lo0, mut lo1) = (near.0, near.0, near.1, near.1);
                        for p in list.iter().take(8) {
                            la0 = la0.min(p.lat);
                            la1 = la1.max(p.lat);
                            lo0 = lo0.min(p.lon);
                            lo1 = lo1.max(p.lon);
                        }
                        let (w_px, h_px) = ((m.get_view_w() as f64).max(200.0), (m.get_view_h() as f64).max(200.0));
                        let span_x = ((lo1 - lo0) / 360.0).max(1e-6);
                        let (y0, y1) = (merc(la1, lo0).1, merc(la0, lo0).1);
                        let span_y = (y1 - y0).max(1e-6);
                        let z = ((w_px * 0.8 / 256.0 / span_x).log2()).min((h_px * 0.6 / 256.0 / span_y).log2()).clamp(11.0, 17.0);
                        {
                            let sw = st();
                            let mut s = sw.borrow_mut();
                            s.results = list;
                            s.marks = true;
                            push_results(&ui, &s);
                        }
                        m.set_no_results(false);
                        m.set_follow(false);
                        go_to(&ui, (la0 + la1) / 2.0, (lo0 + lo1) / 2.0, Some(z));
                    }
                    Ok(_) => {
                        m.set_near_kind(-1);
                        toast(&ui, &tr("Nothing of this kind nearby"));
                    }
                    Err(_) => {
                        m.set_near_kind(-1);
                        toast(&ui, &tr("Search is not available now. Check the connection"));
                    }
                }
            });
        });
    });
    let w = ui.as_weak();
    m.on_tap(move |dx, dy| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        let (px, py, sc) = (m.get_pan_x(), m.get_pan_y(), m.get_scale());
        let mut best = (f32::MAX, None);
        for (i, mk) in m.get_marks().iter().enumerate() {
            let (x, y) = ((mk.x - px) * sc, (mk.y - py) * sc);
            let d = (x - dx).powi(2) + (y - dy).powi(2);
            if d < best.0 {
                best = (d, Some(i));
            }
        }
        if let (d, Some(i)) = best {
            if d < 30.0 * 30.0 {
                m.invoke_pick(i as i32);
            }
        }
    });
    let w = ui.as_weak();
    m.on_pick(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let p = st().borrow().results.get(i as usize).cloned();
        if let Some(p) = p {
            ui.global::<Maps>().set_searching(false);
            ui.global::<Maps>().set_follow(false);
            show_place(&ui, p);
        }
    });
    let w = ui.as_weak();
    m.on_hold(move |dx, dy| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        if m.get_navigating() {
            return;
        }
        let (lat, lon) = {
            let s = st();
            let s = s.borrow();
            let k = scale_px(s.z);
            let px = m.get_pan_x() as f64 + dx as f64 / m.get_scale() as f64;
            let py = m.get_pan_y() as f64 + dy as f64 / m.get_scale() as f64;
            unmerc(s.c.0 + px / k, s.c.1 + py / k)
        };
        let p = Place { name: tr("Dropped pin"), sub: format!("{lat:.5}, {lon:.5}"), lat, lon };
        m.set_follow(false);
        show_place(&ui, p.clone());
        let w = ui.as_weak();
        let lg = lang();
        std::thread::spawn(move || {
            if let Some(named) = net::name_of(lat, lon, &lg) {
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w.upgrade() else { return };
                    let same = st().borrow().pin.as_ref().is_some_and(|x| x.lat == lat && x.lon == lon);
                    if same {
                        let m = ui.global::<Maps>();
                        m.set_place_name(named.name.clone().into());
                        m.set_place_sub(if named.sub.is_empty() { p.sub.clone() } else { named.sub.clone() }.into());
                        st().borrow_mut().pin = Some(Place { lat, lon, ..named });
                    }
                });
            }
        });
    });
    let w = ui.as_weak();
    m.on_directions(move || {
        let Some(ui) = w.upgrade() else { return };
        {
            let sw = st();
            let mut s = sw.borrow_mut();
            s.dest = s.pin.clone();
        }
        ui.global::<Maps>().set_place_open(false);
        ask_route(&ui, false);
    });
    let w = ui.as_weak();
    m.on_set_mode(move |k| {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        if m.get_mode() == k {
            return;
        }
        m.set_mode(k);
        if st().borrow().dest.is_some() {
            ask_route(&ui, false);
        }
    });
    let w = ui.as_weak();
    m.on_start(move || {
        let Some(ui) = w.upgrade() else { return };
        let m = ui.global::<Maps>();
        m.set_navigating(true);
        m.set_steps_open(false);
        m.set_follow(true);
        NAV_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        let me = st().borrow().me;
        if let Some(me) = me {
            go_to(&ui, me.0, me.1, Some(17.0));
            guide(&ui, me);
        }
    });
    let w = ui.as_weak();
    m.on_stop(move || {
        if let Some(ui) = w.upgrade() {
            stop_nav(&ui);
        }
    });
    let w = ui.as_weak();
    m.on_settings(move || {
        if let (Some(ui), Some(h)) = (w.upgrade(), HOST.get()) {
            (h.settings)(&ui);
        }
    });
    let w = ui.as_weak();
    m.on_share(move || {
        let (Some(ui), Some(h)) = (w.upgrade(), HOST.get()) else { return };
        let p = { let s = st(); let s = s.borrow(); s.pin.clone().or_else(|| s.dest.clone()) };
        if let Some(p) = p {
            let link = format!("https://www.openstreetmap.org/?mlat={:.6}&mlon={:.6}#map=17/{:.6}/{:.6}", p.lat, p.lon, p.lat, p.lon);
            let text = if p.sub.is_empty() { format!("{}\n{link}", p.name) } else { format!("{}, {}\n{link}", p.name, p.sub) };
            (h.share)(&ui, &p.name, &text);
        }
    });
    let w = ui.as_weak();
    m.on_clear(move || {
        let Some(ui) = w.upgrade() else { return };
        stop_nav(&ui);
        let m = ui.global::<Maps>();
        m.set_place_open(false);
        m.set_route_shown(false);
        m.set_steps_open(false);
        {
            let sw = st();
            let mut s = sw.borrow_mut();
            s.pin = None;
            s.dest = None;
            s.route = None;
        }
        m.set_route_path("".into());
        refresh(&ui, true);
    });
}

/// The tiles of the view drawn here and now, without the threads (the
/// pictures made without an event loop)
fn fill_now(ui: &Win) {
    let Some((url, max)) = net::tile_source() else { return };
    let keys = st().borrow().last_want.clone();
    for key in keys {
        if st().borrow().cache.contains_key(&key) {
            continue;
        }
        let sz = key.z.min(max);
        let sh = key.z - sz;
        let Some(data) = net::tile(&url, sz, key.x >> sh, key.y >> sh) else { continue };
        if let Some((rgba, labels)) = super::render::draw(&data, key.z, key.x, key.y, sz, key.dark) {
            let img = slint::Image::from_rgba8_premultiplied(slint::SharedPixelBuffer::clone_from_slice(&rgba, super::render::PX, super::render::PX));
            let sw = st();
            let mut s = sw.borrow_mut();
            let t = s.tick;
            s.cache.insert(key, (img, labels, t));
        }
    }
    refresh(ui, true);
}

/// The view for the pictures: a city, a place picked and the way to it
pub fn demo(ui: &Win, mode: &str) {
    let m = ui.global::<Maps>();
    let sw = st();
    {
        let mut s = sw.borrow_mut();
        s.me = Some((45.7255, 8.6290));
    }
    m.set_has_me(true);
    match mode {
        "route" | "nav" => {
            let pts = vec![(45.7255, 8.6290), (45.7262, 8.6301), (45.7270, 8.6310), (45.7281, 8.6322), (45.7296, 8.6330), (45.7310, 8.6345), (45.7318, 8.6360)];
            let r = Route {
                points: pts,
                steps: vec![
                    net::Step { text: "Dirigiti a nord-est su Via Roma.".into(), kind: 1, begin: 0, meters: 320.0, secs: 50.0, ..Default::default() },
                    net::Step { text: "Svolta a destra su Via Matteotti.".into(), kind: 10, begin: 3, meters: 450.0, secs: 70.0, ..Default::default() },
                    net::Step { text: "Sei arrivato a destinazione.".into(), kind: 4, begin: 6, ..Default::default() },
                ],
                meters: 770.0,
                secs: 120.0,
            };
            let dest = Place { name: "Lungolago di Sesto Calende".into(), sub: "Sesto Calende, Lombardia".into(), lat: 45.7318, lon: 8.6360 };
            {
                let mut s = sw.borrow_mut();
                s.dest = Some(dest);
                s.route = Some(r.clone());
            }
            m.set_route_time(time_text(r.secs).into());
            m.set_route_dist(dist_text(r.meters).into());
            m.set_route_eta(clock_in(r.secs).into());
            m.set_steps(steps_model(&r));
            m.set_route_shown(true);
            if mode == "nav" {
                m.set_navigating(true);
                m.set_nav_text("Svolta a destra su Via Matteotti.".into());
                m.set_nav_dist("120 m".into());
                m.set_nav_kind(10);
                m.set_nav_then("Sei arrivato a destinazione.".into());
                m.set_nav_left(format!("{} · {}", time_text(95.0), dist_text(560.0)).into());
                m.set_nav_eta(clock_in(95.0).into());
            }
            drop(sw);
            go_to(ui, 45.7285, 8.6325, Some(16.0));
            fill_now(ui);
        }
        "search" => {
            m.set_searching(true);
            m.set_query("gelateria".into());
            let list = vec![
                Place { name: "Gelateria del Lago".into(), sub: "Via Roma 12, Sesto Calende".into(), lat: 45.727, lon: 8.632 },
                Place { name: "Gelateria Pinguino".into(), sub: "Piazza Mazzini 3, Sesto Calende".into(), lat: 45.726, lon: 8.630 },
                Place { name: "La Gelateria".into(), sub: "Corso Sempione 40, Castelletto sopra Ticino".into(), lat: 45.720, lon: 8.640 },
            ];
            {
                let mut s = sw.borrow_mut();
                s.results = list;
                push_results(ui, &s);
            }
        }
        _ => {
            drop(sw);
            go_to(ui, 45.7255, 8.6290, Some(15.0));
            fill_now(ui);
        }
    }
}
