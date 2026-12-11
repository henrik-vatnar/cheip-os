//! Guiding in 3D: the road ahead seen from behind and above the car, as the
//! big map apps do. The ground (parks, water, roads, the way in blue) is laid
//! flat in perspective, the buildings stand up with their height, farther
//! things fade into the sky.
//!
//! Slint draws in 2D only, so the picture is made here with tiny-skia on its
//! own thread, at the interface's logical size (half the pixels of the
//! phone, a quarter of the work), and shown as one image. Between two GPS
//! fixes (one a second) the car moves along the way at the speed it had, so
//! the picture slides on smoothly instead of jumping once a second.
use super::mvt::{self, Layer};
use super::net;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect, SpreadMode, Transform};

/// The level the data is read at: streets and buildings are all there
const Z: u32 = 14;
/// metres of a Mercator unit (the whole world, 0 to 1) at the equator
const EARTH: f64 = 40_075_016.686;
/// the camera: this high, this far behind the car, looking down this much
const CAM_H: f64 = 95.0;
const CAM_BACK: f64 = 80.0;
const PITCH_DEG: f64 = 40.0;
const NEAR: f64 = 2.0;
/// how far things are drawn (metres): ground, roads, buildings
const FAR_GROUND: f64 = 1400.0;
const FAR_ROADS: f64 = 1100.0;
const FAR_BUILD: f64 = 380.0;
/// where the car stands on the picture, from the top
const CAR_AT: f64 = 0.70;

/// What the guidance tells the painter, updated at every fix
#[derive(Clone, Default)]
pub struct Follow {
    pub on: bool,
    pub awake: bool,
    pub dark: bool,
    pub w: u32,
    pub h: u32,
    /// the way, latitude and longitude, and the metres from its start
    pub route: Arc<Vec<(f64, f64)>>,
    pub cum: Arc<Vec<f64>>,
    /// where along the way the last fix was, and the speed then (m/s)
    pub d0: f64,
    pub v: f64,
    pub t0: Option<Instant>,
}

pub fn follow() -> &'static Arc<Mutex<Follow>> {
    static F: std::sync::OnceLock<Arc<Mutex<Follow>>> = std::sync::OnceLock::new();
    F.get_or_init(|| Arc::new(Mutex::new(Follow::default())))
}

/// metres from the start of the way at each of its points
pub fn cumulative(pts: &[(f64, f64)]) -> Vec<f64> {
    let mut out = Vec::with_capacity(pts.len());
    let mut d = 0.0;
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            d += meters(pts[i - 1], *p);
        }
        out.push(d);
    }
    out
}

fn meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let k = (a.0.to_radians().cos() + b.0.to_radians().cos()) / 2.0;
    let dy = (b.0 - a.0) * 110_574.0;
    let dx = (b.1 - a.1) * 111_320.0 * k;
    (dx * dx + dy * dy).sqrt()
}

fn merc(lat: f64, lon: f64) -> (f64, f64) {
    let s = lat.clamp(-85.0, 85.0).to_radians().sin();
    ((lon + 180.0) / 360.0, 0.5 - ((1.0 + s) / (1.0 - s)).ln() / (4.0 * std::f64::consts::PI))
}

/// The point `d` metres along the way
fn at(route: &[(f64, f64)], cum: &[f64], d: f64) -> (f64, f64) {
    if route.is_empty() {
        return (0.0, 0.0);
    }
    if d <= 0.0 || route.len() == 1 {
        return route[0];
    }
    let i = cum.partition_point(|c| *c < d).clamp(1, route.len() - 1);
    let (a, b) = (route[i - 1], route[i]);
    let seg = (cum[i] - cum[i - 1]).max(0.001);
    let t = ((d - cum[i - 1]) / seg).clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// Direction of travel in degrees from north, clockwise
fn bearing(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dy = (b.0 - a.0) * 110_574.0;
    let dx = (b.1 - a.1) * 111_320.0 * a.0.to_radians().cos();
    dx.atan2(dy).to_degrees()
}

// ---- the map data, in Mercator units, kept for the tiles around ----

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Town,
    Green,
    Wood,
    Water,
    Road(f32, u8),
    Path,
    Building(f32, f32),
}

