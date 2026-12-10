//! The Mail app: the list, reading, writing, the first sign-in. Network work
//! runs in threads, one mail server connection at a time, kept open while
//! the app is used (a new login for every tap cost 1-2 s on the Lumia).
//! The last list of every folder is kept on disk: the app opens at once
use std::cell::RefCell;
use std::sync::Mutex;
use std::time::Instant;

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::controller::{self, Shared};
use crate::mail::{self, Account, Folder, Imap, Message, Summary};
use crate::{AppWindow, MailAtt, MailBox, MailG, MailRow};

struct Session {
    imap: Imap,
    used: Instant,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

#[derive(Default)]
struct View {
    acc: Option<Account>,
    boxes: Vec<Folder>,
    box_i: usize,
    rows: Vec<Summary>,
    oldest: u32,
    open: Option<usize>,
    msg: Option<Message>,
    reply_id: String,
    reply_refs: String,
    gen: u64,
    /// the words searched for, while the list shows a search
    search: Option<String>,
    /// written and not sent: to, cc, bcc, subject, text
    draft: Option<[String; 5]>,
}

thread_local! {
    static V: RefCell<View> = RefCell::new(View::default());
}

/// Run `f` on the open connection, opening one (or a new one when the old
/// went quiet or broke)
fn with_imap<T>(acc: &Account, f: impl Fn(&mut Imap) -> std::io::Result<T>) -> std::io::Result<T> {
    let mut g = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    // a connection idle for minutes may be dead (network changed, the
    // server dropped it): a fresh one is quicker than waiting for a timeout
    if g.as_ref().map(|s| s.used.elapsed().as_secs() > 240).unwrap_or(false) {
        if let Some(s) = g.take() {
            s.imap.logout();
        }
    }
    if let Some(s) = g.as_mut() {
        match f(&mut s.imap) {
            Ok(v) => {
                s.used = Instant::now();
                return Ok(v);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Other && !e.to_string().contains("closed") => {
                // the server said no: the connection is fine
                s.used = Instant::now();
                return Err(e);
            }
            Err(_) => {
                *g = None;
            }
        }
    }
    let mut imap = Imap::connect(acc)?;
    let r = f(&mut imap);
    *g = Some(Session { imap, used: Instant::now() });
    r
}

fn drop_session() {
    if let Some(s) = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take() {
        std::thread::spawn(move || s.imap.logout());
    }
}

fn handle() -> Option<AppWindow> {
    controller::ui_handle()
}

fn when(ts: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(t) = Local.timestamp_opt(ts, 0).single() else { return String::new() };
    let now = Local::now();
    if t.date_naive() == now.date_naive() {
        t.format("%H:%M").to_string()
    } else if now.signed_duration_since(t).num_days() < 6 && t < now {
        t.format("%a").to_string()
    } else if t.year() == now.year() {
        t.format("%-d %b").to_string()
    } else {
        t.format("%-d/%-m/%y").to_string()
    }
}

fn when_long(ts: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(ts, 0).single().map(|t| t.format("%-d %b %Y, %H:%M").to_string()).unwrap_or_default()
}

fn initial(s: &str) -> String {
    s.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into())
}

fn size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

fn row(s: &Summary) -> MailRow {
    MailRow {
        uid: s.uid as i32,
        from: s.from.clone().into(),
        subject: s.subject.clone().into(),
        snippet: s.snippet.clone().into(),
        when: when(s.date).into(),
        unread: !s.seen,
        attach: s.attach,
        initial: initial(&s.from).into(),
        flag: s.flag,
    }
}

fn push_rows(ui: &AppWindow) {
    V.with(|v| {
        let v = v.borrow();
        let g = ui.global::<MailG>();
        g.set_rows(ModelRc::new(VecModel::from(v.rows.iter().map(row).collect::<Vec<_>>())));
        g.set_more_left(v.oldest > 1 && v.search.is_none());
        let b: Vec<MailBox> = v.boxes.iter().map(|f| MailBox { label: f.label.clone().into(), kind: f.kind.clone().into() }).collect();
        g.set_boxes(ModelRc::new(VecModel::from(b)));
        g.set_box(v.box_i as i32);
        g.set_box_label(v.boxes.get(v.box_i).map(|f| f.label.clone()).unwrap_or_else(|| "Inbox".into()).into());
    });
}

fn pref(key: &str) -> Option<String> {
    crate::controller::shared().and_then(|st| st.try_borrow().ok().and_then(|s| s.store.data.prefs.get(key).cloned()))
}

fn set_pref(key: &str, val: &str) {
    if let Some(st) = crate::controller::shared() {
        if let Ok(mut st) = st.try_borrow_mut() {
            if st.store.data.prefs.get(key).map(|v| v.as_str()) != Some(val) {
                st.store.data.prefs.insert(key.into(), val.into());
                st.store.save();
            }
        }
    }
}

fn toast(ui: &AppWindow, t: &str) {
    let g = ui.global::<MailG>();
    g.set_toast(t.into());
    let shown = t.to_string();
    slint::Timer::single_shot(std::time::Duration::from_millis(3200), move || {
        if let Some(ui) = handle() {
            if ui.global::<MailG>().get_toast() == shown.as_str() {
                ui.global::<MailG>().set_toast("".into());
            }
        }
    });
}

// ---- cache ----

fn cache_file(name: &str) -> Option<std::path::PathBuf> {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    Some(mail::cache_dir()?.join(format!("{safe}.json")))
}

fn save_cache(folder: &str, rows: &[Summary], boxes: &[Folder]) {
    let Some(d) = mail::cache_dir() else { return };
    let _ = std::fs::create_dir_all(&d);
    if let Some(f) = cache_file(folder) {
        let _ = std::fs::write(f, serde_json::to_string(rows).unwrap_or_default());
    }
    if !boxes.is_empty() {
        let _ = std::fs::write(d.join("folders.json"), serde_json::to_string(boxes).unwrap_or_default());
    }
}

fn load_cache(folder: &str) -> Vec<Summary> {
    cache_file(folder).and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn load_boxes() -> Vec<Folder> {
    mail::cache_dir()
        .and_then(|d| std::fs::read_to_string(d.join("folders.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

// ---- actions ----

fn current_folder() -> String {
    V.with(|v| v.borrow().boxes.get(v.borrow().box_i).map(|f| f.raw.clone()).unwrap_or_else(|| "INBOX".into()))
}

fn trash_folder() -> Option<String> {
    V.with(|v| v.borrow().boxes.iter().find(|f| f.kind == "trash").map(|f| f.raw.clone()))
}

fn refresh(ui: &AppWindow, more: bool) {
    let Some(acc) = V.with(|v| v.borrow().acc.clone()) else { return };
    let g = ui.global::<MailG>();
    if g.get_loading() {
        return;
    }
    g.set_loading(true);
    g.set_error("".into());
    let folder = current_folder();
    let need_boxes = V.with(|v| v.borrow().boxes.len() <= 1);
    let before = if more { V.with(|v| Some(v.borrow().oldest)) } else { None };
    let gen = V.with(|v| v.borrow().gen);
    let words = V.with(|v| v.borrow().search.clone());
    // 20, 40 or 80 at a time: the app's own setting
    let page_size = [20u32, 40, 80][pref("mail_count").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(2)];
    crate::bg(move || {
        let r = with_imap(&acc, |m| {
            let boxes = if need_boxes { mail::folders(m)? } else { Vec::new() };
            let (rows, lo) = match &words {
                Some(w) => (mail::search(m, &folder, w, 60)?, 0),
                None => mail::list(m, &folder, page_size, before)?,
            };
            Ok((boxes, rows, lo))
        });
        let err = r.as_ref().err().map(|e| mail::explain(e, &acc));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = handle() else { return };
            let g = ui.global::<MailG>();
            g.set_loading(false);
            if V.with(|v| v.borrow().gen) != gen {
                return;
            }
            match r {
                Ok((boxes, rows, lo)) => {
                    V.with(|v| {
                        let mut v = v.borrow_mut();
                        if !boxes.is_empty() {
                            let cur = v.boxes.get(v.box_i).map(|f| f.raw.clone());
                            v.boxes = boxes;
                            v.box_i = cur.and_then(|c| v.boxes.iter().position(|f| f.raw == c)).unwrap_or(0);
                        }
                        if more {
                            v.rows.extend(rows);
                        } else {
                            v.rows = rows;
                        }
                        v.oldest = lo;
                        if !more && v.search.is_none() {
                            save_cache(&folder, &v.rows, &v.boxes);
                        }
                        // what is on screen is not "new" any more
                        if v.search.is_none() && folder.eq_ignore_ascii_case("INBOX") {
                            if let Some(top) = v.rows.iter().map(|r| r.uid).max() {
                                set_pref("mail_seen_uid", &top.to_string());
                            }
                        }
                    });
                    push_rows(&ui);
                }
                Err(_) => g.set_error(err.unwrap_or_default().into()),
            }
        });
    });
}

fn open_box(ui: &AppWindow, i: usize) {
    V.with(|v| {
        let mut v = v.borrow_mut();
        if i >= v.boxes.len() {
            return;
        }
        v.box_i = i;
        v.gen += 1;
        v.search = None;
        let raw = v.boxes[i].raw.clone();
        v.rows = load_cache(&raw);
        v.oldest = 0;
    });
    let g = ui.global::<MailG>();
    g.set_loading(false);
    g.set_searching(false);
    g.set_query("".into());
    push_rows(ui);
    refresh(ui, false);
}

fn search(ui: &AppWindow, words: String) {
    let words = words.trim().to_string();
    if words.is_empty() {
        return;
    }
    V.with(|v| {
        let mut v = v.borrow_mut();
        v.gen += 1;
        v.search = Some(words.clone());
        v.rows.clear();
        v.oldest = 0;
    });
    let g = ui.global::<MailG>();
    g.set_query(words.into());
    g.set_loading(false);
    push_rows(ui);
    refresh(ui, false);
}

fn search_close(ui: &AppWindow) {
    let g = ui.global::<MailG>();
    g.set_searching(false);
    g.set_query("".into());
    let was = V.with(|v| {
        let mut v = v.borrow_mut();
        let was = v.search.take().is_some();
        if was {
            v.gen += 1;
            let raw = v.boxes.get(v.box_i).map(|f| f.raw.clone()).unwrap_or_else(|| "INBOX".into());
            v.rows = load_cache(&raw);
            v.oldest = 0;
        }
        was
    });
    if was {
        g.set_loading(false);
        push_rows(ui);
        refresh(ui, false);
    }
}

fn open_msg(ui: &AppWindow, i: usize) {
    let Some(acc) = V.with(|v| v.borrow().acc.clone()) else { return };
    let Some(s) = V.with(|v| v.borrow().rows.get(i).cloned()) else { return };
    let g = ui.global::<MailG>();
    g.set_r_from(s.from.clone().into());
    g.set_r_initial(initial(&s.from).into());
    g.set_r_addr(s.addr.clone().into());
    g.set_r_to("".into());
    g.set_r_subject(s.subject.clone().into());
    g.set_r_when(when_long(s.date).into());
    g.set_r_body("".into());
    g.set_r_html(false);
    g.set_r_atts(ModelRc::default());
    g.set_r_flag(s.flag);
    g.set_r_loading(true);
    g.set_reading(true);
    V.with(|v| {
        let mut v = v.borrow_mut();
        v.open = Some(i);
        v.msg = None;
        if let Some(r) = v.rows.get_mut(i) {
            r.seen = true;
        }
    });
    // the dot goes at once
    use slint::Model;
    if let Some(m) = g.get_rows().row_data(i) {
        let mut m = m;
        m.unread = false;
        g.get_rows().set_row_data(i, m);
    }
    let folder = current_folder();
    let uid = s.uid;
    crate::bg(move || {
        let r = with_imap(&acc, |m| mail::fetch(m, &folder, uid));
        let err = r.as_ref().err().map(|e| mail::explain(e, &acc));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = handle() else { return };
            let g = ui.global::<MailG>();
            if V.with(|v| v.borrow().open) != Some(i) || !g.get_reading() {
                return;
            }
            g.set_r_loading(false);
            match r {
                Ok(m) => {
                    g.set_r_from(m.from.clone().into());
                    g.set_r_initial(initial(&m.from).into());
                    g.set_r_addr(m.addr.clone().into());
                    g.set_r_to(m.to.clone().into());
                    g.set_r_subject(m.subject.clone().into());
                    if m.date != 0 {
                        g.set_r_when(when_long(m.date).into());
                    }
                    g.set_r_body(m.text.clone().into());
                    g.set_r_html(m.html.is_some());
                    let atts: Vec<MailAtt> = m.atts.iter().map(|a| MailAtt { name: a.name.clone().into(), size: size(a.data.len()).into() }).collect();
                    g.set_r_atts(ModelRc::new(VecModel::from(atts)));
                    V.with(|v| v.borrow_mut().msg = Some(m));
                }
                Err(_) => g.set_r_body(err.unwrap_or_default().into()),
            }
        });
    });
}

fn close_reading(ui: &AppWindow) {
    ui.global::<MailG>().set_reading(false);
    V.with(|v| {
        let mut v = v.borrow_mut();
        v.open = None;
    });
}

fn remove_open(ui: &AppWindow, delete: bool) {
    let Some(acc) = V.with(|v| v.borrow().acc.clone()) else { return };
    let Some(i) = V.with(|v| v.borrow().open) else { return };
    let Some(s) = V.with(|v| v.borrow().rows.get(i).cloned()) else { return };
    let folder = current_folder();
    let trash = trash_folder();
    close_reading(ui);
    if delete {
        V.with(|v| {
            let mut v = v.borrow_mut();
            if i < v.rows.len() {
                v.rows.remove(i);
            }
        });
        toast(ui, if trash.as_deref().is_some_and(|t| t != folder) { "Moved to Trash" } else { "Deleted" });
    } else {
        V.with(|v| {
            if let Some(r) = v.borrow_mut().rows.get_mut(i) {
                r.seen = false;
            }
        });
    }
    push_rows(ui);
    let uid = s.uid;
    crate::bg(move || {
        let r = if delete { with_imap(&acc, |m| mail::delete(m, &folder, uid, trash.as_deref())) } else { with_imap(&acc, |m| mail::mark_unread(m, &folder, uid)) };
        if let Err(e) = r {
            let t = mail::explain(&e, &acc);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = handle() {
                    toast(&ui, &t);
                }
            });
        }
    });
}

