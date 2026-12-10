//! A vector tile drawn into a picture: water, parks, buildings, roads by
//! importance, rails and paths, in the light or the dark look. The names of
//! places and streets are not painted here: they come back as labels and the
//! interface writes them with the system's font, always upright and sharp.
use super::mvt::{self, Feature, Layer};
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, StrokeDash, Transform};

/// Pixels per side of a drawn tile (256 logical pixels, twice on the phone)
pub const PX: u32 = 512;

#[derive(Clone, Debug)]
pub struct Label {
    /// where in the tile, 0 to 1
    pub x: f32,
    pub y: f32,
    pub text: String,
    /// 0 city, 1 town, 2 village, 3 quarter, 4 street, 5 place of interest
    pub kind: i32,
}

struct Look {
    bg: u32,
    water: u32,
    green: u32,
    wood: u32,
    sand: u32,
    town: u32,
    build: u32,
    motorway: u32,
    major: u32,
    road: u32,
    casing: u32,
    path: u32,
    rail: u32,
    border: u32,
}

const LIGHT: Look = Look {
    bg: 0xf3efe7,
    water: 0xa9cfe0,
    green: 0xd3e8c4,
    wood: 0xbfdcad,
    sand: 0xf0e6c8,
    town: 0xece7df,
    build: 0xddd5ca,
    motorway: 0xf3b06b,
    major: 0xfde19a,
    road: 0xffffff,
    casing: 0xbcb09f,
    path: 0xa89a86,
    rail: 0x9c9890,
    border: 0xa58fb0,
};

const DARK: Look = Look {
    bg: 0x1a1d22,
    water: 0x1d3446,
    green: 0x1e2b22,
    wood: 0x1c2a1f,
    sand: 0x2a2820,
    town: 0x1f2227,
    build: 0x2a2e35,
    motorway: 0x8c5d2e,
    major: 0x5f5332,
    road: 0x3b4049,
    casing: 0x15171b,
    path: 0x5a5f66,
    rail: 0x4a4e55,
    border: 0x6b5a78,
};

fn paint(rgb: u32, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a));
    p.anti_alias = true;
    p
}

fn path(parts: &[Vec<(f32, f32)>], closed: bool) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for part in parts {
        let mut it = part.iter();
        let Some(&(x, y)) = it.next() else { continue };
        pb.move_to(x, y);
        for &(x, y) in it {
            pb.line_to(x, y);
        }
        if closed {
            pb.close();
        }
    }
    pb.finish()
}

/// The layers a tile is drawn from; the others are not even read
pub fn wanted(name: &str) -> bool {
    matches!(name, "water" | "waterway" | "landcover" | "landuse" | "park" | "building" | "transportation" | "transportation_name" | "place" | "boundary" | "aeroway" | "poi")
}

/// How wide a road is drawn, in tile pixels (512 a side) at zoom `z`
fn road_width(class: &str, z: f32) -> f32 {
    let base = match class {
        "motorway" => 10.0,
        "trunk" => 9.0,
        "primary" => 8.0,
        "secondary" => 7.0,
        "tertiary" => 6.0,
        "minor" | "residential" | "unclassified" => 4.5,
        "service" => 2.6,
        "track" => 2.0,
        "path" | "footway" | "cycleway" | "pedestrian" => 1.6,
        _ => 3.0,
    };
    // full width at 16, halving for each step out, never thinner than a hair
    (base * 2f32.powf((z - 15.5).clamp(-6.0, 3.0))).max(match class {
        "motorway" | "trunk" | "primary" => 1.6,
        _ => 0.8,
    })
}

fn visible_road(class: &str, z: f32) -> bool {
    match class {
        "motorway" | "trunk" => true,
        "primary" => z >= 7.0,
        "secondary" => z >= 9.0,
        "tertiary" => z >= 11.0,
        "minor" | "residential" | "unclassified" => z >= 12.5,
        "service" | "track" => z >= 14.0,
        "path" | "footway" | "cycleway" | "pedestrian" | "bridleway" | "steps" => z >= 14.5,
        "rail" | "transit" => z >= 10.0,
        _ => z >= 13.0,
    }
}

fn place_kind(class: &str) -> Option<i32> {
    Some(match class {
        "city" | "capital" => 0,
        "town" => 1,
        "village" => 2,
        "suburb" | "quarter" | "neighbourhood" | "hamlet" => 3,
        _ => return None,
    })
}