struct Shape {
    kind: Kind,
    parts: Vec<Vec<(f64, f64)>>,
    /// bounding box, Mercator
    bb: (f64, f64, f64, f64),
}

fn shapes_of(layers: &[Layer], tx: u32, ty: u32, z: u32) -> Vec<Shape> {
    let n = (1u64 << z) as f64;
    let mut out = Vec::new();
    for l in layers {
        let ext = l.extent.max(1) as f64;
        for f in &l.features {
            let kind = match l.name.as_str() {
                "water" => Kind::Water,
                "park" => Kind::Green,
                "landuse" => match f.str("class") {
                    "residential" | "suburb" | "neighbourhood" | "commercial" | "retail" | "industrial" => Kind::Town,
                    "cemetery" | "grass" | "park" | "playground" | "stadium" | "pitch" => Kind::Green,
                    _ => continue,
                },
                "landcover" => match f.str("class") {
                    "wood" | "forest" => Kind::Wood,
                    "grass" | "wetland" => Kind::Green,
                    _ => continue,
                },
                "building" => {
                    if f.str("hide_3d") == "true" {
                        continue;
                    }
                    let h = f.num("render_height");
                    let h = if h > 0.0 { h } else { 9.0 };
                    Kind::Building(h.min(300.0) as f32, f.num("render_min_height").max(0.0) as f32)
                }
                "transportation" => {
                    if f.kind != 2 || f.str("brunnel") == "tunnel" {
                        continue;
                    }
                    match f.str("class") {
                        "motorway" => Kind::Road(15.0, 3),
                        "trunk" | "primary" => Kind::Road(12.0, 2),
                        "secondary" => Kind::Road(10.0, 1),
                        "tertiary" => Kind::Road(9.0, 1),
                        "minor" | "residential" | "unclassified" => Kind::Road(7.0, 0),
                        "service" | "track" => Kind::Road(4.5, 0),
                        "path" | "footway" | "cycleway" | "pedestrian" | "steps" | "bridleway" => Kind::Path,
                        _ => continue,
                    }
                }
                _ => continue,
            };
            let mut bb = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            let parts: Vec<Vec<(f64, f64)>> = f
                .parts
                .iter()
                .map(|p| {
                    p.iter()
                        .map(|&(u, v)| {
                            let x = (tx as f64 + u as f64 / ext) / n;
                            let y = (ty as f64 + v as f64 / ext) / n;
                            bb = (bb.0.min(x), bb.1.min(y), bb.2.max(x), bb.3.max(y));
                            (x, y)
                        })
                        .collect()
                })
                .collect();
            if !parts.is_empty() {
                out.push(Shape { kind, parts, bb });
            }
        }
    }
    out
}

struct Data {
    src: Option<(String, u32)>,
    tiles: HashMap<(u32, u32), Arc<Vec<Shape>>>,
}

