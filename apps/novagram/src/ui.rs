//! Novagram's interface code, the same for the program of its own
//! (apps/novagram) and for the app inside the shell: each crate includes
//! this file and says which window type holds the Nova global (`Win`).
use std::cell::RefCell;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tokio::sync::mpsc::UnboundedSender;

use super::tg::{self, ChatRow, Cmd, Ev, MsgRow};
use super::Win;
use crate::{Nova, NovaChat, NovaMsg, NovaRow};

thread_local! {
    static VIEW: Rc<RefCell<View>> = Rc::new(RefCell::new(View::default()));
    static TX: RefCell<Option<UnboundedSender<Cmd>>> = const { RefCell::new(None) };
    static REC_TICK: slint::Timer = slint::Timer::default();
    static PLAY_TICK: slint::Timer = slint::Timer::default();
    static TOAST: slint::Timer = slint::Timer::default();
    static CALL_TICK: slint::Timer = slint::Timer::default();
    static CALL_CHAT: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

fn view() -> Rc<RefCell<View>> {
    VIEW.with(|v| v.clone())
}

fn send(c: Cmd) {
    TX.with(|t| {
        if let Some(t) = t.borrow().as_ref() {
            let _ = t.send(c);
        }
    });
}

#[derive(Default)]
struct View {
    chats: Vec<ChatRow>,
    open: i64,
    msgs: Vec<MsgRow>,
    photos: std::collections::HashMap<i32, slint::Image>,
    /// messages chosen with a long press
    sel: std::collections::BTreeSet<i32>,
    /// the message being answered
    reply: i32,
    /// contacts and people found by @name
    people: Vec<ChatRow>,
    /// the voice message playing (and whether it is paused)
    playing: Option<(i32, bool)>,
    progress: f32,
    rec_started: Option<std::time::Instant>,
    /// files shared from another app, waiting for a chat
    share_files: Vec<String>,
}

fn initial(s: &str) -> String {
    s.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into())
}

fn hue(id: i64) -> i32 {
    (id.unsigned_abs() % 6) as i32
}

fn hue_of(name: &str) -> i32 {
    (name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 6) as i32
}

fn chat_item(c: &ChatRow) -> NovaChat {
    NovaChat {
        id: c.id.to_string().into(),
        name: c.name.clone().into(),
        last: c.last.clone().into(),
        time: c.time.clone().into(),
        unread: c.unread,
        kind: c.kind,
        pinned: c.pinned,
        muted: c.muted,
        out: c.out,
        initial: initial(&c.name).into(),
        hue: hue(c.id),
    }
}

fn push_chats(ui: &Win, v: &View) {
    let app = ui.global::<Nova>();
    let f = app.get_filter().to_lowercase();
    // the three tabs of the Android app: people (with bots and Saved
    // Messages), groups, channels. A search looks in all of them
    let tab_of = |c: &ChatRow| match c.kind {
        1 => 1,
        2 => 2,
        _ => 0,
    };
    let tab = app.get_tab();
    let rows: Vec<NovaChat> = v.chats.iter().filter(|c| if f.is_empty() { tab_of(c) == tab } else { c.name.to_lowercase().contains(&f) }).map(chat_item).collect();
    let mut unread = [0i32; 3];
    for c in v.chats.iter().filter(|c| !c.muted && c.unread > 0) {
        unread[tab_of(c) as usize] += 1;
    }
    app.set_tab_unread(ModelRc::new(VecModel::from(unread.to_vec())));
    app.set_chats(ModelRc::new(VecModel::from(rows)));
}

/// The rows of the open chat: the day line only on the first message of a
/// day, the sender's name only on the first of a run
fn msg_items(v: &View) -> Vec<NovaMsg> {
    let mut out = Vec::with_capacity(v.msgs.len());
    let (mut day, mut who) = (String::new(), String::new());
    for m in &v.msgs {
        let new_day = m.day != day;
        if new_day {
            day = m.day.clone();
            who.clear();
        }
        let sender = if m.sender != who { m.sender.clone() } else { String::new() };
        who = if m.service { String::new() } else { m.sender.clone() };
        let photo = v.photos.get(&m.id).cloned();
        let (reply_who, reply_text) = quote(v, m.reply);
        let rows: Vec<NovaRow> = if m.keys == 1 { m.buttons.iter().map(|r| NovaRow { items: ModelRc::new(VecModel::from(r.iter().map(|b| slint::SharedString::from(b.as_str())).collect::<Vec<_>>())) }).collect() } else { Vec::new() };
        let playing = v.playing.is_some_and(|(id, paused)| id == m.id && !paused);
        out.push(NovaMsg {
            reply_who: reply_who.into(),
            reply_text: reply_text.into(),
            fwd: m.fwd.clone().into(),
            file: m.file,
            rows: ModelRc::new(VecModel::from(rows)),
            voice: m.voice,
            secs: m.secs,
            wave: ModelRc::new(VecModel::from(m.wave.iter().map(|x| *x as i32).collect::<Vec<_>>())),
            playing,
            progress: if v.playing.is_some_and(|(id, _)| id == m.id) { v.progress } else { 0.0 },
            sel: v.sel.contains(&m.id),
            id: m.id,
            out: m.out,
            text: m.text.clone().into(),
            time: m.time.clone().into(),
            day: if new_day { m.day.clone().into() } else { "".into() },
            hue: hue_of(&m.sender),
            sender: sender.into(),
            media: m.media.clone().into(),
            has_photo: photo.is_some(),
            photo: photo.unwrap_or_default(),
            edited: m.edited,
            service: m.service,
        });
    }
    out
}