fn name(f: &Feature) -> String {
    for k in ["name:it", "name", "name:latin", "name_int"] {
        let n = f.str(k);
        if !n.is_empty() {
            return n.to_string();
        }
    }
    String::new()
}

/// Draws the tile `z/x/y` from the vector data of `src_z/src_x/src_y` (the
/// same tile, or a bigger one when zoomed in past the data's last level)
pub fn draw(data: &[u8], z: u32, x: u32, y: u32, src_z: u32, dark: bool) -> Option<(Vec<u8>, Vec<Label>)> {
    let look = if dark { &DARK } else { &LIGHT };
    let layers = mvt::read(data, &wanted);
    let mut px = Pixmap::new(PX, PX)?;
    px.fill(paint(look.bg, 255).shader_color());
    let k = 1u32 << (z - src_z);
    let (ox, oy) = ((x % k) as f32, (y % k) as f32);
    let zf = z as f32;
    let tf = |l: &Layer| {
        // tile units of the source into pixels of this tile
        let s = PX as f32 * k as f32 / l.extent as f32;
        Transform::from_row(s, 0.0, 0.0, s, -ox * PX as f32, -oy * PX as f32)
    };
    let by = |n: &str| layers.iter().find(|l| l.name == n);
    let fill = |px: &mut Pixmap, l: &Layer, f: &Feature, rgb: u32, a: u8| {
        if let Some(p) = path(&f.parts, true) {
            px.fill_path(&p, &paint(rgb, a), FillRule::EvenOdd, tf(l), None);
        }
    };
    let line = |px: &mut Pixmap, l: &Layer, f: &Feature, rgb: u32, w: f32, dash: Option<(f32, f32)>| {
        if let Some(p) = path(&f.parts, false) {
            let mut st = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            if let Some((on, off)) = dash {
                st.line_cap = LineCap::Butt;
                st.dash = StrokeDash::new(vec![on, off], 0.0);
            }
            // the stroke is given in pixels: the path is moved into pixels first
            let p2 = p.transform(tf(l));
            if let Some(p2) = p2 {
                px.stroke_path(&p2, &paint(rgb, 255), &st, Transform::identity(), None);
            }
        }
    };

    // the ground
    if let Some(l) = by("landuse") {
        for f in &l.features {
            let c = match f.str("class") {
                "residential" | "suburb" | "neighbourhood" | "commercial" | "retail" | "industrial" => look.town,
                "cemetery" | "grass" | "park" | "playground" | "stadium" | "pitch" => look.green,
                _ => continue,
            };
            fill(&mut px, l, f, c, 255);
        }
    }
    if let Some(l) = by("landcover") {
        for f in &l.features {
            let c = match f.str("class") {
                "wood" | "forest" => look.wood,
                "grass" | "farmland" | "wetland" => look.green,
                "sand" | "rock" => look.sand,
                "ice" => 0xffffff,
                _ => continue,
            };
            fill(&mut px, l, f, c, if f.str("class") == "farmland" { 110 } else { 255 });
        }
    }
    if let Some(l) = by("park") {
        for f in &l.features {
            fill(&mut px, l, f, look.green, 200);
        }
    }
    if let Some(l) = by("water") {
        for f in &l.features {
            fill(&mut px, l, f, look.water, 255);
        }
    }
    if let Some(l) = by("waterway") {
        for f in &l.features {
            let w = if f.str("class") == "river" { (5.0 * 2f32.powf(zf - 15.0)).clamp(1.0, 14.0) } else { (2.0 * 2f32.powf(zf - 15.0)).clamp(0.6, 5.0) };
            if zf >= 9.0 || f.str("class") == "river" {
                line(&mut px, l, f, look.water, w, None);
            }
        }
    }
    if let Some(l) = by("aeroway") {
        for f in &l.features {
            if f.kind == 3 {
                fill(&mut px, l, f, look.town, 255);
            } else if zf >= 11.0 {
                line(&mut px, l, f, look.casing, (12.0 * 2f32.powf(zf - 15.0)).clamp(1.0, 30.0), None);
            }
        }
    }
    if let Some(l) = by("boundary") {
        for f in &l.features {
            let lvl = f.num("admin_level");
            if lvl > 0.0 && lvl <= 4.0 && f.num("maritime") == 0.0 {
                line(&mut px, l, f, look.border, if lvl <= 2.0 { 2.0 } else { 1.2 }, Some((8.0, 5.0)));
            }
        }
    }
    if zf >= 13.5 {
        if let Some(l) = by("building") {
            for f in &l.features {
                fill(&mut px, l, f, look.build, 255);
            }
        }
    }

    // the roads: tunnels under, then casings, then the roads from the least
    // to the most important, bridges on top
    if let Some(l) = by("transportation") {
        let rank = |c: &str| match c {
            "motorway" => 9,
            "trunk" => 8,
            "primary" => 7,
            "secondary" => 6,
            "tertiary" => 5,
            "minor" | "residential" | "unclassified" => 4,
            "service" | "track" => 3,
            "rail" | "transit" => 2,
            _ => 1,
        };
        let mut list: Vec<&Feature> = l.features.iter().filter(|f| f.kind == 2 && visible_road(f.str("class"), zf)).collect();
        list.sort_by_key(|f| (f.str("brunnel") == "bridge", if f.str("brunnel") == "tunnel" { 0 } else { 1 }, rank(f.str("class"))));
        let colour = |c: &str| match c {
            "motorway" => look.motorway,
            "trunk" | "primary" => look.major,
            _ => look.road,
        };
        // casings first, so the roads join without seams
        if zf >= 12.0 {
            for f in &list {
                let c = f.str("class");
                if matches!(c, "path" | "footway" | "cycleway" | "pedestrian" | "rail" | "transit" | "track" | "steps" | "bridleway") {
                    continue;
                }
                line(&mut px, l, f, look.casing, road_width(c, zf) + 2.0, None);
            }
        }
        for f in &list {
            let c = f.str("class");
            match c {
                "rail" | "transit" => line(&mut px, l, f, look.rail, (2.4 * 2f32.powf(zf - 16.0)).clamp(1.0, 3.0), if zf >= 14.0 { Some((10.0, 6.0)) } else { None }),
                "path" | "footway" | "cycleway" | "pedestrian" | "track" | "steps" | "bridleway" => line(&mut px, l, f, look.path, road_width(c, zf).max(1.4), Some((5.0, 3.5))),
                _ => line(&mut px, l, f, if f.str("brunnel") == "tunnel" { look.casing } else { colour(c) }, road_width(c, zf), None),
            }
        }
    }

    // names, for the interface to write
    let mut labels = Vec::new();
    let inside = |fx: f32, fy: f32| (0.0..=1.0).contains(&fx) && (0.0..=1.0).contains(&fy);
    let to_tile = |l: &Layer, (vx, vy): (f32, f32)| ((vx * k as f32 / l.extent as f32) - ox, (vy * k as f32 / l.extent as f32) - oy);
    if let Some(l) = by("place") {
        for f in &l.features {
            let Some(kind) = place_kind(f.str("class")) else { continue };
            if (kind == 2 && zf < 10.0) || (kind == 3 && zf < 13.0) || (kind == 1 && zf < 8.0) {
                continue;
            }
            let Some(&p) = f.parts.first().and_then(|p| p.first()) else { continue };
            let (fx, fy) = to_tile(l, p);
            let n = name(f);
            if inside(fx, fy) && !n.is_empty() {
                labels.push(Label { x: fx, y: fy, text: n, kind });
            }
        }
    }
    if zf >= 15.0 {
        if let Some(l) = by("transportation_name") {
            for f in &l.features {
                let n = name(f);
                if n.is_empty() {
                    continue;
                }
                // the middle of the longest piece of the street in this tile
                let Some(part) = f.parts.iter().max_by_key(|p| p.len()) else { continue };
                let (fx, fy) = to_tile(l, part[part.len() / 2]);
                if inside(fx, fy) && !labels.iter().any(|x: &Label| x.text == n) {
                    labels.push(Label { x: fx, y: fy, text: n, kind: 4 });
                }
            }
        }
    }
    if zf >= 16.0 {
        if let Some(l) = by("poi") {
            for f in &l.features {
                if f.num("rank") > 20.0 {
                    continue;
                }
                let n = name(f);
                let Some(&p) = f.parts.first().and_then(|p| p.first()) else { continue };
                let (fx, fy) = to_tile(l, p);
                if inside(fx, fy) && !n.is_empty() {
                    labels.push(Label { x: fx, y: fy, text: n, kind: 5 });
                }
            }
        }
    }
    Some((px.take(), labels))
}

trait SolidColor {
    fn shader_color(&self) -> Color;
}

impl SolidColor for Paint<'_> {
    fn shader_color(&self) -> Color {
        match &self.shader {
            tiny_skia::Shader::SolidColor(c) => *c,
            _ => Color::WHITE,
        }
    }
}
