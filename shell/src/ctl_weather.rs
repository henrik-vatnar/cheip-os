//! Weather from open-meteo.com (free, no key): places saved in prefs
//! ("wx_places": name|sub|lat|lon;...), the current one in "wx_cur".
//! Network work in a thread; the last forecast is kept on disk so the app
//! opens with numbers even offline
use std::cell::RefCell;

use serde_json::Value;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::controller::{self, Shared};
use crate::{AppWindow, Icons, Weather, WxDay, WxHour, WxPlace};

#[derive(Clone)]
struct Place {
    name: String,
    sub: String,
    lat: f64,
    lon: f64,
}

thread_local! {
    static RESULTS: RefCell<Vec<Place>> = const { RefCell::new(Vec::new()) };
    static LAST: RefCell<Option<web_time::Instant>> = const { RefCell::new(None) };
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

fn places() -> Vec<Place> {
    pref("wx_places")
        .map(|v| {
            v.split(';')
                .filter_map(|p| {
                    let f: Vec<&str> = p.split('|').collect();
                    (f.len() == 4).then(|| Place { name: f[0].into(), sub: f[1].into(), lat: f[2].parse().unwrap_or(0.0), lon: f[3].parse().unwrap_or(0.0) })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Latitude and longitude of the place shown in Weather (Night Light's
/// sunset and sunrise)
pub fn current_latlon() -> Option<(f64, f64)> {
    let list = places();
    list.get(cur()).or(list.first()).map(|p| (p.lat, p.lon))
}

fn save_places(v: &[Place]) {
    save("wx_places", v.iter().map(|p| format!("{}|{}|{}|{}", p.name.replace(['|', ';'], " "), p.sub.replace(['|', ';'], " "), p.lat, p.lon)).collect::<Vec<_>>().join(";"));
}

fn cur() -> usize {
    pref("wx_cur").and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn cache_file() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".cache/cheip-weather.json"))
}

/// WMO weather code: words and a glyph
fn sky(ui: &AppWindow, code: i64, day: bool) -> (&'static str, slint::SharedString) {
    let i = ui.global::<Icons>();
    match code {
        0 => ("Clear", if day { i.get_sun_f() } else { i.get_bedtime_f() }),
        1 => ("Mostly clear", if day { i.get_sun_f() } else { i.get_bedtime_f() }),
        2 => ("Partly cloudy", i.get_cloud_f()),
        3 => ("Cloudy", i.get_cloud_f()),
        45 | 48 => ("Fog", i.get_cloud_f()),
        51 | 53 | 55 | 56 | 57 => ("Drizzle", i.get_rain_f()),
        61 | 63 | 66 => ("Rain", i.get_rain_f()),
        65 | 67 => ("Heavy rain", i.get_rain_f()),
        71 | 73 | 75 | 77 => ("Snow", i.get_cloud_f()),
        80 | 81 => ("Showers", i.get_rain_f()),
        82 => ("Heavy showers", i.get_rain_f()),
        85 | 86 => ("Snow showers", i.get_cloud_f()),
        95 | 96 | 99 => ("Thunderstorm", i.get_bolt_f()),
        _ => ("", i.get_cloud_f()),
    }
}

fn push_places(ui: &AppWindow) {
    let c = cur();
    let v: Vec<WxPlace> = places().iter().enumerate().map(|(i, p)| WxPlace { name: p.name.clone().into(), sub: p.sub.clone().into(), cur: i == c }).collect();
    ui.global::<Weather>().set_places(ModelRc::new(VecModel::from(v)));
}

fn apply(ui: &AppWindow, place: &str, j: &Value) {
    let w = ui.global::<Weather>();
    let c = &j["current"];
    let day = c["is_day"].as_i64().unwrap_or(1) == 1;
    let (desc, glyph) = sky(ui, c["weather_code"].as_i64().unwrap_or(-1), day);
    // Fahrenheit when chosen in the app's options
    let f = pref("wx_unit").as_deref() == Some("1");
    let cv = move |x: f64| if f { x * 9.0 / 5.0 + 32.0 } else { x };
    let t = |v: &Value| v.as_f64().map(|x| format!("{}°", cv(x).round() as i64)).unwrap_or_default();
    w.set_place(place.into());
    w.set_day(day);
    w.set_temp(t(&c["temperature_2m"]).into());
    w.set_desc(crate::i18n::tr(desc).into());
    w.set_glyph(glyph);
    w.set_feels(format!("Feels like {}", t(&c["apparent_temperature"])).into());
    w.set_humidity(c["relative_humidity_2m"].as_f64().map(|h| format!("{}%", h.round())).unwrap_or_default().into());
    w.set_wind(c["wind_speed_10m"].as_f64().map(|h| if f { format!("{} mph", (h / 1.609).round()) } else { format!("{} km/h", h.round()) }).unwrap_or_default().into());
    let d = &j["daily"];
    let hm = |v: &Value| v.as_str().and_then(|s| s.split('T').nth(1)).unwrap_or("").to_string();
    w.set_sun(format!("{} {}", hm(&d["sunrise"][0]), hm(&d["sunset"][0])).trim().replace(' ', "  ").into());
    // next 24 hours from now
    let h = &j["hourly"];
    let now = c["time"].as_str().unwrap_or("").get(0..13).unwrap_or("").to_string();
    let times = h["time"].as_array().cloned().unwrap_or_default();
    let start = times.iter().position(|x| x.as_str().map(|s| s.get(0..13) == Some(now.as_str())).unwrap_or(false)).unwrap_or(0);
    let mut hours = Vec::new();
    for k in start..(start + 24).min(times.len()) {
        let hour: i64 = times[k].as_str().and_then(|s| s.get(11..13)).and_then(|s| s.parse().ok()).unwrap_or(12);
        let code = h["weather_code"][k].as_i64().unwrap_or(-1);
        let (_, g) = sky(ui, code, (7..20).contains(&hour));
        let rain = h["precipitation_probability"][k].as_i64().unwrap_or(0);
        hours.push(WxHour {
            time: if k == start { "Now".into() } else { format!("{hour:02}").into() },
            temp: t(&h["temperature_2m"][k]).into(),
            glyph: g,
            rain: if rain >= 20 { format!("{rain}%").into() } else { "".into() },
        });
    }
    w.set_hours(ModelRc::new(VecModel::from(hours)));
    let mut days = Vec::new();
    let (mut lo_all, mut hi_all) = (i32::MAX, i32::MIN);
    for k in 0..d["time"].as_array().map(|a| a.len()).unwrap_or(0) {
        let date = d["time"][k].as_str().unwrap_or("");
        let wd = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").map(|x| {
            use chrono::Datelike;
            x.weekday().num_days_from_sunday() as usize
        });
        let lo = cv(d["temperature_2m_min"][k].as_f64().unwrap_or(0.0)).round() as i32;
        let hi = cv(d["temperature_2m_max"][k].as_f64().unwrap_or(0.0)).round() as i32;
        lo_all = lo_all.min(lo);
        hi_all = hi_all.max(hi);
        let (desc, g) = sky(ui, d["weather_code"][k].as_i64().unwrap_or(-1), true);
        let rain = d["precipitation_probability_max"][k].as_i64().unwrap_or(0);
        days.push(WxDay {
            day: if k == 0 { crate::i18n::tr("Today").into() } else { wd.map(|i| crate::i18n::tr(crate::calendar::WEEKDAYS[(i + 6) % 7]).chars().take(3).collect::<String>()).unwrap_or_default().into() },
            glyph: g,
            lo,
            hi,
            rain: if rain >= 20 { format!("{rain}%").into() } else { "".into() },
            desc: crate::i18n::tr(desc).into(),
        });
    }
    if lo_all <= hi_all {
        w.set_lo_all(lo_all);
        w.set_hi_all(hi_all);
    }
    w.set_days(ModelRc::new(VecModel::from(days)));
    let when = c["time"].as_str().and_then(|s| s.get(11..16)).unwrap_or("");
    w.set_updated(format!("Updated at {when}").into());
}

#[cfg(feature = "native")]
fn get(url: &str) -> Result<Value, String> {
    if !crate::perms::allowed("weather", "net") {
        return Err("Network is turned off for Weather in Settings > Apps".into());
    }
    ureq::get(url).set("User-Agent", "CheipOS (weather)").timeout(std::time::Duration::from_secs(20)).call().map_err(|e| e.to_string())?.into_json::<Value>().map_err(|e| e.to_string())
}

#[cfg(not(feature = "native"))]
fn get(_url: &str) -> Result<Value, String> {
    Err("offline".into())
}

fn refresh(ui: &AppWindow) {
    let list = places();
    let Some(p) = list.get(cur().min(list.len().saturating_sub(1))).cloned() else {
        ui.global::<Weather>().set_adding(true);
        return;
    };
    let w = ui.global::<Weather>();
    w.set_loading(true);
    w.set_place(p.name.clone().into());
    LAST.with(|l| *l.borrow_mut() = Some(web_time::Instant::now()));
    crate::bg(move || {
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m&hourly=temperature_2m,weather_code,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,precipitation_probability_max&timezone=auto&forecast_days=7",
            p.lat, p.lon
        );
        let r = get(&url);
        if let (Ok(j), Some(f)) = (&r, cache_file()) {
            let _ = std::fs::write(f, serde_json::json!({ "place": p.name, "data": j }).to_string());
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = controller::ui_handle() else { return };
            let w = ui.global::<Weather>();
            w.set_loading(false);
            match r {
                Ok(j) => {
                    w.set_error("".into());
                    apply(&ui, &p.name, &j);
                }
                Err(_) => w.set_error(crate::i18n::tr("No connection to the weather service. Showing the last forecast").into()),
            }
        });
    });
}

/// Units changed: the last forecast again, converted
pub fn reapply(ui: &AppWindow) {
    if let Some(Ok(v)) = cache_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| serde_json::from_str::<Value>(&t)) {
        apply(ui, v["place"].as_str().unwrap_or(""), &v["data"]);
    }
}

