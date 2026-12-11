//! App Orologio: sveglie, fusi orari, timer e cronometro.

use crate::controller::{model, ui_handle, Shared};
use crate::store::Alarm;
use crate::with;
use crate::*;
use chrono::{Datelike, Duration as CDur, Local, NaiveDateTime, Timelike};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::time::Duration;

/// Cities for the world clock, with their real time zone (summer time included)
pub const CITIES: [(&str, &str); 81] = [
    ("Rome", "Europe/Rome"),
    ("Milan", "Europe/Rome"),
    ("Naples", "Europe/Rome"),
    ("London", "Europe/London"),
    ("Paris", "Europe/Paris"),
    ("Berlin", "Europe/Berlin"),
    ("Madrid", "Europe/Madrid"),
    ("Barcelona", "Europe/Madrid"),
    ("Lisbon", "Europe/Lisbon"),
    ("Amsterdam", "Europe/Amsterdam"),
    ("Brussels", "Europe/Brussels"),
    ("Zurich", "Europe/Zurich"),
    ("Vienna", "Europe/Vienna"),
    ("Prague", "Europe/Prague"),
    ("Warsaw", "Europe/Warsaw"),
    ("Budapest", "Europe/Budapest"),
    ("Bucharest", "Europe/Bucharest"),
    ("Athens", "Europe/Athens"),
    ("Istanbul", "Europe/Istanbul"),
    ("Moscow", "Europe/Moscow"),
    ("Kyiv", "Europe/Kyiv"),
    ("Stockholm", "Europe/Stockholm"),
    ("Oslo", "Europe/Oslo"),
    ("Copenhagen", "Europe/Copenhagen"),
    ("Helsinki", "Europe/Helsinki"),
    ("Dublin", "Europe/Dublin"),
    ("Reykjavik", "Atlantic/Reykjavik"),
    ("Tunis", "Africa/Tunis"),
    ("Cairo", "Africa/Cairo"),
    ("Casablanca", "Africa/Casablanca"),
    ("Algiers", "Africa/Algiers"),
    ("Lagos", "Africa/Lagos"),
    ("Nairobi", "Africa/Nairobi"),
    ("Johannesburg", "Africa/Johannesburg"),
    ("Dakar", "Africa/Dakar"),
    ("Dubai", "Asia/Dubai"),
    ("Riyadh", "Asia/Riyadh"),
    ("Doha", "Asia/Qatar"),
    ("Tehran", "Asia/Tehran"),
    ("Karachi", "Asia/Karachi"),
    ("Mumbai", "Asia/Kolkata"),
    ("New Delhi", "Asia/Kolkata"),
    ("Dhaka", "Asia/Dhaka"),
    ("Bangkok", "Asia/Bangkok"),
    ("Jakarta", "Asia/Jakarta"),
    ("Singapore", "Asia/Singapore"),
    ("Kuala Lumpur", "Asia/Kuala_Lumpur"),
    ("Manila", "Asia/Manila"),
    ("Hong Kong", "Asia/Hong_Kong"),
    ("Shanghai", "Asia/Shanghai"),
    ("Beijing", "Asia/Shanghai"),
    ("Taipei", "Asia/Taipei"),
    ("Seoul", "Asia/Seoul"),
    ("Tokyo", "Asia/Tokyo"),
    ("Jerusalem", "Asia/Jerusalem"),
    ("Sydney", "Australia/Sydney"),
    ("Melbourne", "Australia/Melbourne"),
    ("Perth", "Australia/Perth"),
    ("Auckland", "Pacific/Auckland"),
    ("Honolulu", "Pacific/Honolulu"),
    ("New York", "America/New_York"),
    ("Boston", "America/New_York"),
    ("Miami", "America/New_York"),
    ("Toronto", "America/Toronto"),
    ("Montreal", "America/Toronto"),
    ("Chicago", "America/Chicago"),
    ("Denver", "America/Denver"),
    ("Los Angeles", "America/Los_Angeles"),
    ("San Francisco", "America/Los_Angeles"),
    ("Seattle", "America/Los_Angeles"),
    ("Vancouver", "America/Vancouver"),
    ("Anchorage", "America/Anchorage"),
    ("Mexico City", "America/Mexico_City"),
    ("Havana", "America/Havana"),
    ("Bogota", "America/Bogota"),
    ("Lima", "America/Lima"),
    ("Caracas", "America/Caracas"),
    ("Santiago", "America/Santiago"),
    ("Buenos Aires", "America/Argentina/Buenos_Aires"),
    ("Sao Paulo", "America/Sao_Paulo"),
    ("Rio de Janeiro", "America/Sao_Paulo"),
];