/// The star on the open mail, on or off
fn star_open(ui: &AppWindow) {
    let Some(acc) = V.with(|v| v.borrow().acc.clone()) else { return };
    let Some(i) = V.with(|v| v.borrow().open) else { return };
    let Some((uid, on)) = V.with(|v| {
        let mut v = v.borrow_mut();
        v.rows.get_mut(i).map(|r| {
            r.flag = !r.flag;
            (r.uid, r.flag)
        })
    }) else {
        return;
    };
    ui.global::<MailG>().set_r_flag(on);
    push_rows(ui);
    let folder = current_folder();
    crate::bg(move || {
        if let Err(e) = with_imap(&acc, |m| mail::set_flag(m, &folder, uid, "\\Flagged", on)) {
            let t = mail::explain(&e, &acc);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = handle() {
                    toast(&ui, &t);
                }
            });
        }
    });
}

/// The open mail to another folder
fn move_open(ui: &AppWindow, to: usize) {
    let Some(acc) = V.with(|v| v.borrow().acc.clone()) else { return };
    let Some(i) = V.with(|v| v.borrow().open) else { return };
    let Some(s) = V.with(|v| v.borrow().rows.get(i).cloned()) else { return };
    let Some(dest) = V.with(|v| v.borrow().boxes.get(to).cloned()) else { return };
    let folder = current_folder();
    if dest.raw == folder {
        return;
    }
    close_reading(ui);
    V.with(|v| {
        let mut v = v.borrow_mut();
        if i < v.rows.len() {
            v.rows.remove(i);
        }
    });
    toast(ui, &format!("Moved to {}", dest.label));
    push_rows(ui);
    let uid = s.uid;
    crate::bg(move || {
        if let Err(e) = with_imap(&acc, |m| mail::move_to(m, &folder, uid, &dest.raw)) {
            let t = mail::explain(&e, &acc);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = handle() {
                    toast(&ui, &t);
                    refresh(&ui, false);
                }
            });
        }
    });
}