/// Who wrote the message being answered, and its first line
fn quote(v: &View, id: i32) -> (String, String) {
    if id <= 0 {
        return (String::new(), String::new());
    }
    match v.msgs.iter().find(|m| m.id == id) {
        Some(m) => {
            let who = if m.out { tg::tr("You") } else if !m.sender.is_empty() { m.sender.clone() } else { v.chats.iter().find(|c| c.id == v.open).map(|c| c.name.clone()).unwrap_or_default() };
            let what = if m.text.is_empty() { m.media.clone() } else { m.text.split_whitespace().collect::<Vec<_>>().join(" ") };
            (who, what)
        }
        None => (tg::tr("Reply"), tg::tr("An earlier message")),
    }
}

fn rows_model(b: &[Vec<String>]) -> ModelRc<NovaRow> {
    let rows: Vec<NovaRow> = b.iter().map(|r| NovaRow { items: ModelRc::new(VecModel::from(r.iter().map(|x| slint::SharedString::from(x.as_str())).collect::<Vec<_>>())) }).collect();
    ModelRc::new(VecModel::from(rows))
}

fn push_msgs(ui: &Win, v: &View, to_bottom: bool) {
    let app = ui.global::<Nova>();
    app.set_msgs(ModelRc::new(VecModel::from(msg_items(v))));
    // a bot's keyboard: the newest one it sent, until it takes it away
    match v.msgs.iter().rev().find(|m| !m.out && (m.keys == 2 || m.keys == 3)) {
        Some(m) if m.keys == 2 => {
            if app.get_keyboard_msg() != m.id {
                app.set_show_keys(true);
            }
            app.set_keyboard(rows_model(&m.buttons));
            app.set_keyboard_msg(m.id);
        }
        _ => {
            app.set_keyboard(ModelRc::default());
            app.set_keyboard_msg(0);
        }
    }
    if to_bottom {
        // after the list has laid the new rows out
        let w = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(30), move || {
            if let Some(ui) = w.upgrade() {
                let app = ui.global::<Nova>();
                app.set_bottom_gen(app.get_bottom_gen() + 1);
            }
        });
    }
}


fn toast(ui: &Win, text: &str) {
    let app = ui.global::<Nova>();
    app.set_toast(text.into());
    let w = ui.as_weak();
    let t = text.to_string();
    TOAST.with(|tm| {
        tm.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2600), move || {
            if let Some(ui) = w.upgrade() {
                let app = ui.global::<Nova>();
                if app.get_toast() == t.as_str() {
                    app.set_toast("".into());
                }
            }
        })
    });
}

fn copy_text(text: &str) {
    let _ = std::process::Command::new("wl-copy").arg(text).spawn();
}

/// Only the rows whose tick changed are touched: the list keeps its place
fn push_sel(ui: &Win, v: &View) {
    let app = ui.global::<Nova>();
    let model = app.get_msgs();
    for i in 0..model.row_count() {
        if let Some(mut r) = model.row_data(i) {
            let on = v.sel.contains(&r.id);
            if r.sel != on {
                r.sel = on;
                model.set_row_data(i, r);
            }
        }
    }
    app.set_sel_count(v.sel.len() as i32);
    app.set_sel_mine(v.msgs.iter().filter(|m| v.sel.contains(&m.id)).all(|m| m.out));
}

fn clear_sel(ui: &Win) {
    let vw = view();
    let mut v = vw.borrow_mut();
    v.sel.clear();
    ui.global::<Nova>().set_selecting(false);
    push_sel(ui, &v);
}

fn set_reply(ui: &Win, id: i32) {
    let vw = view();
    let mut v = vw.borrow_mut();
    let (who, what) = quote(&v, id);
    v.reply = id;
    let app = ui.global::<Nova>();
    app.set_reply_who(who.into());
    app.set_reply_text(what.into());
    app.set_reply_id(id);
}

/// Every chat, for choosing where to share or forward
fn push_all(ui: &Win, v: &View) {
    let app = ui.global::<Nova>();
    let f = app.get_pick_filter().to_lowercase();
    let rows: Vec<NovaChat> = v.chats.iter().filter(|c| c.kind != 2 || c.out).filter(|c| f.is_empty() || c.name.to_lowercase().contains(&f)).map(chat_item).collect();
    app.set_all_chats(ModelRc::new(VecModel::from(rows)));
}

fn push_people(ui: &Win, v: &View) {
    let app = ui.global::<Nova>();
    let f = app.get_people_filter().to_lowercase();
    let f = f.trim_start_matches('@');
    let rows: Vec<NovaChat> = v.people.iter().filter(|c| f.is_empty() || c.name.to_lowercase().contains(f) || c.last.to_lowercase().contains(f)).map(chat_item).collect();
    app.set_contacts(ModelRc::new(VecModel::from(rows)));
}

