//! Telefono e Messaggi: rubrica, registro, chiamate e SMS via ModemManager.

use crate::controller::{initial, model, push_apps, push_notifs, when, CallState, Shared, State};
use crate::modem;
use crate::store::Message;
use crate::with;
use crate::*;
use chrono::{Local, Timelike};
use slint::{ComponentHandle, Model};

fn now_ts() -> i64 {
    Local::now().timestamp()
}

fn name_or_number(st: &State, number: &str) -> String {
    st.store.contact_name(number).unwrap_or_else(|| number.to_string())
}

pub fn contact_row(c: &crate::store::Contact) -> ContactRow {
    ContactRow {
        name: c.name.clone().into(),
        number: c.number.clone().into(),
        initial: initial(&c.name),
        favorite: c.favorite,
        section: "".into(),
        first: false,
        last: false,
    }
}

/// Sets the group header and the rounded ends of each group
fn group<T>(rows: &mut [T], key: impl Fn(&T) -> String, mut set: impl FnMut(&mut T, String, bool, bool)) {
    let keys: Vec<String> = rows.iter().map(&key).collect();
    for (i, r) in rows.iter_mut().enumerate() {
        let first = i == 0 || keys[i - 1] != keys[i];
        let last = i + 1 == keys.len() || keys[i + 1] != keys[i];
        set(r, if first { keys[i].clone() } else { String::new() }, first, last);
    }
}

/// Favorites first, then A to Z with a letter header per group
pub fn contact_rows(st: &State) -> Vec<ContactRow> {
    let mut list: Vec<&crate::store::Contact> = st.store.data.contacts.iter().collect();
    list.sort_by(|a, b| b.favorite.cmp(&a.favorite).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let mut rows: Vec<(bool, ContactRow)> = list.into_iter().map(|c| (c.favorite, contact_row(c))).collect();
    group(
        &mut rows,
        |(fav, r)| if *fav { "Favorites".to_string() } else { initial(&r.name).to_string() },
        |(_, r), section, first, last| {
            r.section = section.into();
            r.first = first;
            r.last = last;
        },
    );
    rows.into_iter().map(|(_, r)| r).collect()
}

fn day_label(ts: i64, today: chrono::NaiveDate) -> String {
    let Some(t) = chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local).date_naive()) else { return String::new() };
    match (today - t).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => t.format("%A").to_string(),
        _ => t.format("%a, %b %-d").to_string(),
    }
}

fn call_detail(dir: &str, secs: i64) -> String {
    let len = if secs >= 60 { format!("{} min", secs / 60) } else if secs > 0 { format!("{secs} s") } else { String::new() };
    let what = match dir {
        "missed" => "Missed",
        "in" => "Incoming",
        _ => "Outgoing",
    };
    if len.is_empty() || dir == "missed" { what.to_string() } else { format!("{what} \u{b7} {len}") }
}

/// Letters to keypad digits (T9): "Anna" is 2662
fn t9(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='c' => '2',
            'd'..='f' => '3',
            'g'..='i' => '4',
            'j'..='l' => '5',
            'm'..='o' => '6',
            'p'..='s' => '7',
            't'..='v' => '8',
            'w'..='z' => '9',
            ' ' => ' ',
            _ => '1',
        })
        .collect()
}

/// Contacts for the digits on the keypad: in the number, or a word of the name in T9
pub fn dial_matches(st: &State, dial: &str) -> Vec<ContactRow> {
    let digits: String = dial.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return vec![];
    }
    let mut v: Vec<ContactRow> = st
        .store
        .data
        .contacts
        .iter()
        .filter(|c| {
            let num: String = c.number.chars().filter(|d| d.is_ascii_digit()).collect();
            num.contains(&digits) || t9(&c.name).split(' ').any(|w| w.starts_with(&digits))
        })
        .map(contact_row)
        .collect();
    v.sort_by(|a, b| b.favorite.cmp(&a.favorite).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    v
}

