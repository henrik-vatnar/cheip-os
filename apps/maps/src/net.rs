//! What the map asks the network: the vector tiles (OpenFreeMap), places by
//! name (Photon), the name of a point (Nominatim) and the way between two
//! points with every turn in words (Valhalla). All free services built on
//! OpenStreetMap; each gets a clear User-Agent and is asked little.
use std::path::PathBuf;
use std::time::Duration;

pub const UA: &str = "CheipOS-Maps/1.0 (+https://cheipstudio.org/cheip-os)";

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout(Duration::from_secs(25)).user_agent(UA).build()
}

pub fn cache_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".cache/cheip-maps")
}

/// The address of the tiles and their last zoom level, from OpenFreeMap's
/// description of the planet (kept a day: the data is rebuilt weekly)
pub fn tile_source() -> Option<(String, u32)> {
    let f = cache_dir().join("planet.json");
    let fresh = std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e.as_secs() < 86400);
    let text = if fresh {
        std::fs::read_to_string(&f).ok()?
    } else {
        match agent().get("https://tiles.openfreemap.org/planet").call().ok().and_then(|r| r.into_string().ok()) {
            Some(t) => {
                let _ = std::fs::create_dir_all(cache_dir());
                let _ = std::fs::write(&f, &t);
                t
            }
            // offline: the description of last time still points to tiles on disk
            None => std::fs::read_to_string(&f).ok()?,
        }
    };
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let url = v.get("tiles")?.get(0)?.as_str()?.to_string();
    let max = v.get("maxzoom").and_then(|m| m.as_u64()).unwrap_or(14) as u32;
    Some((url, max))
}

/// One vector tile, from disk or from the network (then kept on disk)
pub fn tile(url: &str, z: u32, x: u32, y: u32) -> Option<Vec<u8>> {
    // the address holds the version of the data: a new version, new files
    let ver: String = url.split('/').filter(|p| p.chars().any(|c| c.is_ascii_digit()) && !p.contains('{')).last().unwrap_or("v").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    let path = cache_dir().join("tiles").join(&ver).join(z.to_string()).join(x.to_string()).join(format!("{y}.pbf"));
    if let Ok(b) = std::fs::read(&path) {
        return Some(b);
    }
    let u = url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
    let r = agent().get(&u).call();
    let r = match r {
        Ok(r) => r,
        // no tile here (open sea): an empty tile, drawn as plain ground
        Err(ureq::Error::Status(404, _)) | Err(ureq::Error::Status(204, _)) => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut b = Vec::new();
    std::io::Read::read_to_end(&mut r.into_reader(), &mut b).ok()?;
    // stored gzipped by some servers without saying so
    if b.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        if std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&b[..]), &mut out).is_ok() {
            b = out;
        }
    }
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
        let tmp = path.with_extension("part");
        if std::fs::write(&tmp, &b).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    Some(b)
}