/// The play button and the bars of the voice message that is playing
fn set_playing(ui: &Win, v: &View) {
    let model = ui.global::<Nova>().get_msgs();
    for i in 0..model.row_count() {
        if let Some(mut r) = model.row_data(i) {
            if !r.voice {
                continue;
            }
            let (on, prog) = match v.playing {
                Some((id, paused)) if id == r.id => (!paused, v.progress),
                _ => (false, 0.0),
            };
            if r.playing != on || (r.progress - prog).abs() > 0.001 {
                r.playing = on;
                r.progress = prog;
                model.set_row_data(i, r);
            }
        }
    }
}

/// A chat on screen (from the list, from a contact, from sharing)
fn open_chat(ui: &Win, id: i64) {
    let app = ui.global::<Nova>();
    let vw = view();
    let mut v = vw.borrow_mut();
    let Some(c) = v.chats.iter().find(|c| c.id == id).cloned() else { return };
    if v.playing.take().is_some() {
        if let Some(h) = HOST.get() {
            (h.stop)();
        }
    }
    v.open = id;
    v.msgs.clear();
    v.photos.clear();
    v.sel.clear();
    v.reply = 0;
    app.set_selecting(false);
    app.set_reply_id(0);
    app.set_draft("".into());
    app.set_keyboard(ModelRc::default());
    app.set_keyboard_msg(0);
    app.set_chat_name(c.name.clone().into());
    app.set_chat_sub("".into());
    app.set_chat_initial(initial(&c.name).into());
    app.set_chat_hue(hue(id));
    app.set_chat_kind(c.kind);
    app.set_more(false);
    app.set_loading(true);
    // a channel is for reading
    app.set_can_write(c.kind != 2);
    app.set_msgs(ModelRc::default());
    app.set_chatting(true);
    send(Cmd::Open(id));
}

/// Another app shares text (or files) into Novagram: a chat is chosen, the
/// text waits in its box, the files go
pub fn share(ui: &Win, text: &str, files: Vec<String>, notify: fn(&Win, &str, &str)) {
    start(ui, notify);
    let app = ui.global::<Nova>();
    let what = if files.is_empty() { text.to_string() } else if files.len() == 1 { tg_name(&files[0]) } else { tg::trf("%1 files", &[&files.len().to_string()]) };
    view().borrow_mut().share_files = files;
    app.set_share_what(what.into());
    app.set_pick_filter("".into());
    app.set_picking(1);
    push_all(ui, &view().borrow());
}