pub fn push_phone(ui: &AppWindow, st: &State) {
    let now = Local::now().naive_local();
    let p = ui.global::<Phone>();
    p.set_modem_ok(st.modem_ok);
    p.set_contacts(model(contact_rows(st)));
    let mut calls: Vec<(String, CallRow)> = st
        .store
        .data
        .calls
        .iter()
        .map(|c| {
            let name = name_or_number(st, &c.number);
            (
                day_label(c.ts, now.date()),
                CallRow {
                    initial: crate::controller::initial(&name),
                    name: name.into(),
                    number: c.number.clone().into(),
                    // the day is the group header: the row shows the time
                    when: chrono::DateTime::from_timestamp(c.ts, 0)
                        .map(|d| d.with_timezone(&Local).format("%H:%M").to_string())
                        .unwrap_or_default()
                        .into(),
                    dir: c.dir.clone().into(),
                    day: "".into(),
                    detail: call_detail(&c.dir, c.secs).into(),
                    first: false,
                    last: false,
                    known: st.store.contact_name(&c.number).is_some(),
                },
            )
        })
        .collect();
    group(&mut calls, |(d, _)| d.clone(), |(_, r), day, first, last| {
        r.day = day.into();
        r.first = first;
        r.last = last;
    });
    p.set_recents(model(calls.into_iter().map(|(_, r)| r).collect()));
    let dial = p.get_dial();
    p.set_matches(model(dial_matches(st, &dial)));
}

pub fn push_threads(ui: &AppWindow, st: &State) {
    let now = Local::now().naive_local();
    let m = ui.global::<Msg>();
    m.set_modem_ok(st.modem_ok);
    let q = m.get_query().trim().to_lowercase();
    let digits: String = q.chars().filter(|c| c.is_ascii_digit()).collect();
    let hit = |number: &str| {
        q.is_empty()
            || name_or_number(st, number).to_lowercase().contains(&q)
            || (!digits.is_empty() && number.chars().filter(|c| c.is_ascii_digit()).collect::<String>().contains(&digits))
            || st.store.data.messages.iter().any(|x| crate::store::same_number(&x.number, number) && x.text.to_lowercase().contains(&q))
    };
    m.set_threads(model(
        st.store
            .threads()
            .into_iter()
            .filter(|(number, _, _)| hit(number))
            .map(|(number, last, unread)| {
                let name = name_or_number(st, &number);
                let selected = st.msg_sel.iter().any(|n| crate::store::same_number(n, &number));
                ThreadRow {
                    initial: initial(&name),
                    name: name.into(),
                    number: number.into(),
                    last: (if last.state == "failed" { format!("Not sent: {}", last.text) } else if last.outgoing { format!("You: {}", last.text) } else { last.text }).into(),
                    when: when(last.ts, now).into(),
                    unread: unread as i32,
                    selected,
                }
            })
            .collect(),
    ));
    push_sel(ui, st);
}

/// How many are ticked, and the name when it is one conversation
fn push_sel(ui: &AppWindow, st: &State) {
    let m = ui.global::<Msg>();
    m.set_sel_threads(st.msg_sel.len() as i32);
    m.set_sel_msgs(st.msg_pick.len() as i32);
    m.set_sel_name(match st.msg_sel.as_slice() {
        [one] => name_or_number(st, one).into(),
        _ => "".into(),
    });
}

fn conversation_sorted(st: &State) -> Vec<Message> {
    let mut msgs: Vec<Message> =
        st.store.data.messages.iter().filter(|x| crate::store::same_number(&x.number, &st.open_thread)).cloned().collect();
    msgs.sort_by_key(|x| x.ts);
    msgs
}

pub fn push_conversation(ui: &AppWindow, st: &State) {
    let now = Local::now().naive_local();
    let m = ui.global::<Msg>();
    m.set_open_number(st.open_thread.clone().into());
    m.set_open_name(name_or_number(st, &st.open_thread).into());
    m.set_open_known(st.store.contact_name(&st.open_thread).is_some());
    m.set_open_initial(initial(&name_or_number(st, &st.open_thread)));
    let msgs = conversation_sorted(st);
    let local = |ts: i64| chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local).naive_local());
    let mut prev_day = String::new();
    let n = msgs.len();
    let rows: Vec<Bubble> = msgs
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let day = day_label(x.ts, now.date());
            let sep = if day != prev_day { day.clone() } else { String::new() };
            prev_day = day;
            // consecutive bubbles from the same side within 5 minutes form a group
            let next_same = msgs.get(i + 1).is_some_and(|y| y.outgoing == x.outgoing && y.ts - x.ts < 300 && day_label(y.ts, now.date()) == prev_day);
            let time = local(x.ts).map(|t| format!("{:02}:{:02}", t.hour(), t.minute())).unwrap_or_default();
            let state = match (x.outgoing, x.state.as_str()) {
                (true, "sending") => "Sending\u{2026}",
                (true, "failed") => "Not sent. Tap to try again",
                (true, _) if i + 1 == n => "Sent",
                _ => "",
            };
            Bubble {
                text: x.text.clone().into(),
                when: time.into(),
                out: x.outgoing,
                day: sep.into(),
                state: state.into(),
                failed: x.state == "failed",
                tail: !next_same,
                idx: i as i32,
                selected: st.msg_pick.contains(x),
            }
        })
        .collect();
    m.set_messages(model(rows));
    push_sel(ui, st);
}