impl Data {
    /// The shapes of the tiles within reach of `c` (Mercator)
    fn around(&mut self, c: (f64, f64), reach_m: f64, m_per_unit: f64) -> Vec<Arc<Vec<Shape>>> {
        if self.src.is_none() {
            self.src = net::tile_source();
        }
        let Some((url, max)) = self.src.clone() else { return Vec::new() };
        let z = Z.min(max);
        let n = (1u32 << z) as f64;
        let r = reach_m / m_per_unit;
        let (x0, x1) = (((c.0 - r) * n).floor().max(0.0) as u32, ((c.0 + r) * n).floor().min(n - 1.0) as u32);
        let (y0, y1) = (((c.1 - r) * n).floor().max(0.0) as u32, ((c.1 + r) * n).floor().min(n - 1.0) as u32);
        let mut out = Vec::new();
        let mut keep = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                keep.push((x, y));
                if let Some(t) = self.tiles.get(&(x, y)) {
                    out.push(t.clone());
                    continue;
                }
                // read from the disk cache (the flat map has usually fetched
                // them already), or the network
                let Some(bytes) = net::tile(&url, z, x, y) else { continue };
                let layers = mvt::read(&bytes, &|n| matches!(n, "water" | "park" | "landuse" | "landcover" | "building" | "transportation"));
                let t = Arc::new(shapes_of(&layers, x, y, z));
                self.tiles.insert((x, y), t.clone());
                out.push(t);
            }
        }
        if self.tiles.len() > 16 {
            self.tiles.retain(|k, _| keep.contains(k));
        }
        out
    }
}

// ---- the camera ----

struct Cam {
    c: (f64, f64),
    m: f64,
    sin_h: f64,
    cos_h: f64,
    sp: f64,
    cp: f64,
    f: f64,
    cx: f64,
    cy: f64,
    /// how wide the picture sees, sideways metres per metre ahead
    half_fov: f64,
}

impl Cam {
    fn new(c: (f64, f64), lat: f64, heading: f64, w: f64, h: f64) -> Cam {
        let (sp, cp) = PITCH_DEG.to_radians().sin_cos();
        let f = w * 1.05;
        // the car, at the ground under the camera's aim, lands at CAR_AT
        let depth = CAM_BACK * cp + CAM_H * sp;
        let up = CAM_BACK * sp - CAM_H * cp;
        let (sin_h, cos_h) = heading.to_radians().sin_cos();
        Cam { c, m: EARTH * lat.to_radians().cos(), sin_h, cos_h, sp, cp, f, cx: w / 2.0, cy: h * CAR_AT + f * up / depth, half_fov: (w / 2.0) / (f * cp) * 1.15 }
    }

    /// Mercator to (right, forward) metres from the car
    fn ground(&self, p: (f64, f64)) -> (f64, f64) {
        let e = (p.0 - self.c.0) * self.m;
        let n = -(p.1 - self.c.1) * self.m;
        (e * self.cos_h - n * self.sin_h, e * self.sin_h + n * self.cos_h)
    }

    /// (right, forward, up) metres to the camera: (right, depth, up)
    fn eye(&self, r: f64, fw: f64, up: f64) -> (f64, f64, f64) {
        let y = fw + CAM_BACK;
        let z = up - CAM_H;
        (r, y * self.cp - z * self.sp, y * self.sp + z * self.cp)
    }

    fn screen(&self, e: (f64, f64, f64)) -> (f32, f32) {
        ((self.cx + self.f * e.0 / e.1) as f32, (self.cy - self.f * e.2 / e.1) as f32)
    }

    fn horizon(&self) -> f64 {
        self.cy - self.f * self.sp / self.cp
    }

    /// A polygon given in camera space, cut at the near plane, added to `pb`
    fn add(&self, pb: &mut PathBuilder, pts: &[(f64, f64, f64)]) -> bool {
        let mut clipped: Vec<(f64, f64, f64)> = Vec::with_capacity(pts.len() + 2);
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            let ain = a.1 >= NEAR;
            let bin = b.1 >= NEAR;
            if ain {
                clipped.push(a);
            }
            if ain != bin {
                let t = (NEAR - a.1) / (b.1 - a.1);
                clipped.push((a.0 + (b.0 - a.0) * t, NEAR, a.2 + (b.2 - a.2) * t));
            }
        }
        if clipped.len() < 3 {
            return false;
        }
        let pts: Vec<(f32, f32)> = clipped.iter().map(|p| self.screen(*p)).collect();
        if pts.iter().any(|(x, y)| !x.is_finite() || !y.is_finite() || x.abs() > 1e5 || y.abs() > 1e5) {
            return false;
        }
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x, *y);
            } else {
                pb.line_to(*x, *y);
            }
        }
        pb.close();
        true
    }

    /// The same polygon as a path of its own
    fn path(&self, pts: &[(f64, f64, f64)]) -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        if !self.add(&mut pb, pts) {
            return None;
        }
        pb.finish()
    }
}