pub fn wire(ui: &AppWindow, _st: &Shared) {
    // the last forecast, at once
    if let Some(Ok(v)) = cache_file().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| serde_json::from_str::<Value>(&t)) {
        apply(ui, v["place"].as_str().unwrap_or(""), &v["data"]);
    }
    push_places(ui);
    let w = ui.global::<Weather>();
    w.on_opened(|| {
        if let Some(ui) = controller::ui_handle() {
            opened(&ui);
        }
    });
    w.on_refresh(|| {
        if let Some(ui) = controller::ui_handle() {
            refresh(&ui);
        }
    });
    w.on_search(|q| {
        let q = q.trim().to_string();
        if q.chars().count() < 2 {
            return;
        }
        crate::bg(move || {
            let enc: String = q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            let r = get(&format!("https://geocoding-api.open-meteo.com/v1/search?name={enc}&count=8&language=en&format=json"));
            let found: Vec<Place> = r
                .ok()
                .and_then(|j| j["results"].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .map(|x| Place {
                    name: x["name"].as_str().unwrap_or("").into(),
                    sub: [x["admin1"].as_str().unwrap_or(""), x["country"].as_str().unwrap_or("")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", "),
                    lat: x["latitude"].as_f64().unwrap_or(0.0),
                    lon: x["longitude"].as_f64().unwrap_or(0.0),
                })
                .collect();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = controller::ui_handle() else { return };
                let v: Vec<WxPlace> = found.iter().map(|p| WxPlace { name: p.name.clone().into(), sub: p.sub.clone().into(), cur: false }).collect();
                ui.global::<Weather>().set_results(ModelRc::new(VecModel::from(v)));
                RESULTS.with(|r| *r.borrow_mut() = found);
            });
        });
    });
    w.on_add(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        let Some(p) = RESULTS.with(|r| r.borrow().get(i as usize).cloned()) else { return };
        let mut list = places();
        list.retain(|x| !(x.name == p.name && x.sub == p.sub));
        list.push(p);
        save_places(&list);
        save("wx_cur", (list.len() - 1).to_string());
        ui.global::<Weather>().set_results(ModelRc::default());
        push_places(&ui);
        refresh(&ui);
    });
    w.on_select(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        save("wx_cur", i.to_string());
        push_places(&ui);
        refresh(&ui);
    });
    w.on_here(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let gps_on = controller::shared().and_then(|st| st.try_borrow().ok().map(|s| s.toggle_on("gps"))).unwrap_or(false);
        if gps_on {
            locate(&ui);
        } else {
            ui.global::<Weather>().set_gps_ask(true);
        }
    });
    w.on_gps_allow(|| {
        let Some(ui) = controller::ui_handle() else { return };
        ui.global::<Weather>().set_gps_ask(false);
        let gps_on = controller::shared().and_then(|st| st.try_borrow().ok().map(|s| s.toggle_on("gps"))).unwrap_or(false);
        if !gps_on {
            // the same switch as the quick settings tile
            ui.global::<crate::Sys>().invoke_toggle("gps".into());
        }
        locate(&ui);
    });
    w.on_remove(|i| {
        let Some(ui) = controller::ui_handle() else { return };
        let mut list = places();
        if (i as usize) < list.len() {
            list.remove(i as usize);
        }
        save_places(&list);
        save("wx_cur", "0".into());
        push_places(&ui);
        refresh(&ui);
    });
}