pub fn push(ui: &AppWindow, st: &State) {
    push_phone(ui, st);
    push_threads(ui, st);
    push_conversation(ui, st);
    ui.global::<Msg>().set_status(
        (if st.modem_ok || !st.live { "" } else { crate::system::dev_str("The modem on this phone is not active yet. Texts will arrive once it is.") }).into(),
    );
}

fn show_call(ui: &AppWindow, st: &mut State) {
    if st.live && st.call.is_some() && st.fx.video {
        if let Some(player) = st.fx.player.as_mut().filter(|p| p.is_playing()) {
            player.release_video(false);
            ui.global::<Files>().set_playing(false);
        }
    }
    let ringing_now = st.call.as_ref().map(|c| c.incoming && c.answered_at.is_none()).unwrap_or(false);
    let p = ui.global::<Phone>();
    if ringing_now {
        if !p.get_incoming() {
            crate::controller::set_screen_off(ui, st, false);
        }
        crate::controller::start_ring(st);
    } else {
        crate::controller::stop_ring(st);
    }
    // call audio from the moment we dial or answer (the ringback tone of an
    // outgoing call comes from the network, through the same path)
    if st.live && st.call.is_some() && !ringing_now && !st.voice_on {
        st.voice_on = true;
        let speaker = p.get_call_speaker();
        std::thread::spawn(move || crate::voice::start(speaker));
    }
    match &st.call {
        Some(c) => {
            let name = name_or_number(st, &c.number);
            p.set_call_initial(initial(&name));
            p.set_call_name(name.into());
            p.set_call_number(c.number.clone().into());
            let ringing = c.incoming && c.answered_at.is_none();
            p.set_incoming(ringing);
            p.set_in_call(!ringing);
            match c.answered_at {
                Some(t) => {
                    let secs = (now_ts() - t).max(0);
                    p.set_call_time(format!("{:02}:{:02}", secs / 60, secs % 60).into());
                }
                None => p.set_call_time("".into()),
            }
            if !st.modem_ok && st.live {
                p.set_call_state("Modem not available".into());
            } else if c.answered_at.is_none() && !c.incoming {
                p.set_call_state("Calling…".into());
            }
        }
        None => {
            p.set_incoming(false);
            p.set_in_call(false);
        }
    }
}

/// Fine chiamata: registro, eventuale notifica di chiamata persa
fn end_call(ui: &AppWindow, st: &mut State) {
    let Some(c) = st.call.take() else { return };
    if st.voice_on {
        st.voice_on = false;
        std::thread::spawn(crate::voice::stop);
    }
    let p = ui.global::<Phone>();
    p.set_call_pad(false);
    p.set_call_tones("".into());
    if p.get_call_muted() && st.live {
        std::thread::spawn(|| modem::set_mic_mute(false));
    }
    if p.get_call_speaker() && st.live {
        modem::set_speaker(false);
    }
    p.set_call_muted(false);
    p.set_call_speaker(false);
    p.set_call_held(false);
    if !c.number.is_empty() && (st.modem_ok || !st.live) {
        let (dir, secs) = match (c.incoming, c.answered_at) {
            (true, None) => ("missed", 0),
            (true, Some(t)) => ("in", now_ts() - t),
            (false, Some(t)) => ("out", now_ts() - t),
            (false, None) => ("out", 0),
        };
        st.store.log_call(&c.number, c.started_at, dir, secs);
        st.store.save();
        if dir == "missed" {
            st.missed += 1;
            let who = name_or_number(st, &c.number);
            crate::controller::post(ui, st, "phone", "Missed call", &who, crate::feedback::Sound::Notification);
        }
    }
    show_call(ui, st);
    push_phone(ui, st);
}