fn quote_text(t: &str) -> String {
    t.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")
}

fn compose(ui: &AppWindow, to: String, subject: String, body: String) {
    compose_full(ui, to, String::new(), String::new(), subject, body);
}

fn compose_full(ui: &AppWindow, to: String, cc: String, bcc: String, subject: String, body: String) {
    let g = ui.global::<MailG>();
    g.set_c_to(to.into());
    g.set_c_cc(cc.into());
    g.set_c_bcc(bcc.into());
    g.set_c_subject(subject.into());
    g.set_c_body(body.into());
    g.set_c_gen(g.get_c_gen() + 1);
    g.set_composing(true);
}

fn reply(ui: &AppWindow, all: bool) {
    let Some(m) = V.with(|v| v.borrow().msg.clone()) else { return };
    let me = V.with(|v| v.borrow().acc.as_ref().map(|a| a.email.to_lowercase()).unwrap_or_default());
    let first = if m.reply_to.is_empty() { m.addr.clone() } else { mail::split_addr(&m.reply_to).1 };
    let mut to = vec![first];
    let mut cc: Vec<String> = Vec::new();
    if all {
        for a in mail::parse_recipients(&addresses(&m.to)) {
            if a.to_lowercase() != me && !to.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                to.push(a);
            }
        }
        for a in mail::parse_recipients(&addresses(&m.cc)) {
            if a.to_lowercase() != me && !to.iter().chain(cc.iter()).any(|x| x.eq_ignore_ascii_case(&a)) {
                cc.push(a);
            }
        }
    }
    let subject = if m.subject.to_lowercase().starts_with("re:") { m.subject.clone() } else { format!("Re: {}", m.subject) };
    let body = format!("\n\nOn {}, {} wrote:\n{}", when_long(m.date), m.from, quote_text(&m.text));
    V.with(|v| {
        let mut v = v.borrow_mut();
        v.reply_id = m.message_id.clone();
        v.reply_refs = m.references.clone();
    });
    compose_full(ui, to.join(", "), cc.join(", "), String::new(), subject, body);
}

