//! Note ed eventi salvati in JSON nella cartella dati dell'utente.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: i32,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub updated: i64,
    /// A checklist note: `items` hold the content, `body` stays empty
    #[serde(default)]
    pub checklist: bool,
    #[serde(default)]
    pub items: Vec<CheckItem>,
}

/// One line of a checklist note
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct CheckItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Event {
    /// AAAA-MM-GG
    pub date: String,
    /// HH:MM
    pub time: String,
    pub title: String,
    /// Stable id (edit, delete); 0 in files from before 0.5.8, set on open
    #[serde(default)]
    pub id: i64,
    /// Reminder, minutes before the start (0: none)
    #[serde(default = "default_remind")]
    pub remind: i32,
    /// The reminder was shown (it never comes twice)
    #[serde(default)]
    pub reminded: bool,
}

fn default_remind() -> i32 {
    30
}

impl Event {
    pub fn new(date: &str, time: &str, title: &str) -> Self {
        Event { date: date.into(), time: time.into(), title: title.into(), id: 0, remind: 30, reminded: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Contact {
    pub name: String,
    pub number: String,
    /// Starred: on top of the contacts list
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CallLog {
    pub number: String,
    pub ts: i64,
    /// "out", "in", "missed"
    pub dir: String,
    pub secs: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Message {
    pub number: String,
    pub text: String,
    pub ts: i64,
    pub outgoing: bool,
    #[serde(default)]
    pub read: bool,
    /// Sent messages: "sending", "failed", or "" once the modem took it
    #[serde(default)]
    pub state: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

/// A folder on the home grid; its id ("folder.N") sits in app_order
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub apps: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Data {
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default)]
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub calls: Vec<CallLog>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
    /// Ordine delle icone nella griglia della home
    #[serde(default)]
    pub app_order: Vec<String>,
    /// App fisse nel dock, al massimo 4
    #[serde(default = "default_dock")]
    pub dock: Vec<String>,
    /// Folders on the home: an app dropped on another makes one
    #[serde(default)]
    pub folders: Vec<Folder>,
    /// Aspetto: tema, sfondo, colori, icone
    #[serde(default)]
    pub style: StyleCfg,
    /// Impostazioni semplici chiave valore
    #[serde(default)]
    pub prefs: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub alarms: Vec<Alarm>,
    #[serde(default = "default_cities")]
    pub cities: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct StyleCfg {
    /// 0 scuro, 1 chiaro, 2 automatico
    pub theme_mode: i32,
    pub wallpaper: i32,
    /// 0..2 colori dallo sfondo, poi colori base
    pub palette: i32,
    /// 0 tonal spot, 1 vibrante, 2 espressivo, 3 neutro, 4 monocromo
    pub scheme: i32,
    pub icon_shape: i32,
    pub icon_pack: i32,
}

impl Default for StyleCfg {
    fn default() -> Self {
        StyleCfg { theme_mode: 0, wallpaper: 1, palette: 0, scheme: 0, icon_shape: 2, icon_pack: 0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Alarm {
    pub id: i32,
    pub h: u32,
    pub m: u32,
    #[serde(default)]
    pub label: String,
    /// Bit 0 lunedi ... bit 6 domenica. 0 = una volta sola
    #[serde(default)]
    pub days: u8,
    pub on: bool,
}

/// No other cities at first: the Clock shows the phone's own time zone (the
/// one chosen at the first start) and the owner adds the others
pub fn default_cities() -> Vec<String> {
    Vec::new()
}

/// The three cities every phone got until 0.6.25: dropped if never changed
const OLD_CITIES: [&str; 3] = ["New York", "London", "Tokyo"];

pub fn default_dock() -> Vec<String> {
    ["phone", "messages", "browser", "camera"].iter().map(|s| s.to_string()).collect()
}

/// The three-icon dock of 0.6.14 to 0.6.21: a phone still on it gets the
/// four again, anything the owner changed stays as it is
const OLD_DOCK: [&str; 3] = ["phone", "messages", "camera"];

impl Data {
    /// A phone started for the first time: the big clock widget on the
    /// first page, the most useful system apps right under it, and Phone,
    /// Messages, the browser and Camera in the dock
    pub fn first_start() -> Data {
        let mut d = Data { dock: default_dock(), cities: default_cities(), ..Default::default() };
        d.app_order = ["settings", "files", "store", "weather"].iter().map(|s| s.to_string()).collect();
        d.prefs.insert("w_hero".into(), "1".into());
        // no small widgets yet (without the key the old memory and battery ones came back)
        d.prefs.insert("widgets".into(), String::new());
        d
    }
}

pub const DOCK_MAX: usize = 4;

/// Sposta un elemento da `from` a `to` (indici nella lista visibile)
pub fn move_item(list: &mut Vec<String>, from: usize, to: usize) {
    if from >= list.len() || to >= list.len() || from == to {
        return;
    }
    let x = list.remove(from);
    list.insert(to, x);
}

/// Confronto numeri ignorando spazi e prefisso internazionale italiano
pub fn same_number(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
        d.strip_prefix("0039").or_else(|| d.strip_prefix("39").filter(|r| r.len() >= 9)).unwrap_or(&d).to_string()
    };
    let (x, y) = (norm(a), norm(b));
    !x.is_empty() && x == y
}

pub struct Store {
    path: Option<PathBuf>,
    pub data: Data,
}

impl Store {
    pub fn data_dir() -> PathBuf {
        if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(x).join("cheip");
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
        home.join(".local/share/cheip")
    }

    pub fn open(dir: PathBuf) -> Self {
        let path = dir.join("data.json");
        let mut data: Data = match fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Data::first_start(),
        };
        if data.cities.iter().map(String::as_str).eq(OLD_CITIES.iter().copied()) {
            data.cities.clear();
        }
        if data.dock.iter().map(String::as_str).eq(OLD_DOCK.iter().copied()) {
            data.dock = default_dock();
        }
        let mut st = Store { path: Some(path), data };
        st.ensure_ids();
        st
    }

    /// Events without an id (older files) get one
    pub fn ensure_ids(&mut self) {
        let mut next = self.data.events.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        for e in self.data.events.iter_mut().filter(|e| e.id == 0) {
            e.id = next;
            next += 1;
        }
    }

    /// Solo in memoria, per gli screenshot e i test
    pub fn memory(data: Data) -> Self {
        let mut st = Store { path: None, data };
        st.ensure_ids();
        st
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        // Scrittura atomica: un crash a metà non corrompe le note
        let tmp = path.with_extension("json.tmp");
        // and on the card for real before the rename (sync): settings survive
        // a power off or a crash right after a change
        if let Ok(s) = serde_json::to_string_pretty(&self.data) {
            let ok = fs::File::create(&tmp).and_then(|mut f| {
                use std::io::Write;
                f.write_all(s.as_bytes())?;
                f.sync_all()
            });
            if ok.is_ok() && fs::rename(&tmp, path).is_ok() {
                if let Some(dir) = path.parent().and_then(|d| fs::File::open(d).ok()) {
                    let _ = dir.sync_all();
                }
            }
        }
    }

    pub fn upsert_note(&mut self, id: i32, title: &str, body: &str, now: i64) -> i32 {
        if let Some(n) = self.data.notes.iter_mut().find(|n| n.id == id) {
            n.title = title.to_string();
            n.body = body.to_string();
            n.updated = now;
            return id;
        }
        let new_id = self.data.notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        self.data.notes.push(Note { id: new_id, title: title.to_string(), body: body.to_string(), pinned: false, updated: now, checklist: false, items: vec![] });
        new_id
    }

    /// A new, empty checklist note; its id
    pub fn new_checklist(&mut self, now: i64) -> i32 {
        // a list left empty earlier (the app closed while it was open) goes
        self.data.notes.retain(|n| !(n.checklist && n.title.trim().is_empty() && n.items.is_empty()));
        let new_id = self.data.notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        self.data.notes.push(Note { id: new_id, title: String::new(), body: String::new(), pinned: false, updated: now, checklist: true, items: vec![] });
        new_id
    }

    pub fn note(&self, id: i32) -> Option<&Note> {
        self.data.notes.iter().find(|n| n.id == id)
    }

    /// Checklist edits: add, tick, rename, delete one item (by its index in `items`)
    pub fn check_add(&mut self, id: i32, text: &str, now: i64) {
        let t = text.trim();
        if t.is_empty() {
            return;
        }
        if let Some(n) = self.data.notes.iter_mut().find(|n| n.id == id) {
            n.items.push(CheckItem { text: t.to_string(), done: false });
            n.updated = now;
        }
    }

    pub fn check_toggle(&mut self, id: i32, idx: usize, now: i64) {
        if let Some(it) = self.data.notes.iter_mut().find(|n| n.id == id).and_then(|n| {
            n.updated = now;
            n.items.get_mut(idx)
        }) {
            it.done = !it.done;
        }
    }

    pub fn check_edit(&mut self, id: i32, idx: usize, text: &str, now: i64) {
        if let Some(n) = self.data.notes.iter_mut().find(|n| n.id == id) {
            if text.trim().is_empty() {
                if idx < n.items.len() {
                    n.items.remove(idx);
                }
            } else if let Some(it) = n.items.get_mut(idx) {
                it.text = text.trim().to_string();
            }
            n.updated = now;
        }
    }

    pub fn check_remove(&mut self, id: i32, idx: usize, now: i64) {
        if let Some(n) = self.data.notes.iter_mut().find(|n| n.id == id) {
            if idx < n.items.len() {
                n.items.remove(idx);
                n.updated = now;
            }
        }
    }

    /// Only the title of a checklist changes
    pub fn set_note_title(&mut self, id: i32, title: &str, now: i64) {
        if let Some(n) = self.data.notes.iter_mut().find(|n| n.id == id) {
            if n.title != title {
                n.title = title.to_string();
                n.updated = now;
            }
        }
    }

    pub fn toggle_pin(&mut self, id: i32) {
        if let Some(n) = self.data.notes.iter_mut().find(|n| n.id == id) {
            n.pinned = !n.pinned;
        }
    }

    pub fn remove_note(&mut self, id: i32) {
        self.data.notes.retain(|n| n.id != id);
    }

    /// Fissate prima, poi le più recenti
    pub fn sorted_notes(&self, only_pinned: bool) -> Vec<Note> {
        let mut v: Vec<Note> = self.data.notes.iter().filter(|n| !only_pinned || n.pinned).cloned().collect();
        v.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated.cmp(&a.updated)));
        v
    }

    pub fn add_event(&mut self, date: &str, time: &str, title: &str) -> i64 {
        self.add_event_full(date, time, title, 30)
    }

    pub fn add_event_full(&mut self, date: &str, time: &str, title: &str, remind: i32) -> i64 {
        let id = self.data.events.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        self.data.events.push(Event { id, remind, ..Event::new(date, time, title) });
        id
    }

    /// Change an event: title, time, reminder (the reminder can come again)
    pub fn update_event(&mut self, id: i64, time: &str, title: &str, remind: i32) -> bool {
        let Some(e) = self.data.events.iter_mut().find(|e| e.id == id) else { return false };
        e.time = time.into();
        e.title = title.into();
        e.remind = remind;
        e.reminded = false;
        true
    }

    pub fn delete_event(&mut self, id: i64) -> bool {
        let n = self.data.events.len();
        self.data.events.retain(|e| e.id != id);
        self.data.events.len() != n
    }

    /// The next events from this date on (date, time order)
    pub fn upcoming(&self, from: &str, n: usize) -> Vec<Event> {
        let mut v: Vec<Event> = self.data.events.iter().filter(|e| e.date.as_str() >= from).cloned().collect();
        v.sort_by(|a, b| (a.date.as_str(), a.time.as_str()).cmp(&(b.date.as_str(), b.time.as_str())));
        v.truncate(n);
        v
    }

    pub fn events_on(&self, date: &str) -> Vec<Event> {
        let mut v: Vec<Event> = self.data.events.iter().filter(|e| e.date == date).cloned().collect();
        v.sort_by(|a, b| a.time.cmp(&b.time));
        v
    }

    pub fn has_events(&self, date: &str) -> bool {
        self.data.events.iter().any(|e| e.date == date)
    }

    pub fn contact_name(&self, number: &str) -> Option<String> {
        self.data.contacts.iter().find(|c| same_number(&c.number, number)).map(|c| c.name.clone())
    }

    pub fn add_contact(&mut self, name: &str, number: &str) {
        if let Some(c) = self.data.contacts.iter_mut().find(|c| same_number(&c.number, number)) {
            c.name = name.to_string();
            return;
        }
        self.data.contacts.push(Contact { name: name.into(), number: number.into(), favorite: false });
        self.data.contacts.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }

    /// Edit the contact with `old` number (or add it when there is none)
    pub fn save_contact(&mut self, old: &str, name: &str, number: &str) {
        match self.data.contacts.iter_mut().find(|c| !old.is_empty() && same_number(&c.number, old)) {
            Some(c) => {
                c.name = name.to_string();
                c.number = number.to_string();
            }
            None => {
                self.add_contact(name, number);
                return;
            }
        }
        // one contact per number: an edit onto another contact's number merges them
        let mut seen = false;
        self.data.contacts.retain(|c| {
            if same_number(&c.number, number) && c.name != name {
                return false;
            }
            if same_number(&c.number, number) {
                if seen {
                    return false;
                }
                seen = true;
            }
            true
        });
        self.data.contacts.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }

    pub fn remove_contact(&mut self, number: &str) {
        self.data.contacts.retain(|c| !same_number(&c.number, number));
    }

    pub fn toggle_favorite(&mut self, number: &str) -> bool {
        match self.data.contacts.iter_mut().find(|c| same_number(&c.number, number)) {
            Some(c) => {
                c.favorite = !c.favorite;
                c.favorite
            }
            None => false,
        }
    }

    /// Deletes a whole conversation
    pub fn remove_thread(&mut self, number: &str) {
        self.data.messages.retain(|m| !same_number(&m.number, number));
    }

    /// Marks a conversation read, or unread: unread puts back only its
    /// newest received message, so the badge says 1, not the whole history
    pub fn set_thread_read(&mut self, number: &str, read: bool) {
        if read {
            for m in self.data.messages.iter_mut().filter(|m| same_number(&m.number, number)) {
                m.read = true;
            }
        } else if let Some(m) = self
            .data
            .messages
            .iter_mut()
            .filter(|m| same_number(&m.number, number) && !m.outgoing)
            .max_by_key(|m| m.ts)
        {
            m.read = false;
        }
    }

    /// Deletes these messages (multi-select in a conversation)
    pub fn remove_messages(&mut self, gone: &[Message]) {
        self.data.messages.retain(|m| !gone.contains(m));
    }

    pub fn log_call(&mut self, number: &str, ts: i64, dir: &str, secs: i64) {
        self.data.calls.insert(0, CallLog { number: number.into(), ts, dir: dir.into(), secs });
        self.data.calls.truncate(200);
    }

    /// Aggiunge un messaggio se non c'è già (lo stesso SMS può essere letto due volte dal modem)
    pub fn add_message(&mut self, m: Message) -> bool {
        let dup = self.data.messages.iter().any(|x| x.ts == m.ts && x.text == m.text && same_number(&x.number, &m.number));
        if !dup {
            self.data.messages.push(m);
        }
        !dup
    }

    /// Conversazioni: (numero, ultimo messaggio, non letti), dalla più recente
    pub fn threads(&self) -> Vec<(String, Message, usize)> {
        let mut out: Vec<(String, Message, usize)> = Vec::new();
        for m in &self.data.messages {
            match out.iter_mut().find(|(n, _, _)| same_number(n, &m.number)) {
                Some(t) => {
                    if m.ts >= t.1.ts {
                        t.1 = m.clone();
                    }
                    if !m.outgoing && !m.read {
                        t.2 += 1;
                    }
                }
                None => out.push((m.number.clone(), m.clone(), usize::from(!m.outgoing && !m.read))),
            }
        }
        out.sort_by(|a, b| b.1.ts.cmp(&a.1.ts));
        out
    }

    pub fn conversation(&mut self, number: &str) -> Vec<Message> {
        for m in self.data.messages.iter_mut().filter(|m| same_number(&m.number, number)) {
            m.read = true;
        }
        let mut v: Vec<Message> = self.data.messages.iter().filter(|m| same_number(&m.number, number)).cloned().collect();
        v.sort_by_key(|m| m.ts);
        v
    }

    pub fn toggle_bookmark(&mut self, title: &str, url: &str) -> bool {
        if let Some(i) = self.data.bookmarks.iter().position(|b| b.url == url) {
            self.data.bookmarks.remove(i);
            false
        } else {
            self.data.bookmarks.insert(0, Bookmark { title: title.into(), url: url.into() });
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sms(number: &str, text: &str, ts: i64, outgoing: bool) -> Message {
        Message { number: number.into(), text: text.into(), ts, outgoing, read: outgoing, ..Default::default() }
    }

    #[test]
    fn thread_read_unread() {
        let mut s = Store::memory(Data::default());
        s.add_message(sms("+391", "a", 1, false));
        s.add_message(sms("+391", "b", 2, false));
        s.add_message(sms("+391", "me", 3, true));
        s.add_message(sms("+392", "x", 4, false));
        s.set_thread_read("+391", true);
        assert_eq!(s.threads().iter().find(|t| t.0 == "+391").unwrap().2, 0);
        // unread: only the newest received one comes back
        s.set_thread_read("+391", false);
        assert_eq!(s.threads().iter().find(|t| t.0 == "+391").unwrap().2, 1);
        assert!(!s.data.messages.iter().find(|m| m.text == "b").unwrap().read);
        // the other conversation is not touched
        assert_eq!(s.threads().iter().find(|t| t.0 == "+392").unwrap().2, 1);
    }

    #[test]
    fn remove_some_messages() {
        let mut s = Store::memory(Data::default());
        s.add_message(sms("+391", "a", 1, false));
        s.add_message(sms("+391", "b", 2, true));
        s.add_message(sms("+391", "c", 3, false));
        let gone: Vec<Message> = s.data.messages.iter().filter(|m| m.text != "b").cloned().collect();
        s.remove_messages(&gone);
        assert_eq!(s.data.messages.len(), 1);
        assert_eq!(s.data.messages[0].text, "b");
    }

    #[test]
    fn checklist_notes() {
        let mut s = Store::memory(Data::default());
        let id = s.new_checklist(1);
        s.check_add(id, "Milk", 2);
        s.check_add(id, "  ", 2);
        s.check_add(id, "Bread", 3);
        assert_eq!(s.note(id).unwrap().items.len(), 2);
        s.check_toggle(id, 0, 4);
        assert!(s.note(id).unwrap().items[0].done);
        s.check_edit(id, 1, "Rye bread", 5);
        assert_eq!(s.note(id).unwrap().items[1].text, "Rye bread");
        s.check_remove(id, 0, 6);
        assert_eq!(s.note(id).unwrap().items.len(), 1);
        // old files: no checklist fields
        let d: Data = serde_json::from_str(r#"{"notes":[{"id":1,"title":"a","body":"b","pinned":false,"updated":1}]}"#).unwrap();
        assert!(!d.notes[0].checklist && d.notes[0].items.is_empty());
    }

    #[test]
    fn contacts_edit_favorite_remove() {
        let mut s = Store::memory(Data::default());
        s.add_contact("Bea", "+39 333 1");
        s.add_contact("Ada", "+39 333 2");
        assert_eq!(s.data.contacts[0].name, "Ada");
        s.save_contact("+39 333 1", "Beatrice", "+39 333 9");
        assert_eq!(s.contact_name("+39 333 9").as_deref(), Some("Beatrice"));
        assert!(s.toggle_favorite("+39 333 9"));
        s.save_contact("", "Carlo", "+39 333 7");
        assert_eq!(s.data.contacts.len(), 3);
        s.remove_contact("+39 333 2");
        assert_eq!(s.data.contacts.len(), 2);
        let old: Data = serde_json::from_str(r#"{"contacts":[{"name":"a","number":"1"}]}"#).unwrap();
        assert!(!old.contacts[0].favorite);
    }

    #[test]
    fn notes_roundtrip_and_order() {
        let mut s = Store::memory(Data::default());
        let a = s.upsert_note(-1, "Spesa", "Latte", 1);
        let b = s.upsert_note(-1, "Idee", "Gesture", 2);
        assert_eq!((a, b), (1, 2));
        s.toggle_pin(a);
        let v = s.sorted_notes(false);
        assert_eq!(v[0].id, a, "le fissate vanno in cima");
        s.upsert_note(b, "Idee OS", "Gesture", 3);
        assert_eq!(s.data.notes.iter().find(|n| n.id == b).unwrap().title, "Idee OS");
        s.remove_note(a);
        assert_eq!(s.sorted_notes(true).len(), 0);
    }

    #[test]
    fn events_edit_delete_upcoming() {
        let mut s = Store::memory(Data::default());
        let a = s.add_event("2026-12-03", "09:00", "A");
        let b = s.add_event_full("2026-12-02", "18:00", "B", 120);
        assert_ne!(a, b);
        assert!(s.update_event(a, "10:00", "A2", 60));
        let up = s.upcoming("2026-12-01", 5);
        assert_eq!(up[0].title, "B");
        assert_eq!(up[1].time, "10:00");
        assert!(s.delete_event(b));
        assert_eq!(s.data.events.len(), 1);
    }

    #[test]
    fn events_sorted_by_time() {
        let mut s = Store::memory(Data::default());
        s.add_event("2026-11-25", "23:00", "Review");
        s.add_event("2026-11-25", "18:00", "Spesa");
        let v = s.events_on("2026-11-25");
        assert_eq!(v[0].title, "Spesa");
        assert!(s.has_events("2026-11-25"));
        assert!(!s.has_events("2026-11-26"));
    }

    #[test]
    fn numbers_and_threads() {
        assert!(same_number("+39 333 123 4567", "3331234567"));
        assert!(same_number("0039 333 1234567", "333-1234567"));
        assert!(!same_number("3331234567", "3331234568"));
        let mut s = Store::memory(Data::default());
        s.add_contact("Marco", "+39 333 1234567");
        assert_eq!(s.contact_name("3331234567").as_deref(), Some("Marco"));
        let m = |n: &str, t: &str, ts, o| Message { number: n.into(), text: t.into(), ts, outgoing: o, read: false, ..Default::default() };
        assert!(s.add_message(m("3331234567", "Ciao", 10, false)));
        assert!(!s.add_message(m("+393331234567", "Ciao", 10, false)), "duplicato");
        s.add_message(m("+393331234567", "Ehi", 20, true));
        s.add_message(m("3489999999", "Pacco in consegna", 15, false));
        let t = s.threads();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].1.text, "Ehi");
        assert_eq!(t[0].2, 1, "un non letto");
        assert_eq!(s.conversation("3331234567").len(), 2);
        assert_eq!(s.threads()[0].2, 0, "letti dopo l'apertura");
    }

    #[test]
    fn old_data_file_still_loads() {
        let d: Data = serde_json::from_str(r#"{"notes":[],"events":[]}"#).unwrap();
        assert!(d.contacts.is_empty());
        assert_eq!(d.dock.len(), 4, "dock predefinito");
    }

    #[test]
    fn reorder() {
        let mut v: Vec<String> = ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect();
        move_item(&mut v, 0, 2);
        assert_eq!(v, ["b", "c", "a", "d"]);
        move_item(&mut v, 3, 0);
        assert_eq!(v, ["d", "b", "c", "a"]);
        move_item(&mut v, 9, 0);
        assert_eq!(v.len(), 4);
    }

    #[test]
    fn save_and_reload() {
        let dir = std::env::temp_dir().join(format!("cheip-test-{}", std::process::id()));
        let mut s = Store::open(dir.clone());
        s.upsert_note(-1, "Prova", "Corpo", 5);
        s.save();
        let r = Store::open(dir.clone());
        assert_eq!(r.data.notes.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