fn store_incoming(ui: &AppWindow, st: &mut State, list: Vec<modem::Sms>) {
    let mut fresh = 0;
    for sms in list {
        let ts = chrono::DateTime::parse_from_rfc3339(&sms.timestamp).map(|d| d.timestamp()).unwrap_or_else(|_| now_ts());
        let is_open = crate::store::same_number(&sms.number, &st.open_thread);
        let added = st.store.add_message(Message { number: sms.number.clone(), text: sms.text.clone(), ts, outgoing: false, read: is_open, ..Default::default() });
        if added {
            fresh += 1;
            let who = name_or_number(st, &sms.number);
            crate::controller::post(ui, st, "messages", &who, &sms.text, crate::feedback::Sound::Message);
        }
        // Salvato in locale: lo togliamo dalla SIM/modem che ha poco spazio
        modem::delete_sms(&sms.path);
    }
    if fresh > 0 {
        st.store.save();
        push_threads(ui, st);
        push_conversation(ui, st);
        push_notifs(ui, st);
        push_apps(ui, st);
    }
}

/// Demo: chiamata in arrivo finta
pub fn simulate_incoming(ui: &AppWindow, st: &mut State, number: &str) {
    if st.call.is_some() {
        return;
    }
    st.call = Some(CallState { number: number.into(), incoming: true, started_at: now_ts(), ..Default::default() });
    show_call(ui, st);
}

/// Demo: SMS in arrivo finto
pub fn simulate_message(ui: &AppWindow, st: &mut State, number: &str, text: &str) {
    let is_open = crate::store::same_number(number, &st.open_thread);
    st.store.add_message(Message { number: number.into(), text: text.into(), ts: now_ts(), outgoing: false, read: is_open, ..Default::default() });
    let who = name_or_number(st, number);
    push_threads(ui, st);
    push_conversation(ui, st);
    crate::controller::post(ui, st, "messages", &who, text, crate::feedback::Sound::Message);
}

/// Country calling codes for the new-contact picker
const COUNTRIES: &[(&str, &str, &str)] = &[
    ("IT", "Italy", "+39"), ("FR", "France", "+33"), ("DE", "Germany", "+49"), ("ES", "Spain", "+34"),
    ("PT", "Portugal", "+351"), ("GB", "United Kingdom", "+44"), ("IE", "Ireland", "+353"), ("CH", "Switzerland", "+41"),
    ("AT", "Austria", "+43"), ("BE", "Belgium", "+32"), ("NL", "Netherlands", "+31"), ("LU", "Luxembourg", "+352"),
    ("DK", "Denmark", "+45"), ("SE", "Sweden", "+46"), ("NO", "Norway", "+47"), ("FI", "Finland", "+358"),
    ("PL", "Poland", "+48"), ("CZ", "Czechia", "+420"), ("SK", "Slovakia", "+421"), ("HU", "Hungary", "+36"),
    ("RO", "Romania", "+40"), ("BG", "Bulgaria", "+359"), ("GR", "Greece", "+30"), ("HR", "Croatia", "+385"),
    ("SI", "Slovenia", "+386"), ("RS", "Serbia", "+381"), ("AL", "Albania", "+355"), ("MT", "Malta", "+356"),
    ("SM", "San Marino", "+378"), ("VA", "Vatican City", "+39"), ("MC", "Monaco", "+377"), ("UA", "Ukraine", "+380"),
    ("MD", "Moldova", "+373"), ("RU", "Russia", "+7"), ("TR", "Turkey", "+90"), ("TN", "Tunisia", "+216"),
    ("MA", "Morocco", "+212"), ("DZ", "Algeria", "+213"), ("LY", "Libya", "+218"), ("EG", "Egypt", "+20"),
    ("SN", "Senegal", "+221"), ("NG", "Nigeria", "+234"), ("GH", "Ghana", "+233"), ("ZA", "South Africa", "+27"),
    ("US", "United States", "+1"), ("CA", "Canada", "+1"), ("MX", "Mexico", "+52"), ("BR", "Brazil", "+55"),
    ("AR", "Argentina", "+54"), ("CO", "Colombia", "+57"), ("PE", "Peru", "+51"), ("CL", "Chile", "+56"),
    ("CN", "China", "+86"), ("IN", "India", "+91"), ("PK", "Pakistan", "+92"), ("BD", "Bangladesh", "+880"),
    ("LK", "Sri Lanka", "+94"), ("PH", "Philippines", "+63"), ("JP", "Japan", "+81"), ("KR", "South Korea", "+82"),
    ("AU", "Australia", "+61"), ("NZ", "New Zealand", "+64"), ("AE", "United Arab Emirates", "+971"), ("SA", "Saudi Arabia", "+966"),
    ("IL", "Israel", "+972"), ("LB", "Lebanon", "+961"), ("JO", "Jordan", "+962"), ("IR", "Iran", "+98"),
];