/// Only the addresses of a To or Cc header ("Name Surname <a@b.it>, ..." has
/// names with spaces and commas in it)
fn addresses(header: &str) -> String {
    let mut out = Vec::new();
    if let Ok(list) = mailparse::addrparse(header) {
        for a in list.iter() {
            match a {
                mailparse::MailAddr::Single(s) => out.push(s.addr.clone()),
                mailparse::MailAddr::Group(g) => out.extend(g.addrs.iter().map(|s| s.addr.clone())),
            }
        }
    }
    if out.is_empty() { header.to_string() } else { out.join(", ") }
}

fn forward(ui: &AppWindow) {
    let Some(m) = V.with(|v| v.borrow().msg.clone()) else { return };
    let subject = if m.subject.to_lowercase().starts_with("fwd:") { m.subject.clone() } else { format!("Fwd: {}", m.subject) };
    let body = format!(
        "\n\n---------- Forwarded message ----------\nFrom: {} <{}>\nDate: {}\nSubject: {}\nTo: {}\n\n{}",
        m.from,
        m.addr,
        when_long(m.date),
        m.subject,
        m.to,
        m.text
    );
    V.with(|v| {
        let mut v = v.borrow_mut();
        v.reply_id.clear();
        v.reply_refs.clear();
    });
    compose(ui, String::new(), subject, body);
}