/// The Weather app was opened: new numbers if the last ones are 15 min old
pub fn opened(ui: &AppWindow) {
    let stale = LAST.with(|l| l.borrow().map(|t| t.elapsed().as_secs() > 900).unwrap_or(true));
    if stale {
        refresh(ui);
    }
}

/// A sample forecast for the screenshots
pub fn preview(ui: &AppWindow) {
    save_places(&[Place { name: "Sesto Calende".into(), sub: "Lombardy, Italy".into(), lat: 45.73, lon: 8.63 }]);
    LAST.with(|l| *l.borrow_mut() = Some(web_time::Instant::now()));
    let mut hours_t = Vec::new();
    let mut hours_temp = Vec::new();
    let mut hours_code = Vec::new();
    let mut hours_rain = Vec::new();
    for h in 0..48 {
        hours_t.push(format!("2026-12-0{}T{:02}:00", 2 + h / 24, h % 24));
        hours_temp.push(6.0 + ((h as f64 - 6.0) / 24.0 * std::f64::consts::TAU).sin() * 4.0);
        hours_code.push([1, 2, 3, 61, 3, 2][h % 6]);
        hours_rain.push([0, 10, 30, 70, 40, 10][h % 6]);
    }
    let j = serde_json::json!({
        "current": { "time": "2026-12-02T11:00", "temperature_2m": 8.4, "apparent_temperature": 6.1, "relative_humidity_2m": 71, "is_day": 1, "weather_code": 2, "wind_speed_10m": 9.0 },
        "hourly": { "time": hours_t, "temperature_2m": hours_temp, "weather_code": hours_code, "precipitation_probability": hours_rain },
        "daily": {
            "time": ["2026-12-02","2026-12-03","2026-12-04","2026-12-05","2026-12-06","2026-12-07","2026-12-08"],
            "weather_code": [2, 61, 63, 3, 0, 1, 71],
            "temperature_2m_min": [3, 4, 5, 2, -1, 0, -2],
            "temperature_2m_max": [10, 9, 8, 7, 9, 11, 4],
            "precipitation_probability_max": [10, 80, 90, 30, 0, 5, 60],
            "sunrise": ["2026-12-02T07:44"], "sunset": ["2026-12-02T16:42"]
        }
    });
    apply(ui, "Sesto Calende", &j);
    let v = vec![WxPlace { name: "Sesto Calende".into(), sub: "Lombardy, Italy".into(), cur: true }, WxPlace { name: "Milan".into(), sub: "Lombardy, Italy".into(), cur: false }, WxPlace { name: "Tunis".into(), sub: "Tunisia".into(), cur: false }];
    ui.global::<Weather>().set_places(ModelRc::new(VecModel::from(v)));
}