fn push_countries(ui: &AppWindow, q: &str) {
    let q = q.trim().to_lowercase();
    let v: Vec<crate::CountryRow> = COUNTRIES
        .iter()
        .filter(|(cc, n, d)| q.is_empty() || n.to_lowercase().contains(&q) || cc.to_lowercase() == q || d.contains(q.trim_start_matches('+')))
        .map(|(cc, n, d)| crate::CountryRow { cc: (*cc).into(), name: (*n).into(), dial: (*d).into() })
        .collect();
    ui.global::<Phone>().set_countries(crate::controller::model(v));
}

pub fn wire(ui: &AppWindow, st: &Shared) {
    let p = ui.global::<Phone>();
    push_countries(ui, "");
    {
        let w = ui.as_weak();
        p.on_country_search(move |q| {
            if let Some(ui) = w.upgrade() {
                push_countries(&ui, &q);
            }
        });
    }
    p.on_add_contact(with!(ui, st, |ui, s, name, number| {
        // The country code goes in front, unless the number already has one
        let n: String = number.chars().filter(|c| !c.is_whitespace()).collect();
        let full = if n.starts_with('+') || n.starts_with("00") { n } else { format!("{}{}", ui.global::<Phone>().get_prefix(), n) };
        s.store.add_contact(name.trim(), &full);
        s.store.save();
        push_phone(&ui, &s);
        push_threads(&ui, &s);
    }));
    p.on_save_contact(with!(ui, st, |ui, s, old, name, number| {
        let n: String = number.chars().filter(|c| !c.is_whitespace()).collect();
        if name.trim().is_empty() || n.is_empty() {
            return;
        }
        // the country code goes in front, unless the number already has one
        let full = if n.starts_with('+') || n.starts_with("00") { n } else { format!("{}{}", ui.global::<Phone>().get_prefix(), n) };
        s.store.save_contact(&old, name.trim(), &full);
        s.store.save();
        push_phone(&ui, &s);
        push_threads(&ui, &s);
    }));
    p.on_remove_contact(with!(ui, st, |ui, s, number| {
        s.store.remove_contact(&number);
        s.store.save();
        push_phone(&ui, &s);
        push_threads(&ui, &s);
    }));
    p.on_toggle_favorite(with!(ui, st, |ui, s, number| {
        s.store.toggle_favorite(&number);
        s.store.save();
        push_phone(&ui, &s);
    }));
    p.on_backspace(with!(ui, st, |ui, s| {
        let p = ui.global::<Phone>();
        let mut d = p.get_dial().to_string();
        d.pop();
        p.set_matches(model(dial_matches(&s, &d)));
        p.set_dial(d.into());
    }));
    p.on_dial_search(with!(ui, st, |ui, s, dial| {
        ui.global::<Phone>().set_matches(model(dial_matches(&s, &dial)));
    }));
    p.on_message(with!(ui, st, |ui, s, number| {
        s.open_thread = number.to_string();
        s.store.conversation(&number);
        push_threads(&ui, &s);
        push_conversation(&ui, &s);
        drop(s);
        let w = ui.window().size().to_logical(ui.window().scale_factor());
        ui.global::<Shell>().invoke_open_app("messages".into(), w.width / 2.0 - 28.0, w.height / 2.0, 56.0);
    }));
    p.on_set_mute(with!(ui, st, |ui, s, on| {
        ui.global::<Phone>().set_call_muted(on);
        if s.live {
            std::thread::spawn(move || modem::set_mic_mute(on));
        }
    }));
    p.on_set_speaker(with!(ui, st, |ui, s, on| {
        ui.global::<Phone>().set_call_speaker(on);
        if s.live {
            modem::set_speaker(on);
        }
    }));
    p.on_set_hold(with!(ui, st, |ui, s, on| {
        let has_path = s.call.as_ref().is_some_and(|c| !c.path.is_empty());
        ui.global::<Phone>().set_call_held(on);
        if s.live && has_path {
            // the active call goes on hold; the same command brings it back
            std::thread::spawn(modem::hold_swap);
        }
    }));
    p.on_call(with!(ui, st, |ui, s, number| {
        if s.call.is_some() || number.trim().is_empty() {
            return;
        }
        s.call = Some(CallState { number: number.to_string(), started_at: now_ts(), ..Default::default() });
        if s.live && s.modem_ok {
            let path = modem::dial(&number).unwrap_or_default();
            if let Some(c) = s.call.as_mut() {
                c.path = path;
            }
        } else if !s.live {
            // Screenshot e test: chiamata simulata subito attiva
            if let Some(c) = s.call.as_mut() {
                c.answered_at = Some(now_ts() - 83);
            }
        }
        ui.global::<Phone>().set_dial("".into());
        show_call(&ui, &mut s);
    }));
    p.on_answer(with!(ui, st, |ui, s| {
        let live = s.live;
        if let Some(c) = s.call.as_mut() {
            if live {
                modem::accept(&c.path);
            }
            c.answered_at = Some(now_ts());
        }
        show_call(&ui, &mut s);
    }));
    p.on_tone(with!(ui, st, |_ui, s, t| {
        if let Some(c) = &s.call {
            if s.live && !c.path.is_empty() {
                let (path, t) = (c.path.clone(), t.to_string());
                std::thread::spawn(move || {
                    modem::dtmf(&path, &t);
                });
            }
        }
    }));
    p.on_hangup(with!(ui, st, |ui, s| {
        if let Some(c) = &s.call {
            if s.live && !c.path.is_empty() {
                modem::hangup(&c.path);
            }
        }
        end_call(&ui, &mut s);
    }));

    let m = ui.global::<Msg>();
    m.on_pick_search(with!(ui, st, |ui, s, q| {
        let q = q.trim().to_lowercase();
        let digits: String = q.chars().filter(|c| c.is_ascii_digit()).collect();
        let mut v: Vec<ContactRow> = s
            .store
            .data
            .contacts
            .iter()
            .filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || (!digits.is_empty() && c.number.chars().filter(|d| d.is_ascii_digit()).collect::<String>().contains(&digits)))
            .map(contact_row)
            .collect();
        v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        ui.global::<Msg>().set_picks(model(v));
    }));
    m.on_open_thread(with!(ui, st, |ui, s, number| {
        s.open_thread = number.to_string();
        s.msg_sel.clear();
        s.msg_pick.clear();
        s.store.conversation(&number);
        s.store.save();
        push_threads(&ui, &s);
        push_conversation(&ui, &s);
        push_apps(&ui, &s);
    }));
    m.on_close_thread(with!(ui, st, |ui, s| {
        s.open_thread.clear();
        s.msg_pick.clear();
        push_conversation(&ui, &s);
    }));
    m.on_send(with!(ui, st, |ui, s, number, text| {
        let (number, text) = (number.trim().to_string(), text.trim().to_string());
        if number.is_empty() || text.is_empty() {
            return;
        }
        if s.live && !s.modem_ok {
            ui.global::<Msg>().set_status(crate::i18n::tr("Modem not available, message not sent").into());
            return;
        }
        let ts = now_ts();
        // shown at once as "Sending", then sent or failed
        let state = if s.live { "sending".to_string() } else { String::new() };
        s.store.add_message(Message { number: number.clone(), text: text.clone(), ts, outgoing: true, read: true, state });
        s.store.save();
        if s.live {
            let weak = ui.as_weak();
            let (n2, t2) = (number.clone(), text.clone());
            std::thread::spawn(move || {
                let ok = modem::send_sms(&n2, &t2);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let Some(st2) = crate::controller::shared() else { return };
                    let mut s = st2.borrow_mut();
                    if let Some(m) = s.store.data.messages.iter_mut().find(|m| m.outgoing && m.ts == ts && m.text == t2 && crate::store::same_number(&m.number, &n2)) {
                        m.state = if ok { String::new() } else { "failed".into() };
                    }
                    s.store.save();
                    if !ok {
                        ui.global::<Msg>().set_status(crate::i18n::tr("Sending failed").into());
                    }
                    push_threads(&ui, &s);
                    push_conversation(&ui, &s);
                });
            });
        }
        s.open_thread = number;
        push_threads(&ui, &s);
        push_conversation(&ui, &s);
    }));
    m.on_retry(with!(ui, st, |ui, s, idx| {
        // the failed bubble goes again: removed, then sent like a new one
        let msgs = conversation_sorted(&s);
        let Some(old) = msgs.get(idx.max(0) as usize).cloned() else { return };
        if old.state != "failed" {
            return;
        }
        s.store.data.messages.retain(|m| m != &old);
        drop(s);
        ui.global::<Msg>().invoke_send(old.number.into(), old.text.into());
    }));
    m.on_search(with!(ui, st, |ui, s, q| {
        ui.global::<Msg>().set_query(q);
        push_threads(&ui, &s);
    }));
    m.on_delete_thread(with!(ui, st, |ui, s, number| {
        s.store.remove_thread(&number);
        s.store.save();
        if crate::store::same_number(&s.open_thread, &number) {
            s.open_thread.clear();
        }
        s.msg_sel.retain(|n| !crate::store::same_number(n, &number));
        push_threads(&ui, &s);
        push_conversation(&ui, &s);
        push_apps(&ui, &s);
    }));
    // Multi-select, the same way as in Files
    m.on_select_thread(with!(ui, st, |ui, s, number| {
        if let Some(k) = s.msg_sel.iter().position(|n| crate::store::same_number(n, &number)) {
            s.msg_sel.remove(k);
        } else {
            s.msg_sel.push(number.to_string());
        }
        push_threads(&ui, &s);
    }));
    m.on_select_msg(with!(ui, st, |ui, s, idx| {
        let Some(x) = conversation_sorted(&s).get(idx.max(0) as usize).cloned() else { return };
        if let Some(k) = s.msg_pick.iter().position(|m| *m == x) {
            s.msg_pick.remove(k);
        } else {
            s.msg_pick.push(x);
        }
        push_conversation(&ui, &s);
    }));
    m.on_select_all(with!(ui, st, |ui, s| {
        if s.open_thread.is_empty() {
            // the conversations on screen (search results when searching)
            s.msg_sel = ui.global::<Msg>().get_threads().iter().map(|t: ThreadRow| t.number.to_string()).collect();
            push_threads(&ui, &s);
        } else {
            s.msg_pick = conversation_sorted(&s);
            push_conversation(&ui, &s);
        }
    }));
    m.on_clear_selection(with!(ui, st, |ui, s| {
        s.msg_sel.clear();
        s.msg_pick.clear();
        push_threads(&ui, &s);
        push_conversation(&ui, &s);
    }));
    m.on_mark_selected(with!(ui, st, |ui, s, read| {
        for n in std::mem::take(&mut s.msg_sel) {
            s.store.set_thread_read(&n, read);
        }
        s.store.save();
        push_threads(&ui, &s);
        push_apps(&ui, &s);
    }));
    m.on_delete_selected(with!(ui, st, |ui, s| {
        if s.open_thread.is_empty() {
            for n in std::mem::take(&mut s.msg_sel) {
                s.store.remove_thread(&n);
            }
        } else {
            let gone = std::mem::take(&mut s.msg_pick);
            s.store.remove_messages(&gone);
        }
        s.store.save();
        push_threads(&ui, &s);
        push_conversation(&ui, &s);
        push_apps(&ui, &s);
    }));
    m.on_copy_selected(with!(ui, st, |ui, s| {
        // in the order they were written, one per line
        let text = conversation_sorted(&s).into_iter().filter(|x| s.msg_pick.contains(x)).map(|x| x.text).collect::<Vec<_>>().join("\n");
        let n = s.msg_pick.len();
        s.msg_pick.clear();
        crate::controller::clip_copied(&text);
        push_conversation(&ui, &s);
        let msg = if n == 1 { crate::i18n::tr("Message copied") } else { crate::i18n::tr("Messages copied") };
        crate::controller::toast(&ui, &msg);
    }));
}