fn send(ui: &AppWindow, to: String, cc: String, bcc: String, subject: String, body: String) {
    let Some(acc) = V.with(|v| v.borrow().acc.clone()) else { return };
    let rcpt = mail::parse_recipients(&to);
    let cc = mail::parse_recipients(&cc);
    let bcc = mail::parse_recipients(&bcc);
    if rcpt.is_empty() {
        toast(ui, "Write at least one address in To");
        return;
    }
    if subject.trim().is_empty() && body.trim().is_empty() {
        toast(ui, "Write a subject or some text first");
        return;
    }
    let g = ui.global::<MailG>();
    if g.get_sending() {
        return;
    }
    g.set_sending(true);
    let (irt, refs) = V.with(|v| (v.borrow().reply_id.clone(), v.borrow().reply_refs.clone()));
    let sent_box = V.with(|v| v.borrow().boxes.iter().find(|f| f.kind == "sent").map(|f| f.raw.clone()));
    // the signature, when turned on in the app's settings
    let body = if pref("mail_sig").as_deref() == Some("1") { format!("{}\n\n-- \nSent from Cheip OS", body.trim_end()) } else { body };
    crate::bg(move || {
        let out = mail::Outgoing { to: rcpt.clone(), cc: cc.clone(), subject, body, in_reply_to: irt, references: refs };
        let raw = mail::build(&acc, &out);
        // hidden copies get the mail and are in no header
        let mut all = rcpt.clone();
        for a in cc.iter().chain(bcc.iter()) {
            if !all.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                all.push(a.clone());
            }
        }
        let r = mail::send(&acc, &all, &raw);
        // a copy in Sent (Gmail keeps one by itself)
        if r.is_ok() && !mail::is_gmail(&acc) {
            if let Some(sb) = sent_box {
                let _ = with_imap(&acc, |m| m.append(&sb, &raw));
            }
        }
        let err = r.as_ref().err().map(|e| mail::explain(e, &acc));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = handle() else { return };
            let g = ui.global::<MailG>();
            g.set_sending(false);
            match err {
                None => {
                    g.set_composing(false);
                    V.with(|v| {
                        let mut v = v.borrow_mut();
                        v.reply_id.clear();
                        v.reply_refs.clear();
                        v.draft = None;
                    });
                    toast(&ui, "Sent");
                }
                Some(e) => toast(&ui, &e),
            }
        });
    });
}

fn downloads() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    let d = std::path::PathBuf::from(home).join("Downloads");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