fn paint(rgb: u32, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a));
    p.anti_alias = true;
    p
}

/// Without smoothing of the edges: three times faster to fill, and the
/// many small faces of the town do not need it at this size
fn hard(rgb: u32, a: u8) -> Paint<'static> {
    let mut p = paint(rgb, a);
    p.anti_alias = false;
    p
}

fn shade(rgb: u32, k: f32) -> u32 {
    let c = |v: u32| ((v as f32 * k).clamp(0.0, 255.0)) as u32;
    (c(rgb >> 16 & 255) << 16) | (c(rgb >> 8 & 255) << 8) | c(rgb & 255)
}

struct Look {
    sky_top: u32,
    sky_low: u32,
    ground: u32,
    town: u32,
    green: u32,
    wood: u32,
    water: u32,
    road: u32,
    major: u32,
    motorway: u32,
    casing: u32,
    path: u32,
    wall: u32,
    roof: u32,
    way: u32,
    way_edge: u32,
}

const DAY: Look = Look {
    sky_top: 0x9cc7ee,
    sky_low: 0xe4eef6,
    ground: 0xf1ede4,
    town: 0xe9e4db,
    green: 0xcfe6c0,
    wood: 0xbcd9aa,
    water: 0xa4cde0,
    road: 0xffffff,
    major: 0xfde3a0,
    motorway: 0xf6b874,
    casing: 0xc9bfb0,
    path: 0xd8cfbf,
    wall: 0xe2dcd3,
    roof: 0xf4f1ec,
    way: 0x3d8cf0,
    way_edge: 0x1f63c9,
};

const NIGHT: Look = Look {
    sky_top: 0x0b1424,
    sky_low: 0x22304a,
    ground: 0x1b1f25,
    town: 0x1f2329,
    green: 0x1d2b22,
    wood: 0x1b281e,
    water: 0x1c3447,
    road: 0x454b55,
    major: 0x6a5c37,
    motorway: 0x8a5e32,
    casing: 0x121418,
    path: 0x30353c,
    wall: 0x353b45,
    roof: 0x434a55,
    way: 0x4c8df6,
    way_edge: 0x2a5fb8,
};