/// The phone's own place from the GPS (up to two minutes for a first fix),
/// then its name from OpenStreetMap; kept as "My location" among the places
fn locate(ui: &AppWindow) {
    let w = ui.global::<Weather>();
    if w.get_locating() {
        return;
    }
    w.set_locating(true);
    w.set_error("".into());
    crate::bg(move || {
        let mut fix = None;
        for _ in 0..40 {
            if let Some(p) = crate::modem::location().filter(|(a, b)| *a != 0.0 || *b != 0.0) {
                fix = Some(p);
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        let named = fix.and_then(|(lat, lon)| {
            let j = get(&format!("https://nominatim.openstreetmap.org/reverse?format=jsonv2&zoom=10&accept-language=en&lat={lat:.4}&lon={lon:.4}")).ok()?;
            let a = &j["address"];
            let name = ["city", "town", "village", "municipality", "county"].iter().find_map(|k| a[*k].as_str()).map(String::from)?;
            let sub = [a["state"].as_str().unwrap_or(""), a["country"].as_str().unwrap_or("")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ");
            Some((name, sub))
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = controller::ui_handle() else { return };
            let w = ui.global::<Weather>();
            w.set_locating(false);
            let Some((lat, lon)) = fix else {
                w.set_error(crate::i18n::tr("No GPS signal yet. Try outside or near a window, then tap again").into());
                return;
            };
            let (name, sub) = named.unwrap_or_else(|| ("My location".into(), format!("{lat:.3}, {lon:.3}")));
            let mut list = places();
            list.retain(|x| x.name != "My location" && !(x.name == name && x.sub == sub));
            list.insert(0, Place { name, sub, lat, lon });
            save_places(&list);
            save("wx_cur", "0".into());
            w.set_adding(false);
            push_places(&ui);
            refresh(&ui);
        });
    });
}