thread_local! {
    static SIM_SKIPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SIM_PATH: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// SIM PIN screen: the code goes to ModemManager off the UI thread
pub fn wire_sim(ui: &AppWindow) {
    let g = ui.global::<crate::SimG>();
    fn answer(ok: bool) {
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = crate::controller::ui_handle() else { return };
            let g = ui.global::<crate::SimG>();
            g.set_busy(false);
            if ok {
                g.set_shown(false);
                crate::controller::toast(&ui, "SIM unlocked");
            } else {
                g.set_wrong(true);
                g.set_retries((g.get_retries() - 1).max(0));
            }
        });
    }
    g.on_submit(|pin| {
        let Some(ui) = crate::controller::ui_handle() else { return };
        ui.global::<crate::SimG>().set_busy(true);
        let sim = SIM_PATH.with(|p| p.borrow().clone());
        let pin = pin.to_string();
        std::thread::spawn(move || answer(modem::unlock_pin(&sim, &pin)));
    });
    g.on_submit_puk(|puk, pin| {
        let Some(ui) = crate::controller::ui_handle() else { return };
        ui.global::<crate::SimG>().set_busy(true);
        let sim = SIM_PATH.with(|p| p.borrow().clone());
        let (puk, pin) = (puk.to_string(), pin.to_string());
        std::thread::spawn(move || answer(modem::unlock_puk(&sim, &puk, &pin)));
    });
    g.on_skip(|| {
        SIM_SKIPPED.with(|k| k.set(true));
        if let Some(ui) = crate::controller::ui_handle() {
            ui.global::<crate::SimG>().set_shown(false);
        }
    });
}