/// One picture of the way ahead
fn draw(d: &mut Data, me: (f64, f64), heading: f64, route: &[(f64, f64)], w: u32, h: u32, dark: bool) -> Option<Pixmap> {
    let look = if dark { &NIGHT } else { &DAY };
    let mut px = Pixmap::new(w, h)?;
    let c = merc(me.0, me.1);
    let cam = Cam::new(c, me.0, heading, w as f64, h as f64);
    let hz = cam.horizon().max(0.0) as f32;

    // sky and ground
    px.fill(Color::from_rgba8((look.ground >> 16) as u8, (look.ground >> 8) as u8, look.ground as u8, 255));
    if let Some(sh) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(0.0, hz.max(1.0)),
        vec![GradientStop::new(0.0, color(look.sky_top, 255)), GradientStop::new(1.0, color(look.sky_low, 255))],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        if let Some(r) = Rect::from_xywh(0.0, 0.0, w as f32, hz + 1.0) {
            let mut p = Paint::default();
            p.shader = sh;
            px.fill_rect(r, &p, Transform::identity(), None);
        }
    }

    let tiles = d.around(c, FAR_GROUND, cam.m);
    let near_of = |s: &Shape, far: f64| -> bool {
        // the box's nearest point to the car, roughly
        let nx = c.0.clamp(s.bb.0, s.bb.2);
        let ny = c.1.clamp(s.bb.1, s.bb.3);
        let (r, f) = cam.ground((nx, ny));
        let dist = (r * r + f * f).sqrt();
        if dist > far {
            return false;
        }
        // all of it behind the camera: no
        let (_, f0) = cam.ground((s.bb.0, s.bb.1));
        let (_, f1) = cam.ground((s.bb.2, s.bb.1));
        let (_, f2) = cam.ground((s.bb.0, s.bb.3));
        let (_, f3) = cam.ground((s.bb.2, s.bb.3));
        if f0.max(f1).max(f2).max(f3) <= -CAM_BACK {
            return false;
        }
        // all of it out of the sides of the picture: no
        let side = |p: (f64, f64)| -> i32 {
            let (r, f) = cam.ground(p);
            let reach = (f + CAM_BACK).max(0.0) * cam.half_fov + 25.0;
            if r > reach { 1 } else if r < -reach { -1 } else { 0 }
        };
        let s0 = side((s.bb.0, s.bb.1));
        !(s0 != 0 && s0 == side((s.bb.2, s.bb.1)) && s0 == side((s.bb.0, s.bb.3)) && s0 == side((s.bb.2, s.bb.3)))
    };
    let flat = |px: &mut Pixmap, parts: &[Vec<(f64, f64)>], rgb: u32, a: u8| {
        for part in parts {
            if part.len() < 3 {
                continue;
            }
            let pts: Vec<(f64, f64, f64)> = part
                .iter()
                .map(|p| {
                    let (r, f) = cam.ground(*p);
                    cam.eye(r, f, 0.0)
                })
                .collect();
            if let Some(p) = cam.path(&pts) {
                px.fill_path(&p, &hard(rgb, a), FillRule::EvenOdd, Transform::identity(), None);
            }
        }
    };
    // a line on the ground as quads of its width, all in one path (one
    // fill for the whole line instead of one per piece)
    let band = |px: &mut Pixmap, part: &[(f64, f64)], width: f64, rgb: u32, lift: f64, smooth: bool| {
        let g: Vec<(f64, f64)> = part.iter().map(|p| cam.ground(*p)).collect();
        let hw = width / 2.0;
        let mut pb = PathBuilder::new();
        for i in 0..g.len().saturating_sub(1) {
            let (a, b) = (g[i], g[i + 1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 0.01 || (a.1 < -CAM_BACK && b.1 < -CAM_BACK) {
                continue;
            }
            let (nx, ny) = (-dy / len * hw, dx / len * hw);
            // a little longer at both ends: the joins close
            let (ex, ey) = (dx / len * hw * 0.6, dy / len * hw * 0.6);
            let q = [
                cam.eye(a.0 + nx - ex, a.1 + ny - ey, lift),
                cam.eye(b.0 + nx + ex, b.1 + ny + ey, lift),
                cam.eye(b.0 - nx + ex, b.1 - ny + ey, lift),
                cam.eye(a.0 - nx - ex, a.1 - ny - ey, lift),
            ];
            cam.add(&mut pb, &q);
        }
        if let Some(p) = pb.finish() {
            let pnt = if smooth { paint(rgb, 255) } else { hard(rgb, 255) };
            px.fill_path(&p, &pnt, FillRule::Winding, Transform::identity(), None);
        }
    };

    // the ground: town, green, wood, water
    for t in &tiles {
        for s in t.iter() {
            let (rgb, a) = match s.kind {
                Kind::Town => (look.town, 255),
                Kind::Green => (look.green, 230),
                Kind::Wood => (look.wood, 255),
                Kind::Water => (look.water, 255),
                _ => continue,
            };
            if near_of(s, FAR_GROUND) {
                flat(&mut px, &s.parts, rgb, a);
            }
        }
    }
    // the roads: paths, then casings, then the roads by importance
    let mut roads: Vec<(&Shape, f32, u8)> = Vec::new();
    for t in &tiles {
        for s in t.iter() {
            match s.kind {
                Kind::Path if near_of(s, 350.0) => {
                    for part in &s.parts {
                        band(&mut px, part, 2.0, look.path, 0.0, false);
                    }
                }
                Kind::Road(wd, rank) if near_of(s, FAR_ROADS) => roads.push((s, wd, rank)),
                _ => {}
            }
        }
    }
    roads.sort_by_key(|r| r.2);
    for (s, wd, _) in &roads {
        for part in &s.parts {
            band(&mut px, part, *wd as f64 + 2.4, look.casing, 0.0, false);
        }
    }
    for (s, wd, rank) in &roads {
        let rgb = match rank {
            3 => look.motorway,
            2 => look.major,
            _ => look.road,
        };
        for part in &s.parts {
            band(&mut px, part, *wd as f64, rgb, 0.0, false);
        }
    }
    // the way, over the roads
    if route.len() > 1 {
        let pts: Vec<(f64, f64)> = route.iter().map(|p| merc(p.0, p.1)).collect();
        band(&mut px, &pts, 9.5, look.way_edge, 0.05, true);
        band(&mut px, &pts, 7.0, look.way, 0.1, true);
    }

    // the buildings: every wall and roof, the farthest first
    let mut faces: Vec<(f64, u32, Vec<(f64, f64, f64)>)> = Vec::new();
    let light = (0.55f64, 0.83f64);
    for t in &tiles {
        for s in t.iter() {
            let Kind::Building(bh, bmin) = s.kind else { continue };
            if !near_of(s, FAR_BUILD) {
                continue;
            }
            let (bh, bmin) = (bh as f64, bmin as f64);
            for part in &s.parts {
                if part.len() < 3 {
                    continue;
                }
                let g: Vec<(f64, f64)> = part.iter().map(|p| cam.ground(*p)).collect();
                let (mut sr, mut sf) = (0.0, 0.0);
                for p in &g {
                    sr += p.0;
                    sf += p.1;
                }
                let (mr, mf) = (sr / g.len() as f64, sf / g.len() as f64);
                for i in 0..g.len() {
                    let (a, b) = (g[i], g[(i + 1) % g.len()]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let len = (dx * dx + dy * dy).sqrt();
                    if len < 0.05 {
                        continue;
                    }
                    // the wall's outward side, and whether the camera sees it
                    let (mut nx, mut ny) = (dy / len, -dx / len);
                    let (wx, wy) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                    if nx * (wx - mr) + ny * (wy - mf) < 0.0 {
                        nx = -nx;
                        ny = -ny;
                    }
                    if nx * (0.0 - wx) + ny * (-CAM_BACK - wy) <= 0.0 {
                        continue;
                    }
                    let lit = (0.84 + 0.16 * (nx * light.0 + ny * light.1)) as f32;
                    let q = vec![cam.eye(a.0, a.1, bmin), cam.eye(b.0, b.1, bmin), cam.eye(b.0, b.1, bh), cam.eye(a.0, a.1, bh)];
                    let depth = (q[0].1 + q[1].1) / 2.0;
                    faces.push((depth, shade(look.wall, lit), q));
                }
                let roof: Vec<(f64, f64, f64)> = g.iter().map(|p| cam.eye(p.0, p.1, bh)).collect();
                let depth = roof.iter().map(|p| p.1).sum::<f64>() / roof.len() as f64 - 0.5;
                faces.push((depth, look.roof, roof));
            }
        }
    }
    faces.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, rgb, q) in &faces {
        if let Some(p) = cam.path(q) {
            px.fill_path(&p, &hard(*rgb, 255), FillRule::Winding, Transform::identity(), None);
        }
    }

    // far things fade into the sky
    let fog_end = hz + (h as f32 - hz) * 0.22;
    if let Some(sh) = LinearGradient::new(
        Point::from_xy(0.0, hz),
        Point::from_xy(0.0, fog_end),
        vec![GradientStop::new(0.0, color(look.sky_low, 255)), GradientStop::new(1.0, color(look.sky_low, 0))],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        if let Some(r) = Rect::from_xywh(0.0, hz - 1.0, w as f32, fog_end - hz + 1.0) {
            let mut p = Paint::default();
            p.shader = sh;
            px.fill_rect(r, &p, Transform::identity(), None);
        }
    }

    // the car: an arrow lying on the road
    let arrow = |s: f64| -> Vec<(f64, f64, f64)> {
        [(0.0, 5.2), (3.4, -3.6), (0.0, -1.8), (-3.4, -3.6)].iter().map(|(r, f)| cam.eye(r * s, f * s, 0.3)).collect()
    };
    if let Some(p) = cam.path(&arrow(2.3)) {
        px.fill_path(&p, &paint(0x000000, 60), FillRule::Winding, Transform::from_translate(0.0, 3.0), None);
        px.fill_path(&p, &paint(0xffffff, 255), FillRule::Winding, Transform::identity(), None);
    }
    if let Some(p) = cam.path(&arrow(1.85)) {
        px.fill_path(&p, &paint(0x0b4fc4, 255), FillRule::Winding, Transform::identity(), None);
    }
    Some(px)
}

fn color(rgb: u32, a: u8) -> Color {
    Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a)
}