fn tg_name(p: &str) -> String {
    std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn on_event(ui: &Win, view: &Rc<RefCell<View>>, e: Ev, notify: fn(&Win, &str, &str)) {
    let app = ui.global::<Nova>();
    let mut v = view.borrow_mut();
    match e {
        Ev::Auth(step, info) => {
            app.set_auth(step);
            app.set_auth_info(info.into());
            app.set_error("".into());
            if step != 4 {
                app.set_chatting(false);
                app.set_chats_loaded(false);
                *v = View::default();
                push_chats(ui, &v);
            }
        }
        Ev::Busy(b) => app.set_busy(b),
        Ev::Error(t) => {
            app.set_loading(false);
            app.set_error(t.clone().into());
            // in the chats it goes away by itself; while signing in it stays
            if app.get_auth() == 4 {
                let w = ui.as_weak();
                slint::Timer::single_shot(std::time::Duration::from_secs(6), move || {
                    if let Some(ui) = w.upgrade() {
                        let app = ui.global::<Nova>();
                        if app.get_error() == t.as_str() {
                            app.set_error("".into());
                        }
                    }
                });
            }
        }
        Ev::Me(n) => {
            app.set_me_initial(initial(&n).into());
            app.set_me(n.into());
        }
        Ev::Chats(rows) => {
            v.chats = rows;
            app.set_chats_loaded(true);
            push_chats(ui, &v);
            if app.get_picking() > 0 {
                push_all(ui, &v);
            }
        }
        Ev::Messages(id, name, sub, rows, more, older) => {
            if id != v.open {
                return;
            }
            app.set_loading(false);
            app.set_more(more);
            if older {
                let have: std::collections::HashSet<i32> = v.msgs.iter().map(|m| m.id).collect();
                let mut all: Vec<MsgRow> = rows.into_iter().filter(|m| !have.contains(&m.id)).collect();
                all.append(&mut v.msgs);
                v.msgs = all;
                push_msgs(ui, &v, false);
            } else {
                app.set_chat_name(name.into());
                app.set_chat_sub(sub.into());
                v.msgs = rows;
                push_msgs(ui, &v, true);
            }
        }
        Ev::Message(id, row) => {
            if id != v.open {
                return;
            }
            match v.msgs.iter_mut().find(|m| m.id == row.id) {
                Some(m) => {
                    *m = row;
                    push_msgs(ui, &v, false);
                }
                None => {
                    v.msgs.push(row);
                    v.msgs.sort_by_key(|m| m.id);
                    push_msgs(ui, &v, true);
                }
            }
        }
        Ev::Deleted(id, ids) => {
            if id != v.open {
                return;
            }
            let n = v.msgs.len();
            v.msgs.retain(|m| !ids.contains(&m.id));
            if v.msgs.len() != n {
                push_msgs(ui, &v, false);
            }
        }
        Ev::Photo(id, mid, path) => {
            if id != v.open {
                return;
            }
            if let Ok(img) = slint::Image::load_from_path(std::path::Path::new(&path)) {
                v.photos.insert(mid, img.clone());
                // only that row changes: the list keeps its place
                let model = app.get_msgs();
                if let Some(i) = (0..model.row_count()).find(|i| model.row_data(*i).is_some_and(|r| r.id == mid)) {
                    if let Some(mut r) = model.row_data(i) {
                        r.photo = img;
                        r.has_photo = true;
                        model.set_row_data(i, r);
                    }
                }
            }
        }
        Ev::Notify(title, text) => notify(ui, &title, &text),
        Ev::Sent => {
            v.reply = 0;
            app.set_reply_id(0);
        }
        Ev::Toast(t) => {
            drop(v);
            toast(ui, &t);
        }
        Ev::Alert(t) => app.set_alert(t.into()),
        Ev::Url(u) => {
            if let Some(h) = HOST.get() {
                (h.open_url)(ui, &u);
            }
        }
        Ev::Copy(t) => copy_text(&t),
        Ev::Status(t) => app.set_status(t.into()),
        Ev::Contacts(rows) => {
            app.set_contacts_loaded(true);
            // an @name found: on top, and the search shows it
            if rows.len() == 1 && !v.people.iter().any(|p| p.id == rows[0].id) && rows[0].last.starts_with('@') && app.get_people_filter() != "" {
                v.people.insert(0, rows[0].clone());
                app.set_people_filter(rows[0].last.trim_start_matches('@').into());
            } else if rows.len() == 1 {
                if !v.people.iter().any(|p| p.id == rows[0].id) {
                    v.people.insert(0, rows[0].clone());
                }
            } else {
                v.people = rows;
            }
            push_people(ui, &v);
        }
        Ev::Opened(id) => {
            drop(v);
            app.set_new_chat(false);
            open_chat(ui, id);
        }
        Ev::Saved(path) => {
            drop(v);
            toast(ui, &tg::trf("Saved in Downloads: %1", &[&tg_name(&path)]));
        }
        Ev::Call(c) => {
            drop(v);
            let first = !app.get_call_on();
            CALL_CHAT.with(|x| x.set(c.chat));
            app.set_call_who(c.who.clone().into());
            app.set_call_initial(initial(&c.who).into());
            app.set_call_hue(hue(c.chat));
            app.set_call_incoming(c.incoming);
            app.set_call_state(c.state);
            app.set_call_muted(c.muted);
            app.set_call_on(true);
            if let Some(h) = HOST.get() {
                // ringing here: the phone rings until answered or declined
                (h.ring)(c.incoming && c.state == 0);
                if first && c.incoming {
                    (h.wake)(ui);
                }
            }
            if c.state == 4 && c.started > 0 {
                let w = ui.as_weak();
                let started = c.started;
                let tick = move || {
                    if let Some(ui) = w.upgrade() {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                        let s = (now - started).max(0);
                        ui.global::<Nova>().set_call_time(format!("{}:{:02}", s / 60, s % 60).into());
                    }
                };
                tick();
                CALL_TICK.with(|t| t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(1), tick));
            }
        }
        Ev::CallEnd(_, why) => {
            drop(v);
            CALL_TICK.with(|t| t.stop());
            if let Some(h) = HOST.get() {
                (h.ring)(false);
                (h.speaker)(false);
            }
            app.set_call_state(6);
            app.set_call_end(why.into());
            app.set_call_speaker(false);
            let w = ui.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(1800), move || {
                if let Some(ui) = w.upgrade() {
                    let app = ui.global::<Nova>();
                    if app.get_call_state() == 6 {
                        app.set_call_on(false);
                    }
                }
            });
        }
        Ev::Ready(mid, path) => {
            let Some(h) = HOST.get() else { return };
            if v.msgs.iter().all(|m| m.id != mid) {
                return;
            }
            if !(h.play)(&path) {
                drop(v);
                toast(ui, &tg::tr("Could not play it"));
                return;
            }
            v.playing = Some((mid, false));
            v.progress = 0.0;
            set_playing(ui, &v);
            let w = ui.as_weak();
            PLAY_TICK.with(|t| {
                t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(100), move || {
                    let Some(ui) = w.upgrade() else { return };
                    let vw = VIEW.with(|v| v.clone());
                    let mut v = vw.borrow_mut();
                    if v.playing.is_none() {
                        PLAY_TICK.with(|t| t.stop());
                        return;
                    }
                    let (pos, len, going) = (h.play_pos)();
                    if !going {
                        v.playing = None;
                        v.progress = 0.0;
                        set_playing(&ui, &v);
                        PLAY_TICK.with(|t| t.stop());
                        return;
                    }
                    v.progress = if len > 0.0 { (pos / len).clamp(0.0, 1.0) as f32 } else { 0.0 };
                    set_playing(&ui, &v);
                })
            });
        }
    }
}