/// Polling del modem: stato ogni 5 s, chiamate ogni secondo, SMS ogni 15 s
pub fn timers(ui: &AppWindow, st: &Shared) -> Vec<slint::Timer> {
    if !st.borrow().live {
        return vec![];
    }
    let status = slint::Timer::default();
    status.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(5),
        with!(ui, st, |ui, s| {
            // Read on the background thread (mmcli is slow), never here
            let Some(ms) = crate::controller::hw_snapshot().and_then(|h| h.modem) else { return };
            let ok = ms.present;
            let p = ui.global::<Phone>();
            p.set_modem_label((if ok { ms.operator.clone() } else { "Modem not available".to_string() }).into());
            let set = ui.global::<Settings>();
            set.set_modem_operator(ms.operator.into());
            set.set_modem_signal(if ok { format!("{}%", ms.signal) } else { "--".into() }.into());
            set.set_modem_state(ms.state.into());
            // SIM PIN or PUK: its screen comes first, once per start unless
            // a code was wrong (then it stays until the SIM is open or skipped)
            let g = ui.global::<crate::SimG>();
            let locked = ms.lock == "sim-pin" || ms.lock == "sim-puk";
            if locked && !SIM_SKIPPED.with(|k| k.get()) {
                g.set_puk(ms.lock == "sim-puk");
                g.set_retries(ms.retries);
                SIM_PATH.with(|p| *p.borrow_mut() = ms.sim.clone());
                if !g.get_shown() {
                    g.set_shown(true);
                }
            } else if !locked && g.get_shown() && !g.get_busy() {
                g.set_shown(false);
            }
            if ok != s.modem_ok {
                s.modem_ok = ok;
                push(&ui, &s);
            }
        }),
    );
    let calls = slint::Timer::default();
    calls.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(1),
        with!(ui, st, |ui, s| {
            if !s.modem_ok {
                return;
            }
            let list = modem::calls();
            let active = list.into_iter().find(|c| c.state != "terminated" && c.state != "unknown");
            match (s.call.is_some(), active) {
                (false, Some(c)) if c.incoming && c.state == "ringing-in" => {
                    s.call = Some(CallState { path: c.path, number: c.number, incoming: true, answered_at: None, started_at: now_ts() });
                }
                (true, Some(c)) => {
                    if let Some(cs) = s.call.as_mut() {
                        if cs.path.is_empty() {
                            cs.path = c.path.clone();
                        }
                        if c.state == "active" && cs.answered_at.is_none() {
                            cs.answered_at = Some(now_ts());
                        }
                    }
                }
                (true, None) => {
                    end_call(&ui, &mut s);
                    return;
                }
                _ => return,
            }
            show_call(&ui, &mut s);
        }),
    );
    let sms = slint::Timer::default();
    sms.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(15),
        with!(ui, st, |ui, s| {
            if s.modem_ok {
                let list = modem::received_sms();
                store_incoming(&ui, &mut s, list);
            }
        }),
    );
    vec![status, calls, sms]
}