/// Minutes ahead of UTC right now in that zone
fn offset_now(tz: &str) -> i32 {
    use chrono::Offset;
    tz.parse::<chrono_tz::Tz>()
        .map(|z| chrono::Utc::now().with_timezone(&z).offset().fix().local_minus_utc() / 60)
        .unwrap_or(0)
}

#[derive(Default)]
struct Clk {
    timer_total: i64,
    timer_end: i64,
    timer_left: i64,
    timer_state: i32,
    sw_start: i64,
    sw_acc: i64,
    sw_running: bool,
    laps: Vec<i64>,
    ticker: Option<slint::Timer>,
    minute: Option<slint::Timer>,
    ring: Option<slint::Timer>,
    snooze_at: Option<(i64, String)>,
    last_check: String,
}

thread_local! {
    static C: RefCell<Clk> = RefCell::new(Clk::default());
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn hms(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn sw_fmt(ms: i64) -> String {
    let cs = ms / 10;
    let (m, s, c) = (cs / 6000, (cs / 100) % 60, cs % 100);
    if m >= 60 {
        format!("{}:{:02}:{s:02}.{c:02}", m / 60, m % 60)
    } else {
        format!("{m:02}:{s:02}.{c:02}")
    }
}


fn days_label(mask: u8) -> String {
    match mask {
        0 => crate::i18n::tr("Once"),
        0x7f => crate::i18n::tr("Every day"),
        0x1f => crate::i18n::tr("Weekdays"),
        0x60 => crate::i18n::tr("Weekends"),
        m => (0..7).filter(|i| m & (1 << i) != 0).map(|i| crate::i18n::tr(crate::calendar::WEEKDAYS[i]).chars().take(3).collect::<String>()).collect::<Vec<_>>().join(", "),
    }
}

/// Prossimo momento in cui suona la sveglia
fn next_fire(a: &Alarm, now: NaiveDateTime) -> Option<NaiveDateTime> {
    if !a.on {
        return None;
    }
    for d in 0..8 {
        let day = now.date() + CDur::days(d);
        let t = day.and_hms_opt(a.h, a.m, 0)?;
        if t <= now {
            continue;
        }
        let wd = day.weekday().num_days_from_monday();
        if a.days == 0 || a.days & (1 << wd) != 0 {
            return Some(t);
        }
    }
    None
}

/// A time on the phone's clock as Unix seconds (None inside a summer time gap)
pub fn unix_secs(t: NaiveDateTime) -> Option<i64> {
    use chrono::TimeZone;
    Local.from_local_datetime(&t).earliest().map(|t| t.timestamp())
}

/// The next alarm, snooze or timer end (Unix seconds): sleep must end before
pub fn next_due(alarms: &[Alarm]) -> Option<i64> {
    let now = Local::now().naive_local();
    let alarm = alarms.iter().filter_map(|a| next_fire(a, now)).filter_map(unix_secs).min();
    let (snooze, timer) = C.with(|c| {
        let c = c.borrow();
        (c.snooze_at.as_ref().map(|s| s.0 / 1000), (c.timer_state == 1).then_some(c.timer_end / 1000))
    });
    alarm.into_iter().chain(snooze).chain(timer).min()
}

fn until(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let mins = (t - now).num_minutes() + 1;
    let (h, m) = (mins / 60, mins % 60);
    match (h, m) {
        (0, m) => format!("{} {m} min", crate::i18n::tr("In")),
        (h, 0) => format!("{} {h} h", crate::i18n::tr("In")),
        (h, m) => format!("{} {h} h {m} min", crate::i18n::tr("In")),
    }
}

pub fn push_alarms(ui: &AppWindow, alarms: &[Alarm]) {
    let now = Local::now().naive_local();
    let mut v: Vec<&Alarm> = alarms.iter().collect();
    v.sort_by_key(|a| (a.h, a.m));
    let rows: Vec<AlarmRow> = v
        .iter()
        .map(|a| AlarmRow {
            id: a.id,
            time: format!("{:02}:{:02}", a.h, a.m).into(),
            label: a.label.clone().into(),
            days: days_label(a.days).into(),
            on: a.on,
            next: next_fire(a, now).map(|t| format!("{} · {}", days_label(a.days), until(t, now))).unwrap_or_default().into(),
            mask: a.days as i32,
        })
        .collect();
    let next = alarms.iter().filter_map(|a| next_fire(a, now)).min();
    let c = ui.global::<Clock>();
    c.set_alarms(model(rows));
    c.set_next_alarm(
        next.map(|t| {
            let wd = t.date().weekday().num_days_from_monday() as usize;
            if t.date() == now.date() {
                format!("{:02}:{:02}", t.hour(), t.minute())
            } else {
                format!("{} {:02}:{:02}", crate::i18n::tr(crate::calendar::WEEKDAYS[wd]).chars().take(3).collect::<String>(), t.hour(), t.minute())
            }
        })
        .unwrap_or_default()
        .into(),
    );
}

thread_local! {
    /// Every time zone of the system (zone1970.tab), named by its city,
    /// plus the world clock cities: the phone's own zone can be any of them
    static ZONES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

fn zones() -> Vec<(String, String)> {
    ZONES.with(|z| {
        let mut z = z.borrow_mut();
        if z.is_empty() {
            let mut v: Vec<(String, String)> = CITIES.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect();
            let tab = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab")
                .or_else(|_| std::fs::read_to_string("/usr/share/zoneinfo/zone.tab"))
                .unwrap_or_default();
            for l in tab.lines().filter(|l| !l.starts_with('#')) {
                let Some(tz) = l.split('\t').nth(2) else { continue };
                let city = tz.rsplit('/').next().unwrap_or(tz).replace('_', " ");
                if !v.iter().any(|(n, t)| *n == city || *t == tz) {
                    v.push((city, tz.to_string()));
                }
            }
            *z = v;
        }
        z.clone()
    })
}

/// Settings > Date & time > Time zone, and the first start: the city list
/// over everything (mode 2), choosing one sets the phone's zone
pub fn open_zone_picker(ui: &AppWindow) {
    let g = ui.global::<Clock>();
    g.set_city_mode(2);
    city_options(ui, "");
    g.set_city_picking(true);
}

fn city_options(ui: &AppWindow, q: &str) {
    let q = q.trim().to_lowercase();
    let all = if ui.global::<Clock>().get_city_mode() >= 1 {
        zones()
    } else {
        CITIES.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect()
    };
    let mut v: Vec<CityRow> = all
        .iter()
        .filter(|(n, z)| q.is_empty() || n.to_lowercase().contains(&q) || z.to_lowercase().contains(&q))
        .map(|(n, z)| {
            let off = offset_now(z);
            let t = chrono::Utc::now().naive_utc() + CDur::minutes(off as i64);
            let h = off as f32 / 60.0;
            let diff = if h.fract() == 0.0 { format!("UTC{:+}", h as i32) } else { format!("UTC{:+.1}", h) };
            CityRow { city: n.as_str().into(), time: format!("{:02}:{:02}", t.hour(), t.minute()).into(), diff: diff.into(), night: !(7..19).contains(&t.hour()), home: false }
        })
        .collect();
    v.sort_by(|a, b| a.city.cmp(&b.city));
    ui.global::<Clock>().set_city_options(model(v));
}

pub fn push_cities(ui: &AppWindow, cities: &[String]) {
    let local = Local::now();
    let local_off = local.offset().local_minus_utc() / 60;
    let utc = chrono::Utc::now().naive_utc();
    let rows: Vec<CityRow> = cities
        .iter()
        .filter_map(|name| CITIES.iter().find(|(n, _)| n == name))
        .map(|(n, tz)| {
            let off = offset_now(tz);
            let t = utc + CDur::minutes(off as i64);
            let diff = off - local_off;
            let day = if t.date() > local.naive_local().date() { "Tomorrow" } else if t.date() < local.naive_local().date() { "Yesterday" } else { "Today" };
            let hours = diff as f32 / 60.0;
            let d = if diff == 0 {
                format!("{day}, same time")
            } else {
                let h = if hours.fract() == 0.0 { format!("{}", hours.abs() as i32) } else { format!("{:.1}", hours.abs()) };
                format!("{day}, {h} h {}", if diff > 0 { "ahead" } else { "behind" })
            };
            CityRow { city: (*n).into(), time: format!("{:02}:{:02}", t.hour(), t.minute()).into(), diff: d.into(), night: !(7..19).contains(&t.hour()), home: false }
        })
        .collect();
    // the phone's own zone always first (it cannot be removed, it changes
    // with the time zone), then the cities added, without a copy of it
    let home = ui.global::<Clock>().get_local_city();
    let lt = local.naive_local();
    let mut all = vec![CityRow { city: home.clone(), time: format!("{:02}:{:02}", lt.hour(), lt.minute()).into(), diff: "Your time zone".into(), night: !(7..19).contains(&lt.hour()), home: true }];
    all.extend(rows.into_iter().filter(|r| r.city != home));
    ui.global::<Clock>().set_cities(model(all));
}

fn push_timer(ui: &AppWindow, c: &Clk) {
    let g = ui.global::<Clock>();
    let left = match c.timer_state {
        1 => c.timer_end - now_ms(),
        2 => c.timer_left,
        3 => 0,
        _ => 0,
    };
    g.set_timer_state(c.timer_state);
    g.set_timer_label(if c.timer_state == 3 { "0:00".into() } else { hms(left).into() });
    g.set_timer_progress(if c.timer_total > 0 { (left.max(0) as f32 / c.timer_total as f32).clamp(0.0, 1.0) } else { 0.0 });
}

fn sw_elapsed(c: &Clk) -> i64 {
    c.sw_acc + if c.sw_running { now_ms() - c.sw_start } else { 0 }
}

fn push_sw(ui: &AppWindow, c: &Clk) {
    let g = ui.global::<Clock>();
    let e = sw_elapsed(c);
    g.set_sw_label(sw_fmt(e).into());
    g.set_sw_running(c.sw_running);
    g.set_sw_sweep((e % 60_000) as f32 / 60_000.0);
    let mut prev = 0;
    let mut rows: Vec<LapRow> = c
        .laps
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let r = LapRow { n: i as i32 + 1, lap: sw_fmt(t - prev).into(), total: sw_fmt(*t).into() };
            prev = *t;
            r
        })
        .collect();
    rows.reverse();
    g.set_laps(model(rows));
}

/// Aggiornamento rapido mentre timer o cronometro corrono
fn ensure_ticker() {
    C.with(|c| {
        let mut c = c.borrow_mut();
        let need = c.timer_state == 1 || c.sw_running;
        if !need {
            c.ticker = None;
            return;
        }
        if c.ticker.is_some() {
            return;
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(33), tick);
        c.ticker = Some(t);
    });
}

fn tick() {
    let Some(ui) = ui_handle() else { return };
    let done = C.with(|c| {
        let mut c = c.borrow_mut();
        let mut done = false;
        if c.timer_state == 1 && now_ms() >= c.timer_end {
            c.timer_state = 3;
            done = true;
        }
        push_timer(&ui, &c);
        if c.sw_running {
            push_sw(&ui, &c);
        }
        done
    });
    if done {
        ring(&ui, "timer", "Time's up", "Timer");
    }
    ensure_ticker();
}

/// Suoneria a ripetizione e schermata a tutto schermo
fn ring(ui: &AppWindow, kind: &str, label: &str, title: &str) {
    let g = ui.global::<Clock>();
    g.set_ring_kind(kind.into());
    g.set_ring_label(label.into());
    g.set_ring_time(if kind == "timer" { title.into() } else { ui.global::<Sys>().get_time() });
    g.set_ringing(true);
    C.with(|c| {
        let t = slint::Timer::default();
        let play = || {
            if let Some(ui) = ui_handle() {
                // alarms and timers have their own sound, not the ringtone
                let sys = ui.global::<Sys>();
                crate::controller::play_system(crate::feedback::Sound::Alarm(sys.get_alarm_tone()), sys.get_alarm_volume().max(0.05));
                crate::feedback::vibrate(800);
            }
        };
        play();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(crate::feedback::RING_CYCLE_MS), play);
        c.borrow_mut().ring = Some(t);
    });
}