/// Sample chats for the Store pictures and the layout checks: NOVA_DEMO=1
pub fn demo(ui: &Win) {
    let view = &view();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let c = |id: i64, name: &str, last: &str, ago: i64, unread: i32, kind: i32, pinned: bool, out: bool| ChatRow {
        id,
        name: name.into(),
        last: last.into(),
        time: tg::short_when(now - ago),
        unread,
        kind,
        pinned,
        muted: kind == 2,
        out,
        date: now - ago,
    };
    let chats = vec![
        c(1, "Saved Messages", "Photo, cover idea for the 735", 300, 0, 4, true, true),
        c(2, "Cheip OS", "Marco: aarch64 build is green on my Poco", 420, 12, 1, true, false),
        c(3, "Ghofran", "Porto io il pane, tu pensa al dolce", 3600, 2, 0, false, false),
        c(4, "Fred", "The pins look right now, thanks", 3 * 3600, 0, 0, false, true),
        c(5, "postmarketOS", "v25.12 is out with new device ports", 26 * 3600, 48, 2, false, false),
        c(6, "Second Dream", "Voice message", 2 * 86400, 0, 1, false, false),
        c(7, "BotFather", "Done! Congratulations on your new bot.", 5 * 86400, 0, 3, false, false),
        c(8, "Antonio", "File: preventivo.pdf", 9 * 86400, 0, 0, false, false),
    ];
    let m = |id: i32, out: bool, text: &str, ago: i64, sender: &str, media: &str| MsgRow {
        id,
        out,
        text: text.into(),
        time: tg::clock(now - ago),
        day: tg::day_label(now - ago),
        sender: sender.into(),
        media: media.into(),
        photo: String::new(),
        edited: id == 4,
        service: false,
        date: now - ago,
        ..Default::default()
    };
    let mut msgs = vec![
        m(1, false, "Has anyone tried 0.6.35 on the Poco F1?", 90000, "Marco", ""),
        m(2, false, "Booting fine here. Wi-Fi and touch work, audio not yet", 89000, "Lena", ""),
        m(3, true, "Nice. The release has one package per device now, so your kernel fixes ship with the same update as everyone's shell", 88000, "", ""),
        m(4, false, "aarch64 build is green on my Poco", 1200, "Marco", ""),
        m(5, false, "", 900, "Marco", "File: dmesg.txt"),
        m(6, true, "Grazie! I'll look at it tonight", 420, "", ""),
    ];
    // a voice message, an answer, a file to save, a bot's buttons
    msgs.push(MsgRow { voice: true, secs: 14, wave: tg::unpack_wave(&tg::pack_wave(&[3, 8, 14, 20, 26, 31, 22, 12, 18, 27, 30, 24, 15, 9, 16, 23, 28, 19, 11, 6, 13, 21, 25, 17, 10, 7, 12, 9, 5, 3])), media: "Voice message".into(), ..m(7, false, "", 300, "Lena", "") });
    msgs.push(MsgRow { reply: 7, ..m(8, true, "Sounds good, the modem patch goes in 0.6.35", 240, "", "") });
    msgs.push(MsgRow { file: true, ..m(9, false, "", 200, "Marco", "File: lumia-735-modem.log") });
    msgs.push(MsgRow { keys: 1, buttons: vec![vec!["Changelog".into(), "Download".into()], vec!["Open the site".into()]], ..m(10, false, "Cheip OS 0.6.35 is ready for testing.", 120, "Cheip Bot", "") });
    msgs.insert(3, MsgRow { id: 30, service: true, text: "Lena pinned a message".into(), day: tg::day_label(now - 87000), date: now - 87000, ..Default::default() });
    let app = ui.global::<Nova>();
    app.set_auth(if std::env::var("NOVA_DEMO").as_deref() == Ok("login") { 1 } else { 4 });
    app.set_me("Eugenio".into());
    app.set_me_initial("E".into());
    app.set_chats_loaded(true);
    let mut v = view.borrow_mut();
    v.chats = chats;
    push_chats(ui, &v);
    let msgs_demo = msgs.clone();
    if std::env::var("NOVA_DEMO").as_deref() == Ok("chat") || ui.window().size().width >= 1400 {
        v.open = 2;
        v.msgs = msgs;
        app.set_chat_name("Cheip OS".into());
        app.set_chat_sub("Group".into());
        app.set_chat_initial("C".into());
        app.set_chat_hue(hue(2));
        app.set_chat_kind(1);
        app.set_more(true);
        app.set_chatting(true);
        app.set_can_attach(true);
        app.set_can_record(true);
        push_msgs(ui, &v, true);
    }
    // the other states, for the pictures: NOVA_DEMO=select, rec, new, pick
    let mode = std::env::var("NOVA_DEMO").unwrap_or_default();
    if mode == "select" || mode == "rec" || mode == "new" || mode == "pick" {
        v.open = 2;
        v.msgs = msgs_demo.clone();
        app.set_chat_name("Cheip OS".into());
        app.set_chat_sub("Group".into());
        app.set_chat_initial("C".into());
        app.set_chat_hue(hue(2));
        app.set_chat_kind(1);
        app.set_chatting(true);
        app.set_can_attach(true);
        app.set_can_record(true);
        push_msgs(ui, &v, true);
    }
    match mode.as_str() {
        "select" => {
            v.sel.insert(8);
            v.sel.insert(9);
            app.set_selecting(true);
            push_sel(ui, &v);
        }
        "rec" => {
            app.set_recording(true);
            app.set_rec_secs(7);
            app.set_rec_level(0.8);
            drop(v);
            set_reply(ui, 7);
        }
        "new" => {
            v.people = v.chats.iter().filter(|c| c.kind == 0 || c.kind == 3).cloned().map(|mut c| { c.last = format!("@{}", c.name.to_lowercase()); c.unread = 0; c }).collect();
            app.set_contacts_loaded(true);
            app.set_new_chat(true);
            push_people(ui, &v);
        }
        "pick" => {
            app.set_share_what("https://cheipstudio.org/cheip-os".into());
            app.set_picking(1);
            push_all(ui, &v);
        }
        _ => {}
    }
}