/// The painter: runs while guiding with the screen on, at most 20 pictures
/// a second, never more than the interface takes (`shown` is cleared when
/// it has put the last one on screen)
pub fn start(shown: Arc<AtomicBool>, frame: impl Fn(slint::SharedPixelBuffer<slint::Rgba8Pixel>) + Send + 'static) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let mut frame = Some(frame);
    ONCE.call_once(|| {
        let frame = frame.take().unwrap();
        std::thread::spawn(move || {
            let mut data = Data { src: None, tiles: HashMap::new() };
            let mut heading: Option<f64> = None;
            loop {
                let f = follow().lock().map(|f| f.clone()).unwrap_or_default();
                if !f.on || !f.awake || f.route.len() < 2 || f.w < 50 || f.h < 50 {
                    heading = None;
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                if shown.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(8));
                    continue;
                }
                let t = Instant::now();
                // where the car is now: the last fix moved on at its speed,
                // a second and a half at most
                let ahead = f.t0.map(|t0| t0.elapsed().as_secs_f64().min(1.6)).unwrap_or(0.0);
                let dist = f.d0 + f.v * ahead;
                let me = at(&f.route, &f.cum, dist);
                let want = bearing(at(&f.route, &f.cum, dist - 6.0), at(&f.route, &f.cum, dist + 40.0));
                // the turn of the picture eased, as a driver turns the head
                let hd = match heading {
                    None => want,
                    Some(prev) => {
                        let diff = ((want - prev + 540.0) % 360.0) - 180.0;
                        prev + diff * 0.18
                    }
                };
                heading = Some(hd);
                if let Some(px) = draw(&mut data, me, hd, &f.route, f.w, f.h, f.dark) {
                    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(px.data(), f.w, f.h);
                    shown.store(true, Ordering::Release);
                    frame(buf);
                }
                let spent = t.elapsed();
                if spent < Duration::from_millis(50) {
                    std::thread::sleep(Duration::from_millis(50) - spent);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up town (a grid of streets, blocks of houses, a park, a river)
    /// and a way through it with a turn: the picture must come out, with the
    /// way and the car in it. With NAV3D_PNG=/path the picture is saved, to
    /// look at it
    #[test]
    fn town_in_3d() {
        let (lat, lon) = (45.744, 8.556);
        let c = merc(lat, lon);
        let m = EARTH * lat.to_radians().cos();
        let p = |e: f64, n: f64| (c.0 + e / m, c.1 - n / m);
        let bb = |pts: &[(f64, f64)]| pts.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, q| (b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1)));
        let mut shapes = Vec::new();
        let mut add = |kind: Kind, pts: Vec<(f64, f64)>| {
            let b = bb(&pts);
            shapes.push(Shape { kind, parts: vec![pts], bb: b });
        };
        add(Kind::Town, vec![p(-900.0, -300.0), p(900.0, -300.0), p(900.0, 1400.0), p(-900.0, 1400.0)]);
        add(Kind::Green, vec![p(60.0, 300.0), p(220.0, 300.0), p(220.0, 460.0), p(60.0, 460.0)]);
        add(Kind::Water, vec![p(-900.0, 900.0), p(900.0, 960.0), p(900.0, 1010.0), p(-900.0, 950.0)]);
        for k in -8..=12 {
            let y = k as f64 * 100.0;
            add(Kind::Road(if k == 3 { 12.0 } else { 7.0 }, if k == 3 { 2 } else { 0 }), vec![p(-900.0, y), p(900.0, y)]);
        }
        for k in -9..=9 {
            let x = k as f64 * 100.0;
            add(Kind::Road(7.0, 0), vec![p(x, -300.0), p(x, 1400.0)]);
        }
        for bx in -6..6 {
            for by in -2..10 {
                if (bx == 0 || bx == 1) && (by == 3 || by == 4) {
                    continue;
                }
                let (x0, y0) = (bx as f64 * 100.0 + 12.0, by as f64 * 100.0 + 12.0);
                for (i, (dx, dy)) in [(0.0, 0.0), (42.0, 0.0), (0.0, 42.0), (42.0, 42.0)].iter().enumerate() {
                    let h = 8.0 + ((bx * 7 + by * 3 + i as i32) % 5) as f32 * 6.0;
                    add(Kind::Building(h, 0.0), vec![p(x0 + dx, y0 + dy), p(x0 + dx + 30.0, y0 + dy), p(x0 + dx + 30.0, y0 + dy + 30.0), p(x0 + dx, y0 + dy + 30.0)]);
                }
            }
        }
        let shapes = Arc::new(shapes);
        let mut data = Data { src: Some(("test".into(), Z)), tiles: HashMap::new() };
        let n = (1u32 << Z) as f64;
        for dx in -2..=2 {
            for dy in -2..=2 {
                data.tiles.insert((((c.0 * n).floor() as i64 + dx) as u32, ((c.1 * n).floor() as i64 + dy) as u32), shapes.clone());
            }
        }
        // the way: north up the street at x = 0, then right at the big road
        let ll = |e: f64, nn: f64| {
            let q = p(e, nn);
            let lon = q.0 * 360.0 - 180.0;
            let lat = (std::f64::consts::PI * (1.0 - 2.0 * q.1)).sinh().atan().to_degrees();
            (lat, lon)
        };
        let route = vec![ll(0.0, -200.0), ll(0.0, 300.0), ll(600.0, 300.0)];
        let me = ll(0.0, 120.0);
        for dark in [false, true] {
            let px = draw(&mut data, me, 0.0, &route, 360, 640, dark).expect("a picture");
            // the car is drawn in the way's blue near the bottom middle
            let at = |x: u32, y: u32| {
                let i = ((y * 360 + x) * 4) as usize;
                (px.data()[i], px.data()[i + 1], px.data()[i + 2])
            };
            let car = at(180, (640.0 * CAR_AT) as u32);
            assert!(car.2 > car.0 + 60, "no car at the bottom middle: {car:?}");
            if std::env::var("NAV3D_BENCH").is_ok() {
                let t = Instant::now();
                for _ in 0..20 {
                    draw(&mut data, me, 0.0, &route, 360, 640, dark);
                }
                eprintln!("nav3d: {:?} a picture", t.elapsed() / 20);
            }
            if let Ok(path) = std::env::var("NAV3D_PNG") {
                px.save_png(format!("{path}-{}.png", if dark { "night" } else { "day" })).unwrap();
            }
        }
    }
}