/// The tiles on disk take at most this much; the oldest go first
pub fn trim_cache(max_bytes: u64) {
    let root = cache_dir().join("tiles");
    let mut files = Vec::new();
    fn walk(d: &std::path::Path, out: &mut Vec<(std::time::SystemTime, u64, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if let Ok(m) = e.metadata() {
                out.push((m.accessed().or_else(|_| m.modified()).unwrap_or(std::time::UNIX_EPOCH), m.len(), p));
            }
        }
    }
    walk(&root, &mut files);
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|f| f.0);
    for (_, len, p) in files {
        if total <= max_bytes * 8 / 10 {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Place {
    pub name: String,
    /// street, town, country
    pub sub: String,
    pub lat: f64,
    pub lon: f64,
}

/// Places by name, the nearest to `near` first
pub fn search(q: &str, near: (f64, f64), lang: &str) -> Result<Vec<Place>, String> {
    let lang = if matches!(lang, "it" | "de" | "fr" | "en") { lang } else { "en" };
    let r = agent()
        .get("https://photon.komoot.io/api/")
        .query("q", q)
        .query("limit", "12")
        .query("lang", lang)
        .query("lat", &format!("{:.5}", near.0))
        .query("lon", &format!("{:.5}", near.1))
        .call()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = r.into_json().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for f in v.get("features").and_then(|f| f.as_array()).cloned().unwrap_or_default() {
        let p = &f["properties"];
        let c = &f["geometry"]["coordinates"];
        let (Some(lon), Some(lat)) = (c.get(0).and_then(|x| x.as_f64()), c.get(1).and_then(|x| x.as_f64())) else { continue };
        let s = |k: &str| p.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let street = match (s("street"), s("housenumber")) {
            (st, n) if !st.is_empty() && !n.is_empty() => format!("{st} {n}"),
            (st, _) => st,
        };
        let name = if !s("name").is_empty() { s("name") } else if !street.is_empty() { street.clone() } else { s("city") };
        if name.is_empty() {
            continue;
        }
        let parts: Vec<String> = [if name == street { String::new() } else { street }, s("city"), s("state"), s("country")].into_iter().filter(|x| !x.is_empty() && *x != name).collect();
        let mut seen = Vec::new();
        let sub = parts.into_iter().filter(|x| if seen.contains(x) { false } else { seen.push(x.clone()); true }).collect::<Vec<_>>().join(", ");
        out.push(Place { name, sub, lat, lon });
    }
    Ok(out)
}

/// The name of a point (a long press on the map)
pub fn name_of(lat: f64, lon: f64, lang: &str) -> Option<Place> {
    let r = agent()
        .get("https://nominatim.openstreetmap.org/reverse")
        .query("format", "jsonv2")
        .query("lat", &format!("{lat:.6}"))
        .query("lon", &format!("{lon:.6}"))
        .query("zoom", "18")
        .query("accept-language", lang)
        .call()
        .ok()?;
    let v: serde_json::Value = r.into_json().ok()?;
    let a = &v["address"];
    let s = |k: &str| a.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let road = match (s("road"), s("house_number")) {
        (r, n) if !r.is_empty() && !n.is_empty() => format!("{r} {n}"),
        (r, _) => r,
    };
    let town = [s("city"), s("town"), s("village"), s("hamlet")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
    let name = v.get("name").and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(str::to_string).unwrap_or_else(|| if road.is_empty() { town.clone() } else { road.clone() });
    let sub = [road, town, s("country")].into_iter().filter(|x| !x.is_empty() && *x != name).collect::<Vec<_>>().join(", ");
    Some(Place { name, sub, lat, lon })
}

#[derive(Clone, Debug, Default)]
pub struct Step {
    pub text: String,
    /// said a little before the turn, and as the turn comes
    pub say_before: String,
    pub say_alert: String,
    /// Valhalla's kind of turn (left, right, roundabout...)
    pub kind: i32,
    pub begin: usize,
    pub meters: f64,
    pub secs: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Route {
    pub points: Vec<(f64, f64)>,
    pub steps: Vec<Step>,
    pub meters: f64,
    pub secs: f64,
}

/// Valhalla's line: points as integers, six decimals, differences one after
/// the other
pub fn polyline6(s: &str) -> Vec<(f64, f64)> {
    let b = s.as_bytes();
    let (mut i, mut lat, mut lon) = (0usize, 0i64, 0i64);
    let mut out = Vec::new();
    let next = |i: &mut usize| -> Option<i64> {
        let (mut res, mut shift) = (0i64, 0);
        loop {
            let c = *b.get(*i)? as i64 - 63;
            *i += 1;
            res |= (c & 0x1f) << shift;
            shift += 5;
            if c < 0x20 {
                break;
            }
        }
        Some(if res & 1 != 0 { !(res >> 1) } else { res >> 1 })
    };
    while i < b.len() {
        let (Some(a), Some(o)) = (next(&mut i), next(&mut i)) else { break };
        lat += a;
        lon += o;
        out.push((lat as f64 / 1e6, lon as f64 / 1e6));
    }
    out
}

/// The way from `from` to `to`: 0 by car, 1 on foot, 2 by bike
pub fn route(from: (f64, f64), to: (f64, f64), mode: i32, lang: &str) -> Result<Route, String> {
    let costing = match mode {
        1 => "pedestrian",
        2 => "bicycle",
        _ => "auto",
    };
    let language = match lang {
        "it" => "it-IT",
        "de" => "de-DE",
        "fr" => "fr-FR",
        "es" => "es-ES",
        _ => "en-US",
    };
    let body = serde_json::json!({
        "locations": [{ "lat": from.0, "lon": from.1 }, { "lat": to.0, "lon": to.1 }],
        "costing": costing,
        "directions_options": { "language": language, "units": "kilometers" },
    });
    let r = agent().post("https://valhalla1.openstreetmap.de/route").send_json(body);
    let v: serde_json::Value = match r {
        Ok(r) => r.into_json().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(_, r)) => {
            let v: serde_json::Value = r.into_json().unwrap_or_default();
            return Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("no route").to_string());
        }
        Err(e) => return Err(e.to_string()),
    };
    let leg = &v["trip"]["legs"][0];
    let points = polyline6(leg["shape"].as_str().unwrap_or(""));
    let steps = leg["maneuvers"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|m| Step {
            text: m["instruction"].as_str().unwrap_or("").to_string(),
            say_before: m["verbal_pre_transition_instruction"].as_str().unwrap_or("").to_string(),
            say_alert: m["verbal_transition_alert_instruction"].as_str().unwrap_or("").to_string(),
            kind: m["type"].as_i64().unwrap_or(0) as i32,
            begin: m["begin_shape_index"].as_u64().unwrap_or(0) as usize,
            meters: m["length"].as_f64().unwrap_or(0.0) * 1000.0,
            secs: m["time"].as_f64().unwrap_or(0.0),
        })
        .collect();
    let sum = &v["trip"]["summary"];
    if points.len() < 2 {
        return Err("no route".into());
    }
    Ok(Route { points, steps, meters: sum["length"].as_f64().unwrap_or(0.0) * 1000.0, secs: sum["time"].as_f64().unwrap_or(0.0) })
}

/// One kind of place around a point, from OpenStreetMap itself (Overpass):
/// the restaurants, cafés, pharmacies... really near, not a search by name.
/// `tag` is "key=value"; the circle grows when it finds almost nothing
pub fn nearby(tag: &str, near: (f64, f64)) -> Result<Vec<Place>, String> {
    let (k, v) = tag.split_once('=').ok_or("tag")?;
    let mut last = Vec::new();
    for radius in [1500, 4000, 10000] {
        let q = format!("[out:json][timeout:20];nwr[\"{k}\"=\"{v}\"](around:{radius},{:.5},{:.5});out center 60;", near.0, near.1);
        let r = agent().post("https://overpass-api.de/api/interpreter").send_form(&[("data", &q)]).map_err(|e| e.to_string())?;
        let j: serde_json::Value = r.into_json().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for e in j.get("elements").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
            let lat = e.get("lat").or_else(|| e.pointer("/center/lat")).and_then(|x| x.as_f64());
            let lon = e.get("lon").or_else(|| e.pointer("/center/lon")).and_then(|x| x.as_f64());
            let (Some(lat), Some(lon)) = (lat, lon) else { continue };
            let t = &e["tags"];
            let s = |k: &str| t.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let name = [s("name"), s("brand"), s("operator")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
            let street = match (s("addr:street"), s("addr:housenumber")) {
                (st, n) if !st.is_empty() && !n.is_empty() => format!("{st} {n}"),
                (st, _) => st,
            };
            let sub = [street, s("addr:city")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
            out.push(Place { name, sub, lat, lon });
        }
        // nameless parkings and the like keep a place, named by their kind later
        let d = |p: &Place| {
            let (dy, dx) = (p.lat - near.0, (p.lon - near.1) * near.0.to_radians().cos());
            dy * dy + dx * dx
        };
        out.sort_by(|a, b| d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal));
        out.truncate(40);
        if out.len() >= 5 {
            return Ok(out);
        }
        last = out;
    }
    Ok(last)
}