/// Asked before going online; not set (the standalone program): always yes
pub static NET_OK: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Telegram starts (once): at the first opening, or with the shell when
/// an account is already signed in, so that messages are announced
pub fn start(ui: &Win, notify: fn(&Win, &str, &str)) {
    if TX.with(|t| t.borrow().is_some()) {
        return;
    }
    // the host may keep the app offline (Cheip OS: Settings > Apps > Network)
    if NET_OK.get().is_some_and(|ok| !ok()) {
        ui.global::<Nova>().set_error(tg::tr("Network is turned off for Novagram in Settings > Apps").into());
        return;
    }
    let weak = ui.as_weak();
    // events come from the Telegram thread: each one hops to the
    // interface's own thread
    let tx = tg::start(move |e| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            on_event(&ui, &view(), e, notify);
        });
    });
    TX.with(|t| *t.borrow_mut() = Some(tx));
}

/// An account is signed in on this device (its session file is there)
pub fn has_account() -> bool {
    tg::data_dir().join("session.json").exists()
}

pub fn wire(ui: &Win, notify: fn(&Win, &str, &str)) {
    let app = ui.global::<Nova>();
    app.set_can_attach(HOST.get().is_some());
    app.set_can_record(HOST.get().is_some());
    let w = ui.as_weak();
    app.on_opened(move || {
        if let Some(ui) = w.upgrade() {
            start(&ui, notify);
        }
    });
    app.on_api(move |id, hash| send(Cmd::Api(id.trim().parse().unwrap_or(0), hash.to_string())));
    let w = ui.as_weak();
    app.on_phone(move |p| {
        if let Some(ui) = w.upgrade() {
            ui.global::<Nova>().set_error("".into());
        }
        send(Cmd::Phone(p.to_string()));
    });
    let w = ui.as_weak();
    app.on_code(move |c| {
        if let Some(ui) = w.upgrade() {
            ui.global::<Nova>().set_error("".into());
        }
        send(Cmd::Code(c.to_string()));
    });
    let w = ui.as_weak();
    app.on_password(move |p| {
        if let Some(ui) = w.upgrade() {
            ui.global::<Nova>().set_error("".into());
        }
        send(Cmd::Password(p.to_string()));
    });
    app.on_back(|| send(Cmd::Back));
    app.on_reload(|| send(Cmd::Chats));
    let w = ui.as_weak();
    app.on_open(move |id| {
        let Some(ui) = w.upgrade() else { return };
        if let Ok(id) = id.parse::<i64>() {
            open_chat(&ui, id);
        }
    });
    let w = ui.as_weak();
    app.on_close(move || {
        if let Some(ui) = w.upgrade() {
            ui.global::<Nova>().set_chatting(false);
        }
        let vw = view();
        let mut v = vw.borrow_mut();
        if v.playing.take().is_some() {
            if let Some(h) = HOST.get() {
                (h.stop)();
            }
        }
        v.open = 0;
        v.msgs.clear();
        v.photos.clear();
        v.sel.clear();
        send(Cmd::Close);
    });
    let w = ui.as_weak();
    app.on_older(move || {
        if let Some(ui) = w.upgrade() {
            ui.global::<Nova>().set_loading(true);
        }
        send(Cmd::Older);
    });
    let w = ui.as_weak();
    app.on_send(move |text| {
        let Some(ui) = w.upgrade() else { return };
        let reply = view().borrow().reply;
        let app = ui.global::<Nova>();
        app.set_draft("".into());
        app.set_reply_id(0);
        send(Cmd::Send(text.to_string(), reply));
    });
    app.on_copy(|text| copy_text(&text));
    // ---- photos and files from the phone ----
    let w = ui.as_weak();
    app.on_attach(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(h) = HOST.get() else { return };
        let w2 = ui.as_weak();
        (h.pick)(&ui, Box::new(move |paths| {
            if paths.is_empty() {
                return;
            }
            let Some(ui) = w2.upgrade() else { return };
            let app = ui.global::<Nova>();
            let caption = app.get_draft().to_string();
            app.set_draft("".into());
            send(Cmd::SendFiles(paths, caption));
        }));
    });
    // ---- choosing messages ----
    let w = ui.as_weak();
    app.on_select_start(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let vw = view();
        let mut v = vw.borrow_mut();
        v.sel.clear();
        v.sel.insert(id);
        ui.global::<Nova>().set_selecting(true);
        push_sel(&ui, &v);
    });
    let w = ui.as_weak();
    app.on_toggle(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let vw = view();
        let mut v = vw.borrow_mut();
        if !v.sel.remove(&id) {
            v.sel.insert(id);
        }
        if v.sel.is_empty() {
            ui.global::<Nova>().set_selecting(false);
        }
        push_sel(&ui, &v);
    });
    let w = ui.as_weak();
    app.on_select_clear(move || {
        if let Some(ui) = w.upgrade() {
            clear_sel(&ui);
        }
    });
    let w = ui.as_weak();
    app.on_copy_selected(move || {
        let Some(ui) = w.upgrade() else { return };
        let text = {
            let vw = view();
            let v = vw.borrow();
            let many = v.sel.len() > 1;
            v.msgs
                .iter()
                .filter(|m| v.sel.contains(&m.id))
                .map(|m| {
                    let t = if m.text.is_empty() { m.media.clone() } else { m.text.clone() };
                    if many && !m.sender.is_empty() { format!("{}: {t}", m.sender) } else { t }
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        copy_text(&text);
        clear_sel(&ui);
        toast(&ui, &tg::tr("Copied"));
    });
    let w = ui.as_weak();
    app.on_delete_selected(move || {
        let Some(ui) = w.upgrade() else { return };
        let ids: Vec<i32> = view().borrow().sel.iter().copied().collect();
        clear_sel(&ui);
        if !ids.is_empty() {
            send(Cmd::Delete(ids));
        }
    });
    let w = ui.as_weak();
    app.on_forward_selected(move || {
        let Some(ui) = w.upgrade() else { return };
        let app = ui.global::<Nova>();
        app.set_share_what("".into());
        app.set_pick_filter("".into());
        app.set_picking(2);
        push_all(&ui, &view().borrow());
    });
    let w = ui.as_weak();
    app.on_reply_selected(move || {
        let Some(ui) = w.upgrade() else { return };
        let id = view().borrow().sel.iter().next().copied();
        clear_sel(&ui);
        if let Some(id) = id {
            set_reply(&ui, id);
        }
    });
    // ---- a chat chosen: to share into, or to forward to ----
    let w = ui.as_weak();
    app.on_pick(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let Ok(id) = id.parse::<i64>() else { return };
        let app = ui.global::<Nova>();
        let mode = app.get_picking();
        app.set_picking(0);
        app.set_pick_filter("".into());
        if mode == 2 {
            let ids: Vec<i32> = {
                let vw = view();
                let v = vw.borrow();
                v.msgs.iter().filter(|m| v.sel.contains(&m.id)).map(|m| m.id).collect()
            };
            clear_sel(&ui);
            if !ids.is_empty() {
                send(Cmd::Forward(ids, id));
            }
        } else {
            let text = app.get_share_what().to_string();
            app.set_share_what("".into());
            let files = std::mem::take(&mut view().borrow_mut().share_files);
            open_chat(&ui, id);
            if files.is_empty() {
                ui.global::<Nova>().set_draft(text.into());
            } else {
                send(Cmd::SendFiles(files, text));
            }
        }
    });
    // ---- bots ----
    app.on_button(|mid, row, col| send(Cmd::Button(mid, row, col)));
    app.on_download(|mid| send(Cmd::Download(mid)));
    // ---- voice messages: play ----
    let w = ui.as_weak();
    app.on_play(move |mid| {
        let Some(ui) = w.upgrade() else { return };
        let Some(h) = HOST.get() else {
            toast(&ui, &tg::tr("Voice messages play in Novagram on Cheip OS"));
            return;
        };
        let vw = view();
        let mut v = vw.borrow_mut();
        if let Some((now, paused)) = v.playing {
            if now == mid {
                (h.pause)(!paused);
                v.playing = Some((mid, !paused));
                set_playing(&ui, &v);
                return;
            }
            (h.stop)();
            v.playing = None;
            set_playing(&ui, &v);
        }
        drop(v);
        send(Cmd::Fetch(mid));
    });
    // ---- voice messages: record ----
    let w = ui.as_weak();
    app.on_rec_start(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(h) = HOST.get() else { return };
        if let Err(e) = (h.rec_start)() {
            toast(&ui, &e);
            return;
        }
        // what was playing stops: the microphone would hear it
        if view().borrow_mut().playing.take().is_some() {
            (h.stop)();
        }
        let app = ui.global::<Nova>();
        app.set_recording(true);
        app.set_rec_secs(0);
        let started = std::time::Instant::now();
        view().borrow_mut().rec_started = Some(started);
        let w = ui.as_weak();
        REC_TICK.with(|t| {
            t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(120), move || {
                let Some(ui) = w.upgrade() else { return };
                let app = ui.global::<Nova>();
                app.set_rec_secs(started.elapsed().as_secs() as i32);
                app.set_rec_level((h.rec_level)());
                // Telegram's own limit is far away; an hour is plenty
                if started.elapsed().as_secs() >= 3600 {
                    app.invoke_rec_stop(true);
                }
            })
        });
    });
    let w = ui.as_weak();
    app.on_rec_stop(move |keep| {
        let Some(ui) = w.upgrade() else { return };
        let Some(h) = HOST.get() else { return };
        REC_TICK.with(|t| t.stop());
        let app = ui.global::<Nova>();
        if !app.get_recording() {
            return;
        }
        app.set_recording(false);
        app.set_rec_locked(false);
        let started = view().borrow_mut().rec_started.take();
        let secs = started.map(|s| s.elapsed().as_secs_f32()).unwrap_or(0.0);
        let Some((path, levels)) = (h.rec_stop)() else {
            if keep {
                toast(&ui, &tg::tr("The microphone recorded nothing"));
            }
            return;
        };
        if !keep {
            let _ = std::fs::remove_file(&path);
            return;
        }
        if secs < 0.8 {
            let _ = std::fs::remove_file(&path);
            toast(&ui, &tg::tr("Hold the microphone to record, let go to send"));
            return;
        }
        // 100 bars, as the official apps send them
        let wave: Vec<u8> = if levels.is_empty() {
            vec![8; 100]
        } else {
            let peak = levels.iter().cloned().fold(0.05f32, f32::max);
            (0..100).map(|k| ((levels[(k * levels.len() / 100).min(levels.len() - 1)] / peak).clamp(0.0, 1.0) * 31.0) as u8).collect()
        };
        send(Cmd::Voice(path, secs.round() as i32, tg::pack_wave(&wave)));
    });
    // ---- calls ----
    let w = ui.as_weak();
    app.on_call_start(move || {
        let Some(ui) = w.upgrade() else { return };
        let chat = view().borrow().open;
        if chat != 0 {
            let app = ui.global::<Nova>();
            app.set_call_who(app.get_chat_name());
            app.set_call_initial(app.get_chat_initial());
            app.set_call_hue(app.get_chat_hue());
            app.set_call_incoming(false);
            app.set_call_state(1);
            app.set_call_muted(false);
            app.set_call_on(true);
            send(Cmd::Call(chat));
        }
    });
    app.on_call_answer(|| send(Cmd::Answer));
    app.on_call_hangup(|| send(Cmd::Hangup));
    let w = ui.as_weak();
    app.on_call_mute(move || {
        if let Some(ui) = w.upgrade() {
            send(Cmd::Mute(!ui.global::<Nova>().get_call_muted()));
        }
    });
    let w = ui.as_weak();
    app.on_call_speaker_toggle(move || {
        let Some(ui) = w.upgrade() else { return };
        let app = ui.global::<Nova>();
        let on = !app.get_call_speaker();
        app.set_call_speaker(on);
        if let Some(h) = HOST.get() {
            (h.speaker)(on);
        }
    });
    // ---- a new chat ----
    let w = ui.as_weak();
    app.on_contacts_open(move || {
        let Some(ui) = w.upgrade() else { return };
        let app = ui.global::<Nova>();
        app.set_people_filter("".into());
        app.set_new_chat(true);
        if view().borrow().people.is_empty() {
            app.set_contacts_loaded(false);
            send(Cmd::Contacts);
        } else {
            push_people(&ui, &view().borrow());
        }
    });
    app.on_find(|name| send(Cmd::Find(name.to_string())));
    let w = ui.as_weak();
    app.on_open_user(move |id| {
        let Some(ui) = w.upgrade() else { return };
        let Ok(id) = id.parse::<i64>() else { return };
        ui.global::<Nova>().set_new_chat(false);
        if view().borrow().chats.iter().any(|c| c.id == id) {
            open_chat(&ui, id);
        } else {
            send(Cmd::OpenUser(id));
        }
    });

    app.on_logout(|| send(Cmd::Logout));
    // typing in the search box filters the list at once
    thread_local! {
        static POLL: slint::Timer = slint::Timer::default();
        static LAST: RefCell<String> = const { RefCell::new(String::new()) };
    }
    let w = ui.as_weak();
    POLL.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(200), move || {
            let Some(ui) = w.upgrade() else { return };
            let app = ui.global::<Nova>();
            let f = format!("{}|{}|{}|{}", app.get_tab(), app.get_filter(), app.get_pick_filter(), app.get_people_filter());
            if LAST.with(|l| *l.borrow() != f) {
                LAST.with(|l| *l.borrow_mut() = f);
                let v = view();
                let v = v.borrow();
                push_chats(&ui, &v);
                if app.get_picking() > 0 {
                    push_all(&ui, &v);
                }
                if app.get_new_chat() {
                    push_people(&ui, &v);
                }
            }
        });
    });
}

/// What the system around the app can do for it. The shell fills it in;
/// the program of its own leaves it empty (no picker, no microphone)
pub struct Host {
    /// the file picker: the chosen paths (empty: none)
    pub pick: fn(&Win, Box<dyn FnOnce(Vec<String>)>),
    pub open_url: fn(&Win, &str),
    /// recording a voice message starts (an error in words when it cannot)
    pub rec_start: fn() -> Result<(), String>,
    /// how loud right now, 0 to 1
    pub rec_level: fn() -> f32,
    /// the recording ends: the .ogg file and the loudness over time (0 to 1)
    pub rec_stop: fn() -> Option<(String, Vec<f32>)>,
    pub play: fn(&str) -> bool,
    pub pause: fn(bool),
    /// where the sound is: seconds played, length, still going
    pub play_pos: fn() -> (f64, f64, bool),
    pub stop: fn(),
    /// the ring of a call coming in, on and off
    pub ring: fn(bool),
    /// a call comes in: the screen lights up
    pub wake: fn(&Win),
    /// the call's sound through the loudspeaker (or the earpiece)
    pub speaker: fn(bool),
}

pub static HOST: std::sync::OnceLock<Host> = std::sync::OnceLock::new();