fn stop_ring(ui: &AppWindow) {
    ui.global::<Clock>().set_ringing(false);
    C.with(|c| c.borrow_mut().ring = None);
}

/// Controllo delle sveglie, una volta al secondo
fn check_alarms(st: &Shared) {
    let Some(ui) = ui_handle() else { return };
    let now = Local::now().naive_local();
    let key = now.format("%Y%m%d%H%M").to_string();
    // posticipata
    let snoozed = C.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((at, label)) = c.snooze_at.clone() {
            if now_ms() >= at {
                c.snooze_at = None;
                return Some(label);
            }
        }
        None
    });
    if let Some(label) = snoozed {
        ring(&ui, "alarm", &label, "");
    }
    let fresh = C.with(|c| {
        let mut c = c.borrow_mut();
        if c.last_check == key {
            false
        } else {
            c.last_check = key;
            true
        }
    });
    if !fresh {
        return;
    }
    let mut s = st.borrow_mut();
    let wd = now.date().weekday().num_days_from_monday();
    let mut fire: Option<String> = None;
    for a in s.store.data.alarms.iter_mut() {
        if a.on && a.h == now.hour() && a.m == now.minute() && (a.days == 0 || a.days & (1 << wd) != 0) {
            fire = Some(if a.label.is_empty() { "Alarm".into() } else { a.label.clone() });
            if a.days == 0 {
                a.on = false;
            }
        }
    }
    if fire.is_some() {
        s.store.save();
    }
    push_alarms(&ui, &s.store.data.alarms);
    push_cities(&ui, &s.store.data.cities);
    drop(s);
    if let Some(label) = fire {
        ring(&ui, "alarm", &label, "");
    }
}