fn save_att(ui: &AppWindow, i: usize) {
    let Some(a) = V.with(|v| v.borrow().msg.as_ref().and_then(|m| m.atts.get(i).cloned())) else { return };
    let Some(d) = downloads() else { return };
    let clean: String = a.name.chars().map(|c| if matches!(c, '/' | '\\' | '\0') { '_' } else { c }).collect();
    let clean = clean.trim_start_matches('.').to_string();
    let clean = if clean.is_empty() { "attachment".to_string() } else { clean };
    let mut path = d.join(&clean);
    let mut n = 1;
    while path.exists() {
        let (stem, ext) = match clean.rsplit_once('.') {
            Some((s, e)) => (s.to_string(), format!(".{e}")),
            None => (clean.clone(), String::new()),
        };
        path = d.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    match std::fs::write(&path, &a.data) {
        Ok(()) => toast(ui, &format!("Saved in Downloads: {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())),
        Err(_) => toast(ui, "Could not save the file"),
    }
}

fn view_html(ui: &AppWindow) {
    let Some(h) = V.with(|v| v.borrow().msg.as_ref().and_then(|m| m.html.clone())) else { return };
    // In the session's own folder (memory, gone at the next start): the
    // browser is kept out of the mail's folders, this one page it may read
    let d = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).or_else(mail::cache_dir);
    let Some(d) = d else { return };
    let _ = std::fs::create_dir_all(&d);
    let f = d.join("cheip-mail-view.html");
    let page = format!("<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">{h}");
    if std::fs::write(&f, page).is_ok() {
        crate::ctl_wl::open_url(ui, &format!("file://{}", f.display()));
    }
}

fn hint(email: &str) -> String {
    let dom = email.rsplit('@').next().unwrap_or("").to_lowercase();
    if mail::is_microsoft(email) {
        return "Outlook and Hotmail: Microsoft turned off sign-in with a password. Not supported yet".into();
    }
    match dom.as_str() {
        "gmail.com" | "googlemail.com" => "Gmail: use an app password, not your Google password. Make one at myaccount.google.com/apppasswords (2-Step Verification must be on)".into(),
        "icloud.com" | "me.com" | "mac.com" => "iCloud: use an app-specific password from account.apple.com".into(),
        "yahoo.com" | "yahoo.it" | "ymail.com" => "Yahoo: use an app password from Account security".into(),
        "proton.me" | "protonmail.com" => "Proton Mail works only through Proton Bridge, not supported".into(),
        _ => String::new(),
    }
}

fn host_port(s: &str, default_port: u16) -> Option<(String, u16)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Some((h.trim().to_string(), p.trim().parse().unwrap_or(default_port))),
        None => Some((s.to_string(), default_port)),
    }
}

fn servers(email: &str) -> (String, u16, String, u16) {
    if let Some((ih, ip, sh, sp)) = mail::preset(email) {
        return (ih.into(), ip, sh.into(), sp);
    }
    let dom = email.rsplit('@').next().unwrap_or("").to_lowercase();
    (format!("imap.{dom}"), 993, format!("smtp.{dom}"), 465)
}

fn setup(ui: &AppWindow, email: String, pass: String, name: String, imap: String, smtp: String) {
    let g = ui.global::<MailG>();
    let email = email.trim().to_string();
    if !email.contains('@') || !email.contains('.') {
        g.set_s_error("Write your full email address".into());
        return;
    }
    if mail::is_microsoft(&email) {
        g.set_s_error("Outlook and Hotmail are not supported yet".into());
        return;
    }
    if pass.is_empty() {
        g.set_s_error("Write the password".into());
        return;
    }
    let (mut ih, mut ip, mut sh, mut sp) = servers(&email);
    if let Some((h, p)) = host_port(&imap, 993) {
        ih = h;
        ip = p;
    }
    if let Some((h, p)) = host_port(&smtp, 465) {
        sh = h;
        sp = p;
    }
    // Google shows app passwords in groups of four letters: the spaces are not part of it
    let pass = if ih.ends_with("gmail.com") { pass.split_whitespace().collect::<String>() } else { pass };
    let acc = Account { email: email.clone(), name: name.trim().to_string(), user: email.clone(), pass, imap_host: ih, imap_port: ip, smtp_host: sh, smtp_port: sp };
    g.set_s_busy(true);
    g.set_s_error("".into());
    crate::bg(move || {
        let r = Imap::connect(&acc).and_then(|mut m| {
            let f = mail::folders(&mut m);
            m.logout();
            f
        });
        let err = r.as_ref().err().map(|e| mail::explain(e, &acc));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = handle() else { return };
            let g = ui.global::<MailG>();
            g.set_s_busy(false);
            match r {
                Ok(boxes) => {
                    if let Err(e) = mail::save_account(&acc) {
                        g.set_s_error(format!("Could not save the account: {e}").into());
                        return;
                    }
                    g.set_account(acc.email.clone().into());
                    g.set_has_account(true);
                    V.with(|v| {
                        let mut v = v.borrow_mut();
                        v.acc = Some(acc);
                        v.boxes = boxes;
                        v.box_i = 0;
                        v.rows.clear();
                        v.gen += 1;
                    });
                    push_rows(&ui);
                    refresh(&ui, false);
                }
                Err(_) => g.set_s_error(err.unwrap_or_default().into()),
            }
        });
    });
}

fn opened(ui: &AppWindow) {
    let g = ui.global::<MailG>();
    let have = V.with(|v| v.borrow().acc.is_some());
    if !have {
        if let Some(acc) = mail::load_account() {
            g.set_account(acc.email.clone().into());
            V.with(|v| {
                let mut v = v.borrow_mut();
                v.acc = Some(acc);
                v.boxes = load_boxes();
                if v.boxes.is_empty() {
                    v.boxes.push(Folder { raw: "INBOX".into(), label: "Inbox".into(), kind: "inbox".into() });
                }
                v.box_i = 0;
                let raw = v.boxes[0].raw.clone();
                v.rows = load_cache(&raw);
            });
            push_rows(ui);
        }
    }
    let has = V.with(|v| v.borrow().acc.is_some());
    g.set_has_account(has);
    g.set_ready(true);
    if has {
        refresh(ui, false);
    }
}

pub fn wire(ui: &AppWindow, _st: &Shared) {
    let g = ui.global::<MailG>();
    // new mail: asked once a minute whether it is time to look
    thread_local! {
        static CHECK: slint::Timer = slint::Timer::default();
    }
    CHECK.with(|t| t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(60), check_new));
    g.on_opened(|| {
        if let Some(ui) = handle() {
            opened(&ui);
        }
    });
    g.on_refresh(|| {
        if let Some(ui) = handle() {
            refresh(&ui, false);
        }
    });
    g.on_load_more(|| {
        if let Some(ui) = handle() {
            refresh(&ui, true);
        }
    });
    g.on_open_box(|i| {
        if let Some(ui) = handle() {
            open_box(&ui, i.max(0) as usize);
        }
    });
    g.on_open(|i| {
        if let Some(ui) = handle() {
            open_msg(&ui, i.max(0) as usize);
        }
    });
    g.on_close_reading(|| {
        if let Some(ui) = handle() {
            close_reading(&ui);
        }
    });
    g.on_delete_open(|| {
        if let Some(ui) = handle() {
            remove_open(&ui, true);
        }
    });
    g.on_unread_open(|| {
        if let Some(ui) = handle() {
            remove_open(&ui, false);
        }
    });
    g.on_reply(|all| {
        if let Some(ui) = handle() {
            reply(&ui, all);
        }
    });
    g.on_forward(|| {
        if let Some(ui) = handle() {
            forward(&ui);
        }
    });
    g.on_compose(|| {
        if let Some(ui) = handle() {
            V.with(|v| {
                let mut v = v.borrow_mut();
                v.reply_id.clear();
                v.reply_refs.clear();
            });
            // what was written and not sent comes back
            match V.with(|v| v.borrow().draft.clone()) {
                Some([to, cc, bcc, s, b]) => compose_full(&ui, to, cc, bcc, s, b),
                None => compose(&ui, String::new(), String::new(), String::new()),
            }
        }
    });
    g.on_send(|to, cc, bcc, s, b| {
        if let Some(ui) = handle() {
            send(&ui, to.to_string(), cc.to_string(), bcc.to_string(), s.to_string(), b.to_string());
        }
    });
    g.on_keep_draft(|to, cc, bcc, s, b| {
        let Some(ui) = handle() else { return };
        // only a new mail: a reply can be started again from its mail
        let new = V.with(|v| v.borrow().reply_id.is_empty());
        if new && (!s.trim().is_empty() || !b.trim().is_empty()) && !b.contains("---------- Forwarded message") {
            V.with(|v| v.borrow_mut().draft = Some([to.to_string(), cc.to_string(), bcc.to_string(), s.to_string(), b.to_string()]));
            toast(&ui, "Draft kept: tap Write to go on");
        }
    });
    g.on_search(|t| {
        if let Some(ui) = handle() {
            search(&ui, t.to_string());
        }
    });
    g.on_search_close(|| {
        if let Some(ui) = handle() {
            search_close(&ui);
        }
    });
    g.on_star_open(|| {
        if let Some(ui) = handle() {
            star_open(&ui);
        }
    });
    g.on_move_open(|i| {
        if let Some(ui) = handle() {
            move_open(&ui, i.max(0) as usize);
        }
    });
    g.on_save_att(|i| {
        if let Some(ui) = handle() {
            save_att(&ui, i.max(0) as usize);
        }
    });
    g.on_view_html(|| {
        if let Some(ui) = handle() {
            view_html(&ui);
        }
    });
    g.on_email_typed(|t| {
        let Some(ui) = handle() else { return };
        let g = ui.global::<MailG>();
        let t = t.trim().to_string();
        g.set_s_hint(hint(&t).into());
        if t.contains('@') {
            let (ih, ip, sh, sp) = servers(&t);
            g.set_s_imap(format!("{ih}:{ip}").into());
            g.set_s_smtp(format!("{sh}:{sp}").into());
        }
    });
    g.on_setup(|e, p, n, i, s| {
        if let Some(ui) = handle() {
            setup(&ui, e.to_string(), p.to_string(), n.to_string(), i.to_string(), s.to_string());
        }
    });
    g.on_sign_out(|| {
        let Some(ui) = handle() else { return };
        drop_session();
        mail::forget_account();
        let gen = V.with(|v| v.borrow().gen) + 1;
        V.with(|v| *v.borrow_mut() = View { gen, ..View::default() });
        let g = ui.global::<MailG>();
        g.set_has_account(false);
        g.set_account("".into());
        g.set_reading(false);
        g.set_s_error("".into());
        push_rows(&ui);
    });
}