pub fn wire(ui: &AppWindow, st: &Shared) {
    {
        let s = st.borrow();
        push_alarms(ui, &s.store.data.alarms);
        let tz = if s.live { crate::system::timezone() } else { "Europe/Rome".into() };
        ui.global::<Clock>().set_local_city(tz.rsplit('/').next().unwrap_or("Rome").replace('_', " ").into());
        push_cities(ui, &s.store.data.cities);
    }
    C.with(|c| {
        let mut c = c.borrow_mut();
        push_timer(ui, &c);
        push_sw(ui, &c);
        let t = slint::Timer::default();
        let st2 = st.clone();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || check_alarms(&st2));
        c.minute = Some(t);
    });
    let g = ui.global::<Clock>();

    g.on_alarm_add(with!(ui, st, |ui, s, h, m, label| {
        let id = s.store.data.alarms.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        s.store.data.alarms.push(Alarm { id, h: h.clamp(0, 23) as u32, m: m.clamp(0, 59) as u32, label: label.to_string(), days: 0, on: true });
        s.store.save();
        push_alarms(&ui, &s.store.data.alarms);
        if let Some(a) = s.store.data.alarms.last() {
            if let Some(t) = next_fire(a, Local::now().naive_local()) {
                crate::controller::toast(&ui, &format!("Alarm set for {}", until(t, Local::now().naive_local()).to_lowercase()));
            }
        }
    }));
    g.on_alarm_toggle(with!(ui, st, |ui, s, id, on| {
        if let Some(a) = s.store.data.alarms.iter_mut().find(|a| a.id == id) {
            a.on = on;
        }
        s.store.save();
        push_alarms(&ui, &s.store.data.alarms);
    }));
    g.on_alarm_delete(with!(ui, st, |ui, s, id| {
        s.store.data.alarms.retain(|a| a.id != id);
        s.store.save();
        push_alarms(&ui, &s.store.data.alarms);
    }));
    g.on_alarm_day(with!(ui, st, |ui, s, id, day| {
        if let Some(a) = s.store.data.alarms.iter_mut().find(|a| a.id == id) {
            a.days ^= 1 << day.clamp(0, 6);
            a.on = true;
        }
        s.store.save();
        push_alarms(&ui, &s.store.data.alarms);
    }));
    g.on_city_add(with!(ui, st, |ui, _s| {
        // + opens the list of cities to pick from
        city_options(&ui, "");
        ui.global::<Clock>().set_city_mode(0);
        ui.global::<Clock>().set_city_picking(true);
    }));
    g.on_city_search(with!(ui, st, |ui, _s, q| { city_options(&ui, q.as_str()); }));
    g.on_city_choose(with!(ui, st, |ui, s, name| {
        let name = name.to_string();
        if ui.global::<Clock>().get_city_mode() >= 1 {
            // The phone's own time zone
            if let Some((n, tz)) = zones().into_iter().find(|(n, _)| *n == name) {
                if s.live {
                    crate::system::helper(&["tz", &tz]);
                    // the shell's own clock follows the new zone at once
                    std::env::set_var("TZ", format!(":/usr/share/zoneinfo/{tz}"));
                }
                ui.global::<Clock>().set_local_city(n.as_str().into());
                ui.global::<Settings>().set_timezone(tz.as_str().into());
                crate::controller::toast(&ui, &format!("Time zone: {n}"));
                crate::controller::push_clock_force(&ui);
            }
            ui.global::<Clock>().set_city_picking(false);
            crate::ctl_settings::reshow(&ui, &s);
            push_cities(&ui, &s.store.data.cities);
            return;
        }
        if CITIES.iter().any(|(n, _)| *n == name) && !s.store.data.cities.iter().any(|c| *c == name) {
            s.store.data.cities.push(name);
            s.store.save();
        }
        ui.global::<Clock>().set_city_picking(false);
        push_cities(&ui, &s.store.data.cities);
    }));
    g.on_city_remove(with!(ui, st, |ui, s, name| {
        let before = s.store.data.cities.len();
        s.store.data.cities.retain(|c| c.as_str() != name.as_str());
        if s.store.data.cities.len() != before {
            s.store.save();
        }
        push_cities(&ui, &s.store.data.cities);
    }));

    g.on_timer_start(|| {
        let Some(ui) = ui_handle() else { return };
        let digits = ui.global::<Clock>().get_timer_input().to_string();
        let n: i64 = digits.parse().unwrap_or(0);
        let (h, m, s) = (n / 10000, (n / 100) % 100, n % 100);
        let total = ((h * 3600 + m * 60 + s) * 1000).max(1000);
        C.with(|c| {
            let mut c = c.borrow_mut();
            c.timer_total = total;
            c.timer_end = now_ms() + total;
            c.timer_state = 1;
            push_timer(&ui, &c);
        });
        ui.global::<Clock>().set_timer_input("".into());
        ensure_ticker();
    });
    g.on_timer_pause(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            c.timer_left = c.timer_end - now_ms();
            c.timer_state = 2;
            push_timer(&ui, &c);
        });
        ensure_ticker();
    });
    g.on_timer_resume(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            c.timer_end = now_ms() + c.timer_left;
            c.timer_state = 1;
            push_timer(&ui, &c);
        });
        ensure_ticker();
    });
    g.on_timer_reset(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            c.timer_state = 0;
            push_timer(&ui, &c);
        });
        ensure_ticker();
    });
    g.on_timer_plus(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            match c.timer_state {
                1 => c.timer_end += 60_000,
                2 => c.timer_left += 60_000,
                3 => {
                    c.timer_end = now_ms() + 60_000;
                    c.timer_state = 1;
                }
                _ => {}
            }
            c.timer_total += 60_000;
            push_timer(&ui, &c);
        });
        ensure_ticker();
    });

    g.on_sw_toggle(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            if c.sw_running {
                c.sw_acc += now_ms() - c.sw_start;
                c.sw_running = false;
            } else {
                c.sw_start = now_ms();
                c.sw_running = true;
            }
            push_sw(&ui, &c);
        });
        ensure_ticker();
    });
    g.on_sw_lap(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            let e = sw_elapsed(&c);
            c.laps.push(e);
            push_sw(&ui, &c);
        });
    });
    g.on_sw_reset(|| {
        let Some(ui) = ui_handle() else { return };
        C.with(|c| {
            let mut c = c.borrow_mut();
            c.sw_acc = 0;
            c.sw_running = false;
            c.laps.clear();
            push_sw(&ui, &c);
        });
        ensure_ticker();
    });

    g.on_ring_stop(|| {
        let Some(ui) = ui_handle() else { return };
        stop_ring(&ui);
        C.with(|c| {
            let mut c = c.borrow_mut();
            if c.timer_state == 3 {
                c.timer_state = 0;
                push_timer(&ui, &c);
            }
        });
    });
    g.on_ring_snooze(|| {
        let Some(ui) = ui_handle() else { return };
        let kind = ui.global::<Clock>().get_ring_kind().to_string();
        let label = ui.global::<Clock>().get_ring_label().to_string();
        stop_ring(&ui);
        if kind == "timer" {
            C.with(|c| {
                let mut c = c.borrow_mut();
                c.timer_end = now_ms() + 60_000;
                c.timer_total = 60_000;
                c.timer_state = 1;
                push_timer(&ui, &c);
            });
            ensure_ticker();
        } else {
            // 5, 10 or 15 minutes: the Clock's own setting
            let mins = crate::controller::shared().and_then(|st| st.try_borrow().ok().and_then(|s| s.store.data.prefs.get("clock_snooze").and_then(|v| v.parse::<usize>().ok())))
                .map(|i| [5i64, 10, 15][i.min(2)]).unwrap_or(10);
            C.with(|c| c.borrow_mut().snooze_at = Some((now_ms() + mins * 60_000, label)));
            crate::controller::toast(&ui, &format!("Snoozed for {mins} minutes"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn next_alarm_respects_days() {
        let now = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap().and_hms_opt(8, 0, 0).unwrap(); // venerdi
        let a = Alarm { id: 1, h: 7, m: 0, label: String::new(), days: 0x1f, on: true };
        assert_eq!(next_fire(&a, now).unwrap().date(), NaiveDate::from_ymd_opt(2026, 11, 30).unwrap());
        let once = Alarm { days: 0, ..a.clone() };
        assert_eq!(next_fire(&once, now).unwrap().date(), NaiveDate::from_ymd_opt(2026, 11, 28).unwrap());
        assert_eq!(days_label(0x60), "Weekends");
        assert_eq!(sw_fmt(61_230), "01:01.23");
        assert_eq!(hms(59_001), "01:00");
    }
}