/// New mail while the app is closed: a look at the inbox every 15 minutes
/// or every hour (the app's setting, off by default), on its own short
/// connection, and a notification for what came in
fn check_new() {
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    thread_local! {
        static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    let every = match pref("mail_check").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) {
        1 => 15 * 60,
        2 => 60 * 60,
        _ => return,
    };
    if LAST.with(|l| l.get()).is_some_and(|t| t.elapsed().as_secs() < every) {
        return;
    }
    let Some(acc) = V.with(|v| v.borrow().acc.clone()).or_else(mail::load_account) else { return };
    if BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    LAST.with(|l| l.set(Some(Instant::now())));
    let after: u32 = pref("mail_seen_uid").and_then(|v| v.parse().ok()).unwrap_or(0);
    crate::bg(move || {
        let r = Imap::connect(&acc).and_then(|mut m| {
            let r = mail::new_mail(&mut m, after);
            m.logout();
            r
        });
        BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
        let Ok((fresh, top)) = r else { return };
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(ui), Some(st)) = (handle(), crate::controller::shared()) else { return };
            let Ok(mut st) = st.try_borrow_mut() else { return };
            if top != after {
                st.store.data.prefs.insert("mail_seen_uid".into(), top.to_string());
                st.store.save();
            }
            match fresh.len() {
                0 => {}
                1 => {
                    let m = &fresh[0];
                    let text = if m.subject.is_empty() { m.snippet.clone() } else { m.subject.clone() };
                    controller::post(&ui, &mut st, "mail", &m.from, &text, crate::feedback::Sound::Notification);
                }
                n => {
                    let who: Vec<&str> = fresh.iter().map(|m| m.from.as_str()).take(3).collect();
                    controller::post(&ui, &mut st, "mail", &format!("{n} new mails"), &who.join(", "), crate::feedback::Sound::Notification);
                }
            }
        });
    });
}

/// The app was closed: the server connection goes too
pub fn closed() {
    drop_session();
}

/// Screenshots: a mailbox with mail in it, nothing from the network
pub fn preview(ui: &AppWindow) {
    let now = chrono::Local::now().timestamp();
    let rows = vec![
        Summary { uid: 9, from: "Kickstarter".into(), addr: "no-reply@kickstarter.com".into(), subject: "Your project is ready for review".into(), snippet: "Great news! Our team took a look at Cheip Phone and it is ready to launch".into(), date: now - 600, seen: false, attach: false, flag: false },
        Summary { uid: 8, from: "Ghofran".into(), addr: "g@example.com".into(), subject: "Cena stasera?".into(), snippet: "Porto io il pane, tu pensa al dolce".into(), date: now - 3600 * 3, seen: false, attach: false, flag: false },
        Summary { uid: 7, from: "GitHub".into(), addr: "noreply@github.com".into(), subject: "[cheip-os] Release 0.6.34 published".into(), snippet: "The release workflow finished. 3 assets uploaded".into(), date: now - 3600 * 26, seen: true, attach: false, flag: false },
        Summary { uid: 6, from: "Reddit".into(), addr: "noreply@reddit.com".into(), subject: "Your post in r/windowsphone is trending".into(), snippet: "Cheip OS: I put a new OS on my old Lumia 735 and it runs Android apps".into(), date: now - 3600 * 50, seen: true, attach: false, flag: false },
        Summary { uid: 5, from: "Fred".into(), addr: "fred@example.com".into(), subject: "Map component screenshots".into(), snippet: "Here are the screenshots from the client app, the pins look right now".into(), date: now - 3600 * 24 * 4, seen: true, attach: true, flag: true },
        Summary { uid: 4, from: "Aruba".into(), addr: "comunicazioni@aruba.it".into(), subject: "Fattura disponibile".into(), snippet: "La fattura del tuo dominio cheipstudio.org è disponibile nell'area clienti".into(), date: now - 3600 * 24 * 9, seen: true, attach: true, flag: false },
    ];
    V.with(|v| {
        let mut v = v.borrow_mut();
        v.acc = Some(Account { email: "eugenio@gmail.com".into(), ..Default::default() });
        v.boxes = ["Inbox|inbox", "Sent|sent", "Drafts|drafts", "Spam|junk", "Trash|trash", "Clients|other"]
            .iter()
            .map(|x| {
                let (l, k) = x.split_once('|').unwrap_or((x, "other"));
                Folder { raw: l.into(), label: l.into(), kind: k.into() }
            })
            .collect();
        v.box_i = 0;
        v.rows = rows;
        v.oldest = 12;
    });
    let g = ui.global::<MailG>();
    g.set_ready(true);
    g.set_has_account(true);
    g.set_loading(false);
    g.set_account("eugenio@gmail.com".into());
    push_rows(ui);
}

/// Screenshots: one mail open
pub fn preview_read(ui: &AppWindow) {
    let g = ui.global::<MailG>();
    g.set_r_from("Fred".into());
    g.set_r_initial("F".into());
    g.set_r_addr("fred@example.com".into());
    g.set_r_to("eugenio@gmail.com".into());
    g.set_r_subject("Map component screenshots".into());
    g.set_r_when("1 Dec 2026, 18:42".into());
    g.set_r_body("Hi Eugenio,\n\nhere are the screenshots from the client app. The pins look right now and the clusters open where you tap.\n\nThe only thing left is the dark theme of the popup, the text is still black.\n\nThanks!\nFred".into());
    g.set_r_html(true);
    g.set_r_loading(false);
    g.set_r_atts(ModelRc::new(VecModel::from(vec![MailAtt { name: "map-pins.png".into(), size: "412 KB".into() }, MailAtt { name: "popup-dark.png".into(), size: "388 KB".into() }])));
    g.set_reading(true);
}
