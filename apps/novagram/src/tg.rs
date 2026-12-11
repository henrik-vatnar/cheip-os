//! Telegram: one thread with its own small async runtime talks to the
//! servers (MTProto, the grammers library, all Rust). The interface sends
//! it commands and gets events back; nothing here touches the screen.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use grammers_client::client::{LoginToken, PasswordToken};
use grammers_client::media::{Attribute, Media};
use grammers_client::message::InputMessage;
use grammers_client::message::Message;
use grammers_client::peer::{Dialog, Peer};
use grammers_client::session::types::PeerRef;
use grammers_client::update::Update;
use grammers_client::{tl, Client, InvocationError, SignInError};
use grammers_mtsender::{ConnectionParams, SenderPool, UpdatesConfiguration};
use tokio::sync::mpsc;

use super::call;
use super::session::FileSession;

pub enum Cmd {
    /// Telegram's key for this app, typed by the user (when the build has none)
    Api(i32, String),
    Phone(String),
    Code(String),
    Password(String),
    /// start over from the phone number
    Back,
    Chats,
    Open(i64),
    Close,
    Older,
    /// text, and the message it answers (0: none)
    Send(String, i32),
    /// files from the phone into the open chat, the text as caption
    SendFiles(Vec<String>, String),
    Delete(Vec<i32>),
    /// messages of the open chat to another chat
    Forward(Vec<i32>, i64),
    /// a button under a bot's message (or of its keyboard): message, row, column
    Button(i32, i32, i32),
    /// the file of a message, into Downloads
    Download(i32),
    /// the people saved in the Telegram account
    Contacts,
    /// a public @name
    Find(String),
    /// a voice message recorded on the phone: the .ogg file, seconds, the
    /// waveform as Telegram packs it
    Voice(String, i32, Vec<u8>),
    /// the sound of a voice message, to play it
    Fetch(i32),
    /// write to a person of the contacts (a chat that may not exist yet)
    OpenUser(i64),
    /// a t.me link tapped: that chat or person opens here
    OpenName(String),
    /// a Telegram call to the person of this chat
    Call(i64),
    Answer,
    Hangup,
    Mute(bool),
    /// a line from the call engine
    Engine(String),
    /// a reaction on a message of the open chat: the emoji, or empty to take
    /// mine away
    React(i32, String),
    /// who a chat is: the big photo, the bio, the members (0: me)
    Profile(i64),
    /// a new profile photo of mine, from the phone
    SetPhoto(String),
    /// an answer written in a notification: chat, text, the message answered
    SendTo(i64, String, i32),
    /// play a voice message from a notification: chat, message
    Listen(i64, i32),
    /// a video or a piece of music of the open chat, to play it here
    Watch(i32),
    /// a chat on and off: notifications muted, a person blocked
    MuteChat(i64, bool),
    Block(i64, bool),
    /// the messages of a chat gone, for me only
    Clear(i64),
    /// out of a group or channel (a chat with a person: deleted)
    Leave(i64),
    /// a chat's photo is on disk (from the worker's own downloads)
    AvatarDone(i64, String),
    Logout,
}

/// Who a chat is, for its page
#[derive(Clone, Default, Debug)]
pub struct ProfileInfo {
    pub id: i64,
    pub name: String,
    /// @name, phone, "1 234 members"
    pub sub: String,
    pub about: String,
    /// the big photo on disk, when there is one
    pub photo: String,
    pub mine: bool,
    /// a person I blocked
    pub blocked: bool,
}

#[derive(Clone, Default, Debug)]
pub struct ChatRow {
    pub id: i64,
    pub name: String,
    pub last: String,
    pub time: String,
    pub unread: i32,
    /// 0 person, 1 group, 2 channel, 3 bot, 4 saved messages
    pub kind: i32,
    pub pinned: bool,
    pub muted: bool,
    /// the last message is mine
    pub out: bool,
    pub date: i64,
}

#[derive(Clone, Default, Debug)]
pub struct MsgRow {
    pub id: i32,
    pub out: bool,
    pub text: String,
    pub time: String,
    /// "Today", "Yesterday", "3 December": shown above the first of a day
    pub day: String,
    /// who wrote it, in groups
    pub sender: String,
    /// "Photo", "Voice message", "File: name.pdf"... empty for plain text
    pub media: String,
    /// a picture on disk for this message, when it has been fetched
    pub photo: String,
    pub edited: bool,
    /// "X joined the group" and the like: a line in the middle
    pub service: bool,
    pub date: i64,
    /// the message it answers
    pub reply: i32,
    /// "Forwarded from X"
    pub fwd: String,
    /// a file that can be saved (documents, voice, video)
    pub file: bool,
    /// a bot's buttons, row by row
    pub buttons: Vec<Vec<String>>,
    /// 0 none, 1 under the message, 2 a keyboard instead of the phone's,
    /// 3 the bot took its keyboard away
    pub keys: i32,
    /// a voice message: seconds and 30 bars from 0 to 31
    pub voice: bool,
    pub secs: i32,
    pub wave: Vec<u8>,
    /// the reactions under it: emoji, how many, one of them is mine
    pub reacts: Vec<(String, i32, bool)>,
    /// something Novagram plays itself: 2 a video (or GIF), 3 music; seconds
    pub play: i32,
    pub dur: i32,
    /// the links in it, to open in the browser
    pub links: Vec<String>,
}

pub enum Ev {
    /// 0 needs the API key, 1 phone, 2 code, 3 password, 4 signed in
    Auth(i32, String),
    Busy(bool),
    Error(String),
    Me(String),
    Chats(Vec<ChatRow>),
    /// chat id, its title, subtitle, messages oldest first, more to load,
    /// and whether this is an older page of the chat already on screen
    Messages(i64, String, String, Vec<MsgRow>, bool, bool),
    /// a message came in or changed in the open chat
    Message(i64, MsgRow),
    Deleted(i64, Vec<i32>),
    Photo(i64, i32, String),
    /// a message for a chat that is not on screen: who, what
    Notify(String, String, i64, i32, bool),
    /// a voice message to play right away (from a notification)
    Play(String),
    Sent,
    /// a short line at the bottom ("Forwarded", what a bot answered)
    Toast(String),
    /// a bot's answer that waits for OK
    Alert(String),
    /// a link to open in the browser
    Url(String),
    /// text to put on the clipboard
    Copy(String),
    /// what is going on right now ("Sending 2 of 3"); empty when done
    Status(String),
    Contacts(Vec<ChatRow>),
    /// a chat is ready: open it on screen
    Opened(i64),
    /// a file was saved here
    Saved(String),
    /// the sound of a voice message is on disk: message, file
    Ready(i32, String),
    /// a call, as it stands now
    Call(CallInfo),
    /// the call is over: chat, why
    CallEnd(i64, String),
    /// the small photo of a chat (0: me) is on disk
    Avatar(i64, String),
    Profile(ProfileInfo),
    /// out of this chat: it closes
    Left(i64),
    /// a video or music on disk, ready to play: message, file, kind, title
    Media(i32, String, i32, String),
}

#[derive(Clone, Default, Debug)]
pub struct CallInfo {
    pub chat: i64,
    pub who: String,
    pub incoming: bool,
    /// 0 ringing here, 1 ringing there, 2 keys, 3 connecting, 4 talking, 5 reconnecting
    pub state: i32,
    /// when the talking started (Unix seconds), 0 before
    pub started: i64,
    pub muted: bool,
}

/// The call going on
#[derive(Default)]
struct Live {
    id: i64,
    access_hash: i64,
    chat: i64,
    who: String,
    outgoing: bool,
    state: i32,
    muted: bool,
    dh: Option<call::Dh>,
    secret: Option<num_bigint::BigUint>,
    g_a: Vec<u8>,
    g_a_hash: Vec<u8>,
    key: Vec<u8>,
    versions: Vec<String>,
    layer: i32,
    engine: Option<call::Engine>,
    started: Option<std::time::Instant>,
    rang: Option<std::time::Instant>,
}

/// The words in the phone's language: the shell gives its translations,
/// the program of its own shows them as written
pub static TR: std::sync::OnceLock<fn(&str) -> String> = std::sync::OnceLock::new();

pub fn tr(s: &str) -> String {
    TR.get().map(|f| f(s)).unwrap_or_else(|| s.to_string())
}

/// A sentence with %1, %2 where the names go
pub fn trf(s: &str, args: &[&str]) -> String {
    let mut t = tr(s);
    for (i, a) in args.iter().enumerate() {
        t = t.replace(&format!("%{}", i + 1), a);
    }
    t
}

pub fn data_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".local/share/cheip-novagram")
}

fn api_file() -> PathBuf {
    data_dir().join("api.json")
}

/// The key Telegram gives every app: the build's, or the one the user typed
fn api_key() -> Option<(i32, String)> {
    if let (Some(id), Some(hash)) = (option_env!("TG_API_ID"), option_env!("TG_API_HASH")) {
        if let Ok(id) = id.trim().parse::<i32>() {
            if id > 0 && hash.trim().len() >= 8 {
                return Some((id, hash.trim().to_string()));
            }
        }
    }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(api_file()).ok()?).ok()?;
    Some((v.get("id")?.as_i64()? as i32, v.get("hash")?.as_str()?.to_string()))
}

// ---- time, in the phone's own zone ----

fn local(ts: i64) -> libc::tm {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = ts as libc::time_t;
    unsafe { libc::localtime_r(&t, &mut tm) };
    tm
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

pub fn clock(ts: i64) -> String {
    let t = local(ts);
    format!("{:02}:{:02}", t.tm_hour, t.tm_min)
}

/// For the chat list: the time today, the weekday this week, else the date
pub fn short_when(ts: i64) -> String {
    if ts == 0 {
        return String::new();
    }
    let (t, n) = (local(ts), local(now()));
    if t.tm_year == n.tm_year && t.tm_yday == n.tm_yday {
        clock(ts)
    } else if now() - ts < 6 * 86400 && ts <= now() {
        tr(DAYS[(t.tm_wday as usize) % 7]).chars().take(3).collect()
    } else {
        format!("{}/{}/{:02}", t.tm_mday, t.tm_mon + 1, (t.tm_year + 1900) % 100)
    }
}

/// The line between two days in a chat
pub fn day_label(ts: i64) -> String {
    let (t, n) = (local(ts), local(now()));
    let y = local(now() - 86400);
    if t.tm_year == n.tm_year && t.tm_yday == n.tm_yday {
        tr("Today")
    } else if t.tm_year == y.tm_year && t.tm_yday == y.tm_yday {
        tr("Yesterday")
    } else if t.tm_year == n.tm_year {
        format!("{} {}", t.tm_mday, tr(MONTHS[(t.tm_mon as usize) % 12]))
    } else {
        format!("{} {} {}", t.tm_mday, tr(MONTHS[(t.tm_mon as usize) % 12]), t.tm_year + 1900)
    }
}

// ---- what a message is, in words ----

fn media_label(m: &Media) -> String {
    match m {
        Media::Photo(_) => tr("Photo"),
        Media::Sticker(s) => format!("{} {}", s.emoji(), tr("Sticker")).trim().to_string(),
        Media::Document(d) => {
            let mime = d.mime_type().unwrap_or("");
            if mime.starts_with("audio/ogg") {
                tr("Voice message")
            } else if mime.starts_with("audio/") {
                match (d.performer(), d.audio_title()) {
                    (Some(p), Some(t)) => format!("{}: {p}, {t}", tr("Music")),
                    (_, Some(t)) => format!("{}: {t}", tr("Music")),
                    _ => format!("{}: {}", tr("Music"), d.name().unwrap_or("audio")),
                }
            } else if d.is_animated() {
                tr("GIF")
            } else if mime.starts_with("video/") {
                tr("Video")
            } else {
                format!("{}: {}", tr("File"), d.name().filter(|n| !n.is_empty()).unwrap_or("document"))
            }
        }
        Media::Contact(c) => format!("{}: {} {}", tr("Contact"), c.first_name(), c.last_name()).trim().to_string(),
        Media::Poll(_) => tr("Poll"),
        Media::Geo(_) | Media::GeoLive(_) => tr("Location"),
        Media::Venue(_) => tr("Place"),
        Media::Dice(_) => tr("Dice"),
        Media::WebPage(_) => String::new(),
        _ => tr("Attachment"),
    }
}

fn action_text(m: &Message) -> Option<String> {
    use tl::enums::MessageAction as A;
    let who = m.sender().and_then(|p| p.name()).map(str::to_string).unwrap_or_else(|| tr("Someone"));
    Some(match m.action()? {
        A::ChatCreate(a) => trf("%1 created the group “%2”", &[&who, &a.title]),
        A::ChannelCreate(_) => tr("Channel created"),
        A::ChatEditTitle(a) => trf("%1 changed the name to “%2”", &[&who, &a.title]),
        A::ChatEditPhoto(_) => trf("%1 changed the picture", &[&who]),
        A::ChatDeletePhoto => trf("%1 removed the picture", &[&who]),
        A::ChatAddUser(_) => trf("%1 added someone", &[&who]),
        A::ChatDeleteUser(_) => trf("%1 left", &[&who]),
        A::ChatJoinedByLink(_) | A::ChatJoinedByRequest => trf("%1 joined", &[&who]),
        A::PinMessage => trf("%1 pinned a message", &[&who]),
        A::PhoneCall(c) => if c.video { tr("Video call") } else { tr("Voice call") },
        A::ContactSignUp => trf("%1 joined Telegram", &[&who]),
        A::HistoryClear => tr("History cleared"),
        _ => tr("Service message"),
    })
}

/// One line for the chat list
fn preview(m: &Message) -> String {
    if let Some(a) = action_text(m) {
        return a;
    }
    let text = m.text().split_whitespace().collect::<Vec<_>>().join(" ");
    let label = m.media().map(|x| media_label(&x)).unwrap_or_default();
    match (label.is_empty(), text.is_empty()) {
        (true, _) => text.chars().take(120).collect(),
        (false, true) => label,
        (false, false) => format!("{label}, {}", text.chars().take(100).collect::<String>()),
    }
}

fn msg_row(m: &Message, group: bool) -> MsgRow {
    let date = m.date().as_second();
    let v = voice_of(m);
    let service = m.action().is_some();
    MsgRow {
        id: m.id(),
        out: m.outgoing(),
        text: if service { action_text(m).unwrap_or_default() } else { m.text().to_string() },
        time: clock(date),
        day: day_label(date),
        sender: if group && !m.outgoing() && !service { m.sender().and_then(|p| p.name()).unwrap_or("").to_string() } else { String::new() },
        media: if service { String::new() } else { m.media().map(|x| media_label(&x)).unwrap_or_default() },
        photo: String::new(),
        edited: m.edit_date().is_some(),
        service,
        date,
        reply: m.reply_to_message_id().unwrap_or(0),
        fwd: fwd_label(m),
        file: !service && v.is_none() && matches!(m.media(), Some(Media::Document(_))) && playable(m).0 == 0,
        buttons: buttons(m),
        keys: match m.reply_markup() {
            Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(_)) => 1,
            Some(tl::enums::ReplyMarkup::ReplyKeyboardMarkup(_)) => 2,
            Some(tl::enums::ReplyMarkup::ReplyKeyboardHide(_)) => 3,
            _ => 0,
        },
        voice: v.is_some(),
        secs: v.as_ref().map(|x| x.0).unwrap_or(0),
        wave: v.map(|x| x.1).unwrap_or_default(),
        reacts: reacts_of(m),
        play: playable(m).0,
        dur: playable(m).1,
        links: links_of(m),
    }
}

/// The web addresses of a message: written in the text, behind a word
/// (text links) and of the page it previews
fn links_of(m: &Message) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let add = |out: &mut Vec<String>, u: String| {
        let u = u.trim_end_matches(['.', ',', ')', ';', '!', '?']).to_string();
        let u = if u.starts_with("http://") || u.starts_with("https://") { u } else { format!("https://{u}") };
        if !out.contains(&u) && out.len() < 4 {
            out.push(u);
        }
    };
    if let tl::enums::Message::Message(x) = &m.raw {
        let text: Vec<u16> = x.message.encode_utf16().collect();
        for e in x.entities.iter().flatten() {
            match e {
                tl::enums::MessageEntity::TextUrl(t) => add(&mut out, t.url.clone()),
                tl::enums::MessageEntity::Url(u) => {
                    let (a, n) = (u.offset.max(0) as usize, u.length.max(0) as usize);
                    if a + n <= text.len() {
                        add(&mut out, String::from_utf16_lossy(&text[a..a + n]));
                    }
                }
                _ => {}
            }
        }
    }
    // a link Telegram did not mark
    if out.is_empty() {
        for w in m.text().split_whitespace() {
            if w.starts_with("https://") || w.starts_with("http://") || w.starts_with("www.") {
                add(&mut out, w.to_string());
            }
        }
    }
    out
}

/// A video (2) or a piece of music (3), and how long it lasts
fn playable(m: &Message) -> (i32, i32) {
    let Some(Media::Document(d)) = m.media() else { return (0, 0) };
    let mime = d.mime_type().unwrap_or("").to_string();
    let Some(tl::enums::Document::Document(doc)) = d.raw.document.as_ref() else { return (0, 0) };
    let mut secs = 0.0;
    for a in &doc.attributes {
        match a {
            tl::enums::DocumentAttribute::Audio(a) if a.voice => return (0, 0),
            tl::enums::DocumentAttribute::Audio(a) => secs = a.duration as f64,
            tl::enums::DocumentAttribute::Video(v) => secs = v.duration,
            _ => {}
        }
    }
    if mime.starts_with("video/") || d.is_animated() {
        (2, secs as i32)
    } else if mime.starts_with("audio/") {
        (3, secs as i32)
    } else {
        (0, 0)
    }
}

/// The emoji reactions of a message (custom emoji and stars are left out:
/// there is nothing to draw them with)
fn reacts_of(m: &Message) -> Vec<(String, i32, bool)> {
    let tl::enums::Message::Message(x) = &m.raw else { return Vec::new() };
    let Some(tl::enums::MessageReactions::Reactions(r)) = &x.reactions else { return Vec::new() };
    r.results
        .iter()
        .filter_map(|c| {
            let tl::enums::ReactionCount::Count(c) = c;
            match &c.reaction {
                tl::enums::Reaction::Emoji(e) => Some((e.emoticon.clone(), c.count, c.chosen_order.is_some())),
                _ => None,
            }
        })
        .collect()
}

/// Where a chat's small photo is kept: one file per photo, so a new photo
/// is fetched again and an old one is never shown
fn avatar_path(id: i64, photo: i64) -> PathBuf {
    data_dir().join("avatars").join(format!("{id}_{photo}.jpg"))
}

fn photo_id(p: &Peer) -> Option<i64> {
    match p {
        Peer::User(u) => u.photo().map(|x| x.photo_id),
        Peer::Group(g) => g.photo().map(|x| x.photo_id),
        Peer::Channel(c) => c.photo().map(|x| x.photo_id),
        _ => None,
    }
}

/// The small photos of the chats. The ones already on disk come back at
/// once; the others are fetched three at a time, each with a time limit:
/// one photo stuck on another data centre held up all the ones after it,
/// and most chats stayed with their letter (10/12)
fn fetch_avatars(client: Client, list: Vec<(i64, Peer)>, tx: mpsc::UnboundedSender<Cmd>) {
    let _ = std::fs::create_dir_all(data_dir().join("avatars"));
    let mut todo = std::collections::VecDeque::new();
    for (id, peer) in list {
        let Some(pid) = photo_id(&peer) else { continue };
        let path = avatar_path(id, pid);
        if path.exists() {
            if tx.send(Cmd::AvatarDone(id, path.to_string_lossy().to_string())).is_err() {
                return;
            }
        } else {
            todo.push_back((id, peer, path));
        }
    }
    if todo.is_empty() {
        return;
    }
    let todo = std::sync::Arc::new(std::sync::Mutex::new(todo));
    for _ in 0..3 {
        let (client, tx, todo) = (client.clone(), tx.clone(), todo.clone());
        tokio::spawn(async move {
            loop {
                let Some((id, peer, path)) = todo.lock().ok().and_then(|mut q| q.pop_front()) else { return };
                let mut ok = false;
                for _ in 0..2 {
                    match tokio::time::timeout(std::time::Duration::from_secs(20), one_avatar(&client, &peer, &path)).await {
                        Ok(Ok(())) => {
                            ok = true;
                            break;
                        }
                        Ok(Err(e)) => eprintln!("novagram: photo of {id}: {e}"),
                        Err(_) => eprintln!("novagram: photo of {id}: no answer in 20 s"),
                    }
                }
                if ok && tx.send(Cmd::AvatarDone(id, path.to_string_lossy().to_string())).is_err() {
                    return;
                }
            }
        });
    }
}

async fn one_avatar(client: &Client, peer: &Peer, path: &std::path::Path) -> Result<(), String> {
    let ph = match peer.photo(false).await {
        Ok(Some(ph)) => ph,
        Ok(None) => return Err("not reachable from this session".into()),
        Err(e) => return Err(e.to_string()),
    };
    let tmp = path.with_extension("part");
    let r = client.download_media(&ph, &tmp).await;
    if r.is_ok() && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false) {
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    } else {
        let _ = std::fs::remove_file(&tmp);
        Err(r.err().map(|e| e.to_string()).unwrap_or_else(|| "empty file".into()))
    }
}

/// Seconds and waveform of a voice message
fn voice_of(m: &Message) -> Option<(i32, Vec<u8>)> {
    let Some(Media::Document(d)) = m.media() else { return None };
    let Some(tl::enums::Document::Document(doc)) = d.raw.document.as_ref() else { return None };
    for a in &doc.attributes {
        if let tl::enums::DocumentAttribute::Audio(a) = a {
            if a.voice {
                return Some((a.duration, unpack_wave(a.waveform.as_deref().unwrap_or(&[]))));
            }
        }
    }
    None
}

/// Telegram keeps the waveform as 5-bit samples one after the other; the
/// bubble draws 30 bars
pub fn unpack_wave(p: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    let mut bit = 0;
    while bit + 5 <= p.len() * 8 {
        let (i, o) = (bit / 8, bit % 8);
        let mut v = (p[i] as u32) >> o;
        if o + 5 > 8 && i + 1 < p.len() {
            v |= (p[i + 1] as u32) << (8 - o);
        }
        raw.push((v & 31) as u8);
        bit += 5;
    }
    if raw.is_empty() {
        return vec![10; 30];
    }
    (0..30).map(|k| raw[(k * raw.len() / 30).min(raw.len() - 1)]).collect()
}

/// The other way round: levels from 0 to 31 into Telegram's 5-bit packing
pub fn pack_wave(levels: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (levels.len() * 5).div_ceil(8)];
    for (k, l) in levels.iter().enumerate() {
        let v = (*l).min(31) as u32;
        let (i, o) = ((k * 5) / 8, (k * 5) % 8);
        out[i] |= (v << o) as u8;
        if o + 5 > 8 {
            out[i + 1] |= (v >> (8 - o)) as u8;
        }
    }
    out
}

fn fwd_label(m: &Message) -> String {
    let Some(tl::enums::MessageFwdHeader::Header(h)) = m.forward_header() else { return String::new() };
    match h.from_name {
        Some(n) if !n.is_empty() => trf("Forwarded from %1", &[&n]),
        _ => tr("Forwarded"),
    }
}

/// The text of each button, row by row
fn buttons(m: &Message) -> Vec<Vec<String>> {
    match m.reply_markup() {
        Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(k)) => k
            .rows
            .iter()
            .map(|r| {
                let tl::enums::KeyboardInlineButtonRow::Row(r) = r;
                r.buttons.iter().map(|b| { let tl::enums::KeyboardInlineButton::Button(b) = b; b.text.clone() }).collect()
            })
            .collect(),
        Some(tl::enums::ReplyMarkup::ReplyKeyboardMarkup(k)) => k
            .rows
            .iter()
            .map(|r| {
                let tl::enums::KeyboardButtonRow::Row(r) = r;
                r.buttons.iter().map(|b| { let tl::enums::KeyboardButton::Button(b) = b; b.text.clone() }).collect()
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A name for a file that is not there yet in that folder
fn free_name(dir: &std::path::Path, name: &str) -> PathBuf {
    let name: String = name.chars().map(|c| if c == '/' || c == '\0' { '_' } else { c }).collect();
    let name = if name.trim().is_empty() || name.starts_with('.') { format!("telegram-{}", now()) } else { name };
    let p = dir.join(&name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
        _ => (name.clone(), String::new()),
    };
    (2..1000).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

fn is_picture(path: &str) -> bool {
    let l = path.to_lowercase();
    [".jpg", ".jpeg", ".png", ".webp"].iter().any(|e| l.ends_with(e)) && std::fs::metadata(path).map(|m| m.len() < 10_000_000).unwrap_or(false)
}

fn chat_kind(p: &Peer) -> i32 {
    match p {
        Peer::User(u) if u.is_self() => 4,
        Peer::User(u) if u.is_bot() => 3,
        Peer::User(_) => 0,
        Peer::Group(_) => 1,
        _ => 2,
    }
}

fn chat_id(r: &PeerRef) -> i64 {
    r.id.bot_api_dialog_id_unchecked()
}

fn chat_row(d: &Dialog) -> ChatRow {
    let (unread, pinned, muted) = match &d.raw {
        tl::enums::Dialog::Dialog(x) => {
            let tl::enums::PeerNotifySettings::Settings(n) = &x.notify_settings;
            (x.unread_count, x.pinned, n.mute_until.unwrap_or(0) as i64 > now())
        }
        _ => (0, false, false),
    };
    let kind = chat_kind(&d.peer);
    let date = d.last_message.as_ref().map(|m| m.date().as_second()).unwrap_or(0);
    let mut last = d.last_message.as_ref().map(preview).unwrap_or_default();
    // in a group, who said it
    if kind == 1 {
        if let Some(m) = d.last_message.as_ref().filter(|m| !m.outgoing() && m.action().is_none()) {
            if let Some(n) = m.sender().and_then(|p| p.name()) {
                last = format!("{}: {last}", n.split_whitespace().next().unwrap_or(n));
            }
        }
    }
    ChatRow {
        id: chat_id(&d.peer_ref()),
        name: if kind == 4 { tr("Saved Messages") } else { d.peer.name().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| tr("Deleted account")) },
        last,
        time: short_when(date),
        unread,
        kind,
        pinned,
        muted,
        out: d.last_message.as_ref().is_some_and(|m| m.outgoing()),
        date,
    }
}

/// What went wrong, in words a person can act on
fn explain(e: &InvocationError) -> String {
    let t = e.to_string();
    let up = t.to_uppercase();
    let has = |k: &str| up.contains(k);
    if has("PHONE_NUMBER_INVALID") {
        tr("That phone number is not valid. Write it with the country code, like +39 333 1234567")
    } else if has("PHONE_NUMBER_BANNED") {
        tr("Telegram has blocked this number")
    } else if has("PHONE_CODE_INVALID") || has("PHONE_CODE_EMPTY") {
        tr("The code is not right")
    } else if has("PHONE_CODE_EXPIRED") {
        tr("The code expired. Go back and ask for a new one")
    } else if has("PASSWORD_HASH_INVALID") {
        tr("The password is not right")
    } else if has("FLOOD_WAIT") || has("FLOOD_PREMIUM_WAIT") {
        let secs: u64 = t.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
        if secs >= 120 { trf("Too many tries. Telegram asks to wait %1 minutes", &[&secs.div_ceil(60).to_string()]) } else { trf("Too many tries. Wait %1 seconds", &[&secs.max(1).to_string()]) }
    } else if has("API_ID_INVALID") || has("API_ID_PUBLISHED_FLOOD") {
        tr("Telegram refused this app's key (api_id and api_hash)")
    } else if has("AUTH_KEY_UNREGISTERED") || has("SESSION_REVOKED") || has("USER_DEACTIVATED") {
        tr("This device was signed out of the account. Sign in again")
    } else if has("CHAT_WRITE_FORBIDDEN") || has("USER_BANNED_IN_CHANNEL") || has("CHAT_SEND_PLAIN_FORBIDDEN") {
        tr("You cannot write in this chat")
    } else if has("MESSAGE_DELETE_FORBIDDEN") {
        tr("This message cannot be deleted")
    } else if matches!(e, InvocationError::Io(_)) || has("DROPPED") || has("CONNECTION") || has("TIMED OUT") || has("READ ERROR") {
        tr("No connection to Telegram. Check Wi-Fi or data")
    } else {
        format!("Telegram: {}", t.chars().take(120).collect::<String>())
    }
}

struct Open {
    id: i64,
    peer: PeerRef,
    group: bool,
    /// the oldest message on screen: older ones are asked from here
    oldest: i32,
}

struct Worker {
    client: Client,
    session: Arc<FileSession>,
    hash: String,
    send: Box<dyn Fn(Ev) + Send>,
    token: Option<LoginToken>,
    pass: Option<PasswordToken>,
    peers: HashMap<i64, (PeerRef, ChatRow)>,
    /// people of the contacts and found by @name, who may have no chat yet
    people: HashMap<i64, (PeerRef, ChatRow)>,
    open: Option<Open>,
    call: Option<Live>,
    /// the worker's own line, for the call engine's answers
    tx: mpsc::UnboundedSender<Cmd>,
}

const PAGE: usize = 40;

impl Worker {
    fn ev(&self, e: Ev) {
        // what went wrong also goes to the log: a report says more than "it
        // does not load"
        if let Ev::Error(t) = &e {
            eprintln!("novagram: {t}");
        }
        (self.send)(e);
    }

    async fn chats(&mut self) {
        // the first page can fail right after connecting (the network still
        // coming up, a server switch): tried again three times before the
        // error, or the list stayed empty until the app was opened again
        for wait in [2u64, 5, 10] {
            if self.chats_once(false).await {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        }
        self.chats_once(true).await;
    }

    /// One read of the list; false when not even the first page came
    async fn chats_once(&mut self, last: bool) -> bool {
        let mut it = self.client.iter_dialogs();
        let mut rows = Vec::new();
        let mut faces = Vec::new();
        loop {
            match it.next().await {
                Ok(Some(d)) => {
                    // folders and the like have no chat to open
                    if !matches!(d.raw, tl::enums::Dialog::Dialog(_)) {
                        continue;
                    }
                    let row = chat_row(&d);
                    if photo_id(&d.peer).is_some() {
                        faces.push((row.id, d.peer.clone()));
                    }
                    self.peers.insert(row.id, (d.peer_ref(), row.clone()));
                    rows.push(row);
                    if rows.len() >= 200 {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    if rows.is_empty() {
                        if last {
                            self.ev(Ev::Error(explain(&e)));
                        } else {
                            eprintln!("novagram: chats: {e}, trying again");
                        }
                        return false;
                    }
                    self.ev(Ev::Error(explain(&e)));
                    break;
                }
            }
        }
        self.push_chats();
        self.session.save();
        fetch_avatars(self.client.clone(), faces, self.tx.clone());
        true
    }

    /// The list as it is now: pinned first, then the newest
    fn push_chats(&self) {
        let mut rows: Vec<ChatRow> = self.peers.values().map(|(_, r)| r.clone()).collect();
        rows.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.date.cmp(&a.date)));
        self.ev(Ev::Chats(rows));
    }

    async fn history(&mut self, older: bool) {
        let Some(o) = self.open.as_ref() else { return };
        let (id, peer, group, from) = (o.id, o.peer, o.group, o.oldest);
        let mut it = self.client.iter_messages(peer).limit(PAGE);
        if older && from > 0 {
            it = it.offset_id(from);
        }
        let mut msgs = Vec::new();
        loop {
            match it.next().await {
                Ok(Some(m)) => msgs.push(m),
                Ok(None) => break,
                Err(e) => {
                    self.ev(Ev::Error(explain(&e)));
                    break;
                }
            }
        }
        let more = msgs.len() >= PAGE;
        msgs.reverse();
        let rows: Vec<MsgRow> = msgs.iter().map(|m| msg_row(m, group)).collect();
        if let (Some(o), Some(first)) = (self.open.as_mut(), rows.first()) {
            o.oldest = first.id;
        }
        let (name, sub) = self.peers.get(&id).map(|(_, r)| (r.name.clone(), subtitle(r))).unwrap_or_default();
        self.ev(Ev::Messages(id, name, sub, rows, more, older));
        if !older {
            let _ = self.client.mark_as_read(peer).await;
            if let Some((_, r)) = self.peers.get_mut(&id) {
                if r.unread != 0 {
                    r.unread = 0;
                    self.push_chats();
                }
            }
        }
        // pictures, the newest first, one at a time
        for m in msgs.iter().rev().take(12) {
            if self.open.as_ref().map(|o| o.id) != Some(id) {
                break;
            }
            self.photo(id, m).await;
        }
    }

    /// The picture of a message on disk (fetched once, then kept)
    async fn photo(&self, chat: i64, m: &Message) {
        let Some(Media::Photo(p)) = m.media() else { return };
        let dir = data_dir().join("photos");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{}.jpg", p.id()));
        if !path.exists() {
            let tmp = dir.join(format!("{}.part", p.id()));
            if m.download_media(&tmp).await.unwrap_or(false) {
                let _ = std::fs::rename(&tmp, &path);
            } else {
                let _ = std::fs::remove_file(&tmp);
                return;
            }
        }
        self.ev(Ev::Photo(chat, m.id(), path.to_string_lossy().to_string()));
    }

    async fn update(&mut self, u: Update) {
        match u {
            Update::NewMessage(m) | Update::MessageEdited(m) => {
                let Ok(Some(pr)) = m.peer_ref().await else { return };
                let id = chat_id(&pr);
                let date = m.date().as_second();
                let open_here = self.open.as_ref().is_some_and(|o| o.id == id);
                let mut note = None;
                if let Some((_, r)) = self.peers.get_mut(&id) {
                    if date >= r.date {
                        r.last = preview(&m);
                        if r.kind == 1 && !m.outgoing() && m.action().is_none() {
                            if let Some(n) = m.sender().and_then(|p| p.name()) {
                                r.last = format!("{}: {}", n.split_whitespace().next().unwrap_or(n), r.last);
                            }
                        }
                        r.time = short_when(date);
                        r.out = m.outgoing();
                        if date > r.date && !m.outgoing() && !open_here {
                            r.unread += 1;
                            // said out loud only when it is of now (not what
                            // piled up while the phone slept) and not muted
                            if !r.muted && m.action().is_none() && now() - date < 90 {
                                note = Some((r.name.clone(), r.last.clone(), id, m.id(), voice_of(&m).is_some()));
                            }
                        }
                        r.date = date;
                    }
                    self.push_chats();
                    if let Some((who, what, chat, mid, voice)) = note {
                        self.ev(Ev::Notify(who, what, chat, mid, voice));
                    }
                } else {
                    // a chat that was not in the list yet
                    self.chats().await;
                }
                if open_here {
                    let group = self.open.as_ref().is_some_and(|o| o.group);
                    self.ev(Ev::Message(id, msg_row(&m, group)));
                    if !m.outgoing() {
                        let _ = self.client.mark_as_read(pr).await;
                    }
                    self.photo(id, &m).await;
                }
            }
            Update::MessageDeleted(d) => {
                if let Some(o) = self.open.as_ref() {
                    // channels say where; the others only which numbers, and
                    // those are shared by every chat that is not a channel
                    let here = match d.channel_id() {
                        Some(c) => o.peer.id.bare_id_unchecked() == c,
                        None => o.peer.id.kind() != grammers_client::session::types::PeerKind::Channel,
                    };
                    if here {
                        self.ev(Ev::Deleted(o.id, d.messages().to_vec()));
                    }
                }
            }
            Update::Raw(r) => match &r.raw {
                tl::enums::Update::MessageReactions(x) => {
                    let pid = match &x.peer {
                        tl::enums::Peer::User(u) => u.user_id,
                        tl::enums::Peer::Chat(c) => c.chat_id,
                        tl::enums::Peer::Channel(c) => c.channel_id,
                    };
                    let mid = x.msg_id;
                    let here = self.open.as_ref().filter(|o| o.peer.id.bare_id() == Some(pid)).map(|o| (o.id, o.group));
                    if let Some((id, group)) = here {
                        if let Some(m) = self.one(mid).await {
                            self.ev(Ev::Message(id, msg_row(&m, group)));
                        }
                    }
                }
                tl::enums::Update::PhoneCall(c) => self.call_update(c.phone_call.clone()).await,
                tl::enums::Update::PhoneCallSignalingData(d) => {
                    if self.call.as_ref().is_some_and(|c| c.id == d.phone_call_id) {
                        if let Some(e) = self.call.as_mut().and_then(|c| c.engine.as_mut()) {
                            e.send(serde_json::json!({ "cmd": "signal", "data": call::b64(&d.data) }));
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    // ---- calls ----

    fn call_ev(&self) {
        let Some(c) = self.call.as_ref() else { return };
        self.ev(Ev::Call(CallInfo {
            chat: c.chat,
            who: c.who.clone(),
            incoming: !c.outgoing,
            state: c.state,
            started: c.started.map(|t| now() - t.elapsed().as_secs() as i64).unwrap_or(0),
            muted: c.muted,
        }));
    }

    fn input(&self) -> Option<tl::enums::InputPhoneCall> {
        let c = self.call.as_ref()?;
        Some(tl::types::InputPhoneCall { id: c.id, access_hash: c.access_hash }.into())
    }

    async fn dh(&self) -> Option<(call::Dh, Vec<u8>)> {
        match self.client.invoke(&tl::functions::messages::GetDhConfig { version: 0, random_length: 256 }).await {
            Ok(tl::enums::messages::DhConfig::Config(c)) => call::Dh::from(c.g, &c.p).map(|d| (d, c.random)),
            Ok(_) => None,
            Err(e) => {
                self.ev(Ev::Error(explain(&e)));
                None
            }
        }
    }

    /// The call is over: the engine stops, the screen says why, then goes
    fn call_end(&mut self, why: &str) {
        if let Some(mut c) = self.call.take() {
            if let Some(e) = c.engine.take() {
                e.stop();
            }
            self.ev(Ev::CallEnd(c.chat, why.to_string()));
        }
    }

    async fn hang_up(&mut self, reason: tl::enums::PhoneCallDiscardReason, why: &str) {
        if let Some(peer) = self.input() {
            let dur = self.call.as_ref().and_then(|c| c.started).map(|t| t.elapsed().as_secs() as i32).unwrap_or(0);
            let _ = self.client.invoke(&tl::functions::phone::DiscardCall { video: false, peer, duration: dur, reason, connection_id: 0 }).await;
        }
        self.call_end(why);
    }

    async fn place_call(&mut self, chat: i64) {
        if self.call.is_some() {
            self.ev(Ev::Toast(tr("You are already in a call")));
            return;
        }
        let Some((peer, row)) = self.peers.get(&chat).cloned().filter(|(_, r)| r.kind == 0) else {
            self.ev(Ev::CallEnd(chat, tr("Could not start the call")));
            return;
        };
        let Some((versions, layer)) = call::engine_versions() else {
            self.ev(Ev::CallEnd(chat, tr("Calls need the call engine: it comes with the next update")));
            return;
        };
        let Some((dh, random)) = self.dh().await else {
            self.ev(Ev::CallEnd(chat, tr("Could not start the call")));
            return;
        };
        let secret = dh.secret(&random);
        let g_a = dh.public(&secret);
        self.call = Some(Live { chat, who: row.name.clone(), outgoing: true, state: 1, versions: versions.clone(), layer, ..Default::default() });
        self.call_ev();
        let req = tl::functions::phone::RequestCall {
            video: false,
            user_id: (&peer).into(),
            random_id: i32::from_le_bytes(call::random256()[..4].try_into().unwrap_or([0; 4])) & 0x7fff_ffff,
            g_a_hash: call::sha256(&g_a),
            protocol: call::protocol(&versions, layer),
        };
        match self.client.invoke(&req).await {
            Ok(tl::enums::phone::PhoneCall::Call(pc)) => {
                let (id, hash) = match &pc.phone_call {
                    tl::enums::PhoneCall::Waiting(w) => (w.id, w.access_hash),
                    tl::enums::PhoneCall::Requested(w) => (w.id, w.access_hash),
                    _ => (0, 0),
                };
                if let Some(c) = self.call.as_mut() {
                    c.id = id;
                    c.access_hash = hash;
                    c.dh = Some(dh);
                    c.secret = Some(secret);
                    c.g_a = g_a;
                    c.rang = Some(std::time::Instant::now());
                }
            }
            Err(e) => {
                let t = e.to_string().to_uppercase();
                let why = if t.contains("USER_PRIVACY_RESTRICTED") {
                    tr("This person does not take calls")
                } else if t.contains("PARTICIPANT_VERSION_OUTDATED") {
                    tr("Their Telegram app is too old for calls")
                } else {
                    explain(&e)
                };
                self.call_end(&why);
            }
        }
    }

    async fn answer(&mut self) {
        let Some(c) = self.call.as_ref() else { return };
        if c.outgoing || c.state != 0 {
            return;
        }
        let Some((versions, layer)) = call::engine_versions() else {
            self.ev(Ev::Toast(tr("Calls need the call engine: it comes with the next update")));
            return;
        };
        let Some((dh, random)) = self.dh().await else { return };
        let secret = dh.secret(&random);
        let g_b = dh.public(&secret);
        let Some(peer) = self.input() else { return };
        if let Some(c) = self.call.as_mut() {
            c.state = 2;
            c.dh = Some(dh);
            c.secret = Some(secret);
            c.versions = versions.clone();
            c.layer = layer;
        }
        self.call_ev();
        if let Err(e) = self.client.invoke(&tl::functions::phone::AcceptCall { peer, g_b, protocol: call::protocol(&versions, layer) }).await {
            let why = explain(&e);
            self.call_end(&why);
        }
    }

    /// Both keys are there: the engine starts with Telegram's servers
    fn start_engine(&mut self, pc: &tl::types::PhoneCall) {
        let tx = self.tx.clone();
        let Some(c) = self.call.as_mut() else { return };
        if c.engine.is_some() {
            return;
        }
        let tl::enums::PhoneCallProtocol::Protocol(p) = &pc.protocol;
        let version = p.library_versions.first().cloned().unwrap_or_default();
        let custom = match &pc.custom_parameters {
            Some(tl::enums::DataJson::Json(d)) => d.data.clone(),
            None => String::new(),
        };
        let Some(mut eng) = call::Engine::start(move |l| {
            let _ = tx.send(Cmd::Engine(l));
        }) else {
            self.call_end(&tr("Calls need the call engine: it comes with the next update"));
            return;
        };
        eng.send(serde_json::json!({
            "cmd": "start", "version": version, "key": call::hex(&c.key), "outgoing": c.outgoing,
            "p2p": pc.p2p_allowed, "max_layer": p.max_layer, "custom": custom, "connections": call::connections(&pc.connections),
        }));
        c.engine = Some(eng);
        c.state = 3;
        self.call_ev();
    }

    async fn call_update(&mut self, pc: tl::enums::PhoneCall) {
        use tl::enums::PhoneCall as P;
        match pc {
            P::Requested(r) => {
                if self.call.is_some() {
                    // already in a call: the other one hears busy
                    let peer = tl::types::InputPhoneCall { id: r.id, access_hash: r.access_hash }.into();
                    let _ = self.client.invoke(&tl::functions::phone::DiscardCall { video: false, peer, duration: 0, reason: tl::enums::PhoneCallDiscardReason::Busy, connection_id: 0 }).await;
                    return;
                }
                let who = self.peers.get(&r.admin_id).map(|(_, x)| x.name.clone()).unwrap_or_else(|| tr("Someone"));
                self.call = Some(Live { id: r.id, access_hash: r.access_hash, chat: r.admin_id, who, outgoing: false, state: 0, g_a_hash: r.g_a_hash.clone(), ..Default::default() });
                if let Some(peer) = self.input() {
                    let _ = self.client.invoke(&tl::functions::phone::ReceivedCall { peer }).await;
                }
                self.call_ev();
            }
            P::Accepted(a) => {
                let ok = self.call.as_ref().is_some_and(|c| c.id == a.id && c.outgoing && c.key.is_empty());
                if !ok {
                    return;
                }
                let (key, g_a, versions, layer) = {
                    let c = self.call.as_ref().unwrap_or_else(|| unreachable!());
                    let (Some(dh), Some(sec)) = (c.dh.as_ref(), c.secret.as_ref()) else { return };
                    if !dh.valid(&a.g_b) {
                        self.hang_up(tl::enums::PhoneCallDiscardReason::Disconnect, &tr("The call could not be secured")).await;
                        return;
                    }
                    (dh.key(&a.g_b, sec), c.g_a.clone(), c.versions.clone(), c.layer)
                };
                let fp = call::fingerprint(&key);
                if let Some(c) = self.call.as_mut() {
                    c.key = key;
                    c.state = 2;
                }
                self.call_ev();
                let Some(peer) = self.input() else { return };
                match self.client.invoke(&tl::functions::phone::ConfirmCall { peer, g_a, key_fingerprint: fp, protocol: call::protocol(&versions, layer) }).await {
                    Ok(tl::enums::phone::PhoneCall::Call(r)) => {
                        if let P::Call(pc) = r.phone_call {
                            self.start_engine(&pc);
                        }
                    }
                    Err(e) => {
                        let why = explain(&e);
                        self.call_end(&why);
                    }
                }
            }
            P::Call(pc) => {
                let Some(c) = self.call.as_ref() else { return };
                if c.id != pc.id || c.engine.is_some() {
                    return;
                }
                if !c.outgoing {
                    // our side of the keys, checked against what was promised
                    let (Some(dh), Some(sec)) = (c.dh.as_ref(), c.secret.as_ref()) else { return };
                    let good = call::sha256(&pc.g_a_or_b) == c.g_a_hash && dh.valid(&pc.g_a_or_b);
                    let key = dh.key(&pc.g_a_or_b, sec);
                    if !good || call::fingerprint(&key) != pc.key_fingerprint {
                        self.hang_up(tl::enums::PhoneCallDiscardReason::Disconnect, &tr("The call could not be secured")).await;
                        return;
                    }
                    if let Some(c) = self.call.as_mut() {
                        c.key = key;
                    }
                }
                if self.call.as_ref().is_some_and(|c| !c.key.is_empty()) {
                    self.start_engine(&pc);
                }
            }
            P::Discarded(d) => {
                if self.call.as_ref().is_some_and(|c| c.id == d.id) {
                    let missed = self.call.as_ref().is_some_and(|c| !c.outgoing && c.state == 0);
                    let why = match d.reason {
                        Some(tl::enums::PhoneCallDiscardReason::Busy) => tr("Busy"),
                        Some(tl::enums::PhoneCallDiscardReason::Missed) => tr("No answer"),
                        _ => tr("Call ended"),
                    };
                    if missed {
                        let (who, chat) = self.call.as_ref().map(|c| (c.who.clone(), c.chat)).unwrap_or_default();
                        self.ev(Ev::Notify(who, tr("Missed Telegram call"), chat, 0, false));
                    }
                    self.call_end(&why);
                }
            }
            _ => {}
        }
    }

    /// A line from the engine
    async fn engine_line(&mut self, l: String) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&l) else { return };
        match v.get("ev").and_then(|x| x.as_str()).unwrap_or("") {
            "signal" => {
                let data = call::unb64(v.get("data").and_then(|x| x.as_str()).unwrap_or(""));
                if let Some(peer) = self.input() {
                    let _ = self.client.invoke(&tl::functions::phone::SendSignalingData { peer, data }).await;
                }
            }
            "state" => {
                let s = v.get("s").and_then(|x| x.as_str()).unwrap_or("");
                let Some(c) = self.call.as_mut() else { return };
                match s {
                    "connected" => {
                        c.state = 4;
                        if c.started.is_none() {
                            c.started = Some(std::time::Instant::now());
                        }
                    }
                    "reconnecting" => c.state = 5,
                    "failed" => {
                        self.hang_up(tl::enums::PhoneCallDiscardReason::Disconnect, &tr("The connection was lost")).await;
                        return;
                    }
                    _ => {}
                }
                self.call_ev();
            }
            "stopped" | "error" => {
                if self.call.as_ref().is_some_and(|c| c.engine.is_some()) {
                    let why = if v.get("ev").and_then(|x| x.as_str()) == Some("error") { tr("The call engine stopped") } else { tr("Call ended") };
                    self.hang_up(tl::enums::PhoneCallDiscardReason::Disconnect, &why).await;
                }
            }
            _ => {}
        }
    }

    /// A message into the open chat; it shows up there and in the list
    async fn post(&mut self, msg: InputMessage) -> bool {
        let Some(o) = self.open.as_ref() else { return false };
        let (id, peer, group) = (o.id, o.peer, o.group);
        match self.client.send_message(peer, msg).await {
            Ok(m) => {
                self.ev(Ev::Message(id, msg_row(&m, group)));
                if let Some((_, r)) = self.peers.get_mut(&id) {
                    r.last = preview(&m);
                    r.date = m.date().as_second();
                    r.time = short_when(r.date);
                    r.out = true;
                }
                self.push_chats();
                self.ev(Ev::Sent);
                self.photo(id, &m).await;
                true
            }
            Err(e) => {
                self.ev(Ev::Error(explain(&e)));
                false
            }
        }
    }

    /// Put my reaction on a message, or take it away, then show it as it is now
    async fn react(&mut self, mid: i32, emoji: String) {
        let Some(o) = self.open.as_ref() else { return };
        let (peer, id, group) = (o.peer, o.id, o.group);
        let r = if emoji.is_empty() { self.client.send_reactions(peer, mid, Vec::<tl::enums::Reaction>::new()).await } else { self.client.send_reactions(peer, mid, emoji.as_str()).await };
        if let Err(e) = r {
            self.ev(Ev::Error(explain(&e)));
            return;
        }
        if let Some(m) = self.one(mid).await {
            self.ev(Ev::Message(id, msg_row(&m, group)));
        }
    }

    /// Who a chat is: name, @name or phone, bio or description, members, the big photo
    async fn profile(&mut self, id: i64) {
        let mine = id == 0;
        let peer = if mine {
            match self.client.get_me().await {
                Ok(me) => Peer::User(me),
                Err(e) => {
                    self.ev(Ev::Error(explain(&e)));
                    return;
                }
            }
        } else {
            let Some((pr, _)) = self.peers.get(&id).or_else(|| self.people.get(&id)).cloned() else { return };
            match self.client.resolve_peer(pr).await {
                Ok(p) => p,
                Err(e) => {
                    self.ev(Ev::Error(explain(&e)));
                    return;
                }
            }
        };
        let mut info = ProfileInfo { id, mine, name: peer.name().unwrap_or("").to_string(), ..Default::default() };
        let user_name = peer.usernames().first().map(|u| format!("@{u}"));
        let pr = peer.to_ref().await.ok().flatten();
        match (&peer, pr) {
            (Peer::User(u), Some(pr)) => {
                let phone = u.phone().map(|p| format!("+{p}"));
                info.sub = [user_name.clone(), phone].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                if let Ok(tl::enums::users::UserFull::Full(f)) = self.client.invoke(&tl::functions::users::GetFullUser { id: pr.into() }).await {
                    let tl::enums::UserFull::Full(full) = f.full_user;
                    info.about = full.about.unwrap_or_default();
                    info.blocked = full.blocked;
                }
            }
            (Peer::Channel(_), Some(pr)) | (Peer::Group(_), Some(pr)) if pr.id.kind() == grammers_client::session::types::PeerKind::Channel => {
                if let Ok(tl::enums::messages::ChatFull::Full(f)) = self.client.invoke(&tl::functions::channels::GetFullChannel { channel: pr.into() }).await {
                    if let tl::enums::ChatFull::ChannelFull(c) = f.full_chat {
                        info.about = c.about;
                        let n = c.participants_count.unwrap_or(0);
                        let members = if matches!(peer, Peer::Channel(_)) { trf("%1 subscribers", &[&n.to_string()]) } else { trf("%1 members", &[&n.to_string()]) };
                        info.sub = [user_name.clone(), (n > 0).then_some(members)].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                    }
                }
            }
            (Peer::Group(_), Some(pr)) => {
                if let Ok(tl::enums::messages::ChatFull::Full(f)) = self.client.invoke(&tl::functions::messages::GetFullChat { chat_id: pr.id.bare_id().unwrap_or(0) }).await {
                    if let tl::enums::ChatFull::Full(c) = f.full_chat {
                        info.about = c.about;
                        if let tl::enums::ChatParticipants::Participants(p) = c.participants {
                            info.sub = trf("%1 members", &[&p.participants.len().to_string()]);
                        }
                    }
                }
            }
            _ => {}
        }
        self.ev(Ev::Profile(info.clone()));
        // then the big photo, when there is one
        if let Some(pid) = photo_id(&peer) {
            let dir = data_dir().join("avatars");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("{}_{pid}_big.jpg", if mine { 0 } else { id }));
            if !path.exists() {
                if let Ok(Some(ph)) = peer.photo(true).await {
                    let tmp = path.with_extension("part");
                    if self.client.download_media(&ph, &tmp).await.is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
            }
            if path.exists() {
                info.photo = path.to_string_lossy().to_string();
                self.ev(Ev::Profile(info));
            }
        }
    }

    /// My small photo, for the chats screen
    async fn my_avatar(&mut self) {
        let Ok(me) = self.client.get_me().await else { return };
        fetch_avatars(self.client.clone(), vec![(0, Peer::User(me))], self.tx.clone());
    }

    /// A picture of the phone becomes my profile photo
    async fn set_photo(&mut self, path: String) {
        self.ev(Ev::Status(tr("Changing the profile photo")));
        let up = match self.client.upload_file(&path).await {
            Ok(u) => u,
            Err(e) => {
                self.ev(Ev::Status(String::new()));
                self.ev(Ev::Error(trf("Could not read %1: %2", &[&file_name(&path), &e.to_string()])));
                return;
            }
        };
        let r = self
            .client
            .invoke(&tl::functions::photos::UploadProfilePhoto { fallback: false, bot: None, file: Some(up.raw), video: None, video_start_ts: None, video_emoji_markup: None })
            .await;
        self.ev(Ev::Status(String::new()));
        match r {
            Ok(_) => {
                self.ev(Ev::Toast(tr("Profile photo changed")));
                self.my_avatar().await;
                self.profile(0).await;
            }
            Err(e) => self.ev(Ev::Error(explain(&e))),
        }
    }

    async fn one(&self, mid: i32) -> Option<Message> {
        let o = self.open.as_ref()?;
        match self.client.get_messages_by_id(o.peer, &[mid]).await {
            Ok(mut v) => v.pop().flatten(),
            Err(e) => {
                self.ev(Ev::Error(explain(&e)));
                None
            }
        }
    }

    /// A bot's button: a callback asks the bot, a link opens, a keyboard
    /// button writes its text
    async fn button(&mut self, mid: i32, row: usize, col: usize) {
        let Some(m) = self.one(mid).await else { return };
        let Some(o) = self.open.as_ref() else { return };
        let peer = o.peer;
        match m.reply_markup() {
            Some(tl::enums::ReplyMarkup::ReplyInlineMarkup(k)) => {
                let Some(tl::enums::KeyboardInlineButtonRow::Row(r)) = k.rows.get(row) else { return };
                let Some(tl::enums::KeyboardInlineButton::Button(b)) = r.buttons.get(col) else { return };
                use tl::enums::InlineButtonType as T;
                match &b.r#type {
                    T::Callback(c) => {
                        if c.requires_password {
                            self.ev(Ev::Toast(tr("This button needs the account password: use the official app")));
                            return;
                        }
                        let req = tl::functions::messages::GetBotCallbackAnswer { game: false, peer: (&peer).into(), msg_id: mid, data: Some(c.data.clone()), password: None };
                        match self.client.invoke(&req).await {
                            Ok(tl::enums::messages::BotCallbackAnswer::Answer(a)) => {
                                if let Some(u) = a.url.filter(|u| !u.is_empty()) {
                                    self.ev(Ev::Url(u));
                                }
                                if let Some(t) = a.message.filter(|t| !t.is_empty()) {
                                    self.ev(if a.alert { Ev::Alert(t) } else { Ev::Toast(t) });
                                }
                            }
                            Err(e) => {
                                // a bot that does not answer in time is no fault of the user
                                if !e.to_string().to_uppercase().contains("TIMEOUT") {
                                    self.ev(Ev::Error(explain(&e)));
                                }
                            }
                        }
                    }
                    T::Url(u) => self.ev(Ev::Url(u.url.clone())),
                    T::UrlAuth(u) => self.ev(Ev::Url(u.url.clone())),
                    T::WebView(u) => self.ev(Ev::Url(u.url.clone())),
                    T::Copy(c) => {
                        self.ev(Ev::Copy(c.copy_text.clone()));
                        self.ev(Ev::Toast(tr("Copied")));
                    }
                    T::SwitchInline(_) | T::Game | T::Buy => self.ev(Ev::Toast(tr("This button works only in the official app for now"))),
                    _ => {}
                }
            }
            Some(tl::enums::ReplyMarkup::ReplyKeyboardMarkup(k)) => {
                let Some(tl::enums::KeyboardButtonRow::Row(r)) = k.rows.get(row) else { return };
                let Some(tl::enums::KeyboardButton::Button(b)) = r.buttons.get(col) else { return };
                match b.r#type {
                    tl::enums::ButtonType::Default => {
                        let msg = InputMessage::new().text(b.text.as_str());
                        self.post(msg).await;
                    }
                    _ => self.ev(Ev::Toast(tr("This button works only in the official app for now"))),
                }
            }
            _ => {}
        }
    }

    /// The file of a message into Downloads
    async fn download(&mut self, mid: i32) {
        let Some(m) = self.one(mid).await else { return };
        let name = match m.media() {
            Some(Media::Document(d)) => d.name().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| {
                let ext = d.mime_type().and_then(|t| t.split('/').nth(1)).unwrap_or("bin").to_string();
                format!("telegram-{mid}.{ext}")
            }),
            Some(Media::Photo(_)) => format!("telegram-{mid}.jpg"),
            _ => return,
        };
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
        let dir = home.join("Downloads");
        let _ = std::fs::create_dir_all(&dir);
        let path = free_name(&dir, &name);
        self.ev(Ev::Status(trf("Saving %1", &[&name])));
        let part = dir.join(format!(".{}.part", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        match m.download_media(&part).await {
            Ok(true) => {
                let _ = std::fs::rename(&part, &path);
                self.ev(Ev::Saved(path.to_string_lossy().to_string()));
            }
            Ok(false) => self.ev(Ev::Toast(tr("Nothing to save in this message"))),
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                self.ev(Ev::Error(trf("Could not save it: %1", &[&e.to_string()])));
            }
        }
        self.ev(Ev::Status(String::new()));
    }

    /// The sound of a voice message, kept in the app's folder
    async fn fetch(&mut self, mid: i32) {
        let Some(o) = self.open.as_ref() else { return };
        let dir = data_dir().join("voice");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{}-{mid}.ogg", o.id));
        if !path.exists() {
            let part = dir.join(format!("{}-{mid}.part", o.id));
            let Some(m) = self.one(mid).await else { return };
            if !m.download_media(&part).await.unwrap_or(false) {
                let _ = std::fs::remove_file(&part);
                self.ev(Ev::Toast(tr("Could not load the voice message")));
                return;
            }
            let _ = std::fs::rename(&part, &path);
        }
        self.ev(Ev::Ready(mid, path.to_string_lossy().to_string()));
    }

    fn person(&mut self, u: grammers_client::peer::User, how: String) -> Option<ChatRow> {
        let auth = match &u.raw {
            tl::enums::User::User(x) if !x.min => x.access_hash.map(grammers_client::session::types::PeerAuth::from_hash),
            _ => None,
        }?;
        let pr = PeerRef { id: u.id(), auth };
        let name = u.full_name();
        let row = ChatRow {
            id: chat_id(&pr),
            name: if name.trim().is_empty() { tr("Deleted account") } else { name },
            last: how,
            kind: if u.is_bot() { 3 } else { 0 },
            ..Default::default()
        };
        self.people.insert(row.id, (pr, row.clone()));
        Some(row)
    }

    async fn contacts(&mut self) {
        match self.client.invoke(&tl::functions::contacts::GetContacts { hash: 0 }).await {
            Ok(tl::enums::contacts::Contacts::Contacts(c)) => {
                let mut rows = Vec::new();
                for u in c.users {
                    let u = grammers_client::peer::User::from_raw(&self.client, u);
                    let how = match (u.username(), u.phone()) {
                        (Some(n), _) => format!("@{n}"),
                        (_, Some(p)) => format!("+{p}"),
                        _ => String::new(),
                    };
                    if let Some(r) = self.person(u, how) {
                        rows.push(r);
                    }
                }
                rows.sort_by_key(|r| r.name.to_lowercase());
                self.ev(Ev::Contacts(rows));
            }
            Ok(_) => self.ev(Ev::Contacts(Vec::new())),
            Err(e) => self.ev(Ev::Error(explain(&e))),
        }
    }

    /// A public @name: a person, a bot, a group or a channel
    async fn find(&mut self, name: &str) {
        let name = name.trim().trim_start_matches("https://").trim_start_matches("t.me/").trim_start_matches('@').to_string();
        if name.len() < 4 {
            self.ev(Ev::Toast(tr("Write at least 4 letters of the @name")));
            return;
        }
        self.ev(Ev::Status(trf("Looking for @%1", &[&name])));
        let nobody = trf("Nobody is called @%1 on Telegram", &[&name]);
        match self.client.resolve_username(&name).await {
            Ok(Some(p)) => {
                let row = match p {
                    Peer::User(u) => self.person(u, format!("@{name}")),
                    other => match other.to_ref().await {
                        Ok(Some(pr)) => {
                            let row = ChatRow { id: chat_id(&pr), name: other.name().unwrap_or(&name).to_string(), last: format!("@{name}"), kind: chat_kind(&other), ..Default::default() };
                            self.people.insert(row.id, (pr, row.clone()));
                            Some(row)
                        }
                        _ => None,
                    },
                };
                match row {
                    Some(r) => self.ev(Ev::Contacts(vec![r])),
                    None => self.ev(Ev::Toast(trf("@%1 cannot be opened", &[&name]))),
                }
            }
            Ok(None) => self.ev(Ev::Toast(nobody)),
            Err(e) => {
                let t = e.to_string().to_uppercase();
                if t.contains("USERNAME_NOT_OCCUPIED") || t.contains("USERNAME_INVALID") {
                    self.ev(Ev::Toast(nobody));
                } else {
                    self.ev(Ev::Error(explain(&e)));
                }
            }
        }
        self.ev(Ev::Status(String::new()));
    }

    async fn signed_in(&mut self) {
        self.token = None;
        self.pass = None;
        self.session.save();
        if let Ok(me) = self.client.get_me().await {
            self.ev(Ev::Me(me.full_name()));
        }
        self.ev(Ev::Auth(4, String::new()));
        self.chats().await;
        self.my_avatar().await;
    }

    /// true: the account was signed out, the worker starts again
    async fn cmd(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Api(..) => {}
            Cmd::Phone(p) => {
                let phone: String = p.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
                if phone.trim_start_matches('+').len() < 7 {
                    self.ev(Ev::Error(tr("Write your phone number with the country code, like +39 333 1234567")));
                    return false;
                }
                self.ev(Ev::Busy(true));
                match self.client.request_login_code(&phone, &self.hash).await {
                    Ok(t) => {
                        self.token = Some(t);
                        self.ev(Ev::Auth(2, phone));
                    }
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
                self.ev(Ev::Busy(false));
            }
            Cmd::Code(code) => {
                let Some(t) = self.token.as_ref() else {
                    self.ev(Ev::Auth(1, String::new()));
                    return false;
                };
                let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
                self.ev(Ev::Busy(true));
                match self.client.sign_in(t, &code).await {
                    Ok(_) => self.signed_in().await,
                    Err(SignInError::PasswordRequired(p)) => {
                        let hint = p.hint().unwrap_or("").to_string();
                        self.pass = Some(p);
                        self.ev(Ev::Auth(3, hint));
                    }
                    Err(SignInError::InvalidCode) => self.ev(Ev::Error(tr("The code is not right"))),
                    Err(SignInError::SignUpRequired) => self.ev(Ev::Error(tr("This number has no Telegram account yet. Make one with the official app first"))),
                    Err(SignInError::InvalidPassword(_)) => self.ev(Ev::Error(tr("The password is not right"))),
                    Err(SignInError::Other(e)) => self.ev(Ev::Error(explain(&e))),
                    #[allow(unreachable_patterns)]
                    Err(e) => self.ev(Ev::Error(e.to_string())),
                }
                self.ev(Ev::Busy(false));
            }
            Cmd::Password(pw) => {
                let Some(p) = self.pass.take() else { return false };
                self.ev(Ev::Busy(true));
                match self.client.check_password(p, pw.as_bytes()).await {
                    Ok(_) => self.signed_in().await,
                    Err(SignInError::InvalidPassword(p)) => {
                        self.pass = Some(p);
                        self.ev(Ev::Error(tr("The password is not right")));
                    }
                    Err(SignInError::Other(e)) => self.ev(Ev::Error(explain(&e))),
                    Err(e) => self.ev(Ev::Error(e.to_string())),
                }
                self.ev(Ev::Busy(false));
            }
            Cmd::Back => {
                self.token = None;
                self.pass = None;
                self.ev(Ev::Auth(1, String::new()));
            }
            Cmd::Chats => self.chats().await,
            Cmd::Open(id) => {
                let Some((peer, row)) = self.peers.get(&id).cloned() else { return false };
                self.open = Some(Open { id, peer, group: row.kind == 1, oldest: 0 });
                self.history(false).await;
            }
            Cmd::Close => self.open = None,
            Cmd::Older => self.history(true).await,
            Cmd::Send(text, reply) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    return false;
                }
                let msg = InputMessage::new().text(text.as_str()).reply_to((reply > 0).then_some(reply));
                self.post(msg).await;
            }
            Cmd::SendFiles(paths, caption) => {
                let total = paths.len();
                for (i, path) in paths.iter().enumerate() {
                    self.ev(Ev::Status(if total > 1 { trf("Sending %1 of %2", &[&(i + 1).to_string(), &total.to_string()]) } else { tr("Sending") }));
                    let up = match self.client.upload_file(path).await {
                        Ok(u) => u,
                        Err(e) => {
                            self.ev(Ev::Error(trf("Could not read %1: %2", &[&file_name(path), &e.to_string()])));
                            continue;
                        }
                    };
                    let cap = if i == 0 { caption.trim() } else { "" };
                    let msg = InputMessage::new().text(cap);
                    let msg = if is_picture(path) { msg.photo(up) } else { msg.document(up) };
                    if !self.post(msg).await {
                        break;
                    }
                }
                self.ev(Ev::Status(String::new()));
            }
            Cmd::Voice(path, secs, wave) => {
                self.ev(Ev::Status(tr("Sending")));
                match self.client.upload_file(&path).await {
                    Ok(up) => {
                        let msg = InputMessage::new().text("").document(up).mime_type("audio/ogg").attribute(Attribute::Voice { duration: std::time::Duration::from_secs(secs.max(1) as u64), waveform: Some(wave) });
                        self.post(msg).await;
                    }
                    Err(e) => self.ev(Ev::Error(trf("Could not read the recording: %1", &[&e.to_string()]))),
                }
                let _ = std::fs::remove_file(&path);
                self.ev(Ev::Status(String::new()));
            }
            Cmd::Delete(ids) => {
                let Some(o) = self.open.as_ref() else { return false };
                let (id, peer) = (o.id, o.peer);
                match self.client.delete_messages(peer, &ids).await {
                    Ok(_) => self.ev(Ev::Deleted(id, ids)),
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::Forward(ids, to) => {
                let Some(o) = self.open.as_ref() else { return false };
                let from = o.peer;
                let Some((dest, row)) = self.peers.get(&to).cloned() else { return false };
                match self.client.forward_messages(dest, &ids, from).await {
                    Ok(_) => self.ev(Ev::Toast(trf("Forwarded to %1", &[&row.name]))),
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::Button(mid, row, col) => self.button(mid, row.max(0) as usize, col.max(0) as usize).await,
            Cmd::Download(mid) => self.download(mid).await,
            Cmd::Fetch(mid) => self.fetch(mid).await,
            Cmd::Contacts => self.contacts().await,
            Cmd::Find(name) => self.find(&name).await,
            Cmd::Call(chat) => self.place_call(chat).await,
            Cmd::Answer => self.answer().await,
            Cmd::Hangup => {
                let (out, ringing) = self.call.as_ref().map(|c| (c.outgoing, c.state <= 1)).unwrap_or((false, false));
                let reason = if ringing && !out { tl::enums::PhoneCallDiscardReason::Busy } else if ringing { tl::enums::PhoneCallDiscardReason::Missed } else { tl::enums::PhoneCallDiscardReason::Hangup };
                self.hang_up(reason, &tr("Call ended")).await;
            }
            Cmd::Mute(on) => {
                if let Some(c) = self.call.as_mut() {
                    c.muted = on;
                    if let Some(e) = c.engine.as_mut() {
                        e.send(serde_json::json!({ "cmd": "mute", "on": on }));
                    }
                }
                self.call_ev();
            }
            Cmd::Engine(l) => self.engine_line(l).await,
            Cmd::React(mid, e) => self.react(mid, e).await,
            Cmd::Watch(mid) => {
                let Some(chat) = self.open.as_ref().map(|o| o.id) else { return false };
                let Some(m) = self.one(mid).await else { return false };
                let (kind, _) = playable(&m);
                let (ext, title) = match m.media() {
                    Some(Media::Document(d)) => {
                        let name = d.name().unwrap_or("").to_string();
                        let ext = std::path::Path::new(&name).extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| if kind == 3 { "mp3".into() } else { "mp4".into() });
                        let title = match (d.performer(), d.audio_title()) {
                            (Some(p), Some(t)) => format!("{p} · {t}"),
                            (_, Some(t)) => t.to_string(),
                            _ => name,
                        };
                        (ext, title)
                    }
                    _ => return false,
                };
                let dir = data_dir().join("media");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(format!("{chat}-{mid}.{ext}"));
                if !path.exists() {
                    self.ev(Ev::Status(if kind == 3 { tr("Loading the music") } else { tr("Loading the video") }));
                    let part = dir.join(format!("{chat}-{mid}.part"));
                    let ok = m.download_media(&part).await.unwrap_or(false);
                    self.ev(Ev::Status(String::new()));
                    if !ok {
                        let _ = std::fs::remove_file(&part);
                        self.ev(Ev::Toast(tr("Could not load it")));
                        return false;
                    }
                    let _ = std::fs::rename(&part, &path);
                }
                self.ev(Ev::Media(mid, path.to_string_lossy().to_string(), kind, title));
            }
            Cmd::MuteChat(chat, on) => {
                let Some((peer, _)) = self.peers.get(&chat).cloned() else { return false };
                let r = self
                    .client
                    .invoke(&tl::functions::account::UpdateNotifySettings {
                        peer: tl::types::InputNotifyPeer { peer: peer.into() }.into(),
                        settings: tl::types::InputPeerNotifySettings { show_previews: None, silent: None, mute_until: Some(if on { i32::MAX } else { 0 }), sound: None, stories_muted: None, stories_hide_sender: None, stories_sound: None }.into(),
                    })
                    .await;
                match r {
                    Ok(_) => {
                        if let Some((_, row)) = self.peers.get_mut(&chat) {
                            row.muted = on;
                        }
                        self.push_chats();
                        self.ev(Ev::Toast(if on { tr("Notifications off for this chat") } else { tr("Notifications on for this chat") }));
                    }
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::Block(chat, on) => {
                let Some((peer, _)) = self.peers.get(&chat).or_else(|| self.people.get(&chat)).cloned() else { return false };
                let r = if on {
                    self.client.invoke(&tl::functions::contacts::Block { my_stories_from: false, id: peer.into() }).await
                } else {
                    self.client.invoke(&tl::functions::contacts::Unblock { my_stories_from: false, id: peer.into() }).await
                };
                match r {
                    Ok(_) => {
                        self.ev(Ev::Toast(if on { tr("Blocked") } else { tr("Unblocked") }));
                        self.profile(chat).await;
                    }
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::Clear(chat) => {
                let Some((peer, _)) = self.peers.get(&chat).cloned() else { return false };
                let r = self.client.invoke(&tl::functions::messages::DeleteHistory { just_clear: true, revoke: false, peer: peer.into(), max_id: 0, min_date: None, max_date: None }).await;
                match r {
                    Ok(_) => {
                        if self.open.as_ref().is_some_and(|o| o.id == chat) {
                            self.history(false).await;
                        }
                        self.ev(Ev::Toast(tr("Chat cleared")));
                    }
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::Leave(chat) => {
                let Some((peer, _)) = self.peers.get(&chat).cloned() else { return false };
                match self.client.delete_dialog(peer).await {
                    Ok(_) => {
                        self.peers.remove(&chat);
                        if self.open.as_ref().is_some_and(|o| o.id == chat) {
                            self.open = None;
                        }
                        self.push_chats();
                        self.ev(Ev::Left(chat));
                    }
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::SendTo(chat, text, reply) => {
                let Some((peer, _)) = self.peers.get(&chat).cloned() else { return false };
                let msg = InputMessage::new().text(text.trim()).reply_to((reply > 0).then_some(reply));
                match self.client.send_message(peer, msg).await {
                    Ok(_) => {
                        let _ = self.client.mark_as_read(peer).await;
                        if let Some((_, r)) = self.peers.get_mut(&chat) {
                            r.unread = 0;
                        }
                        self.push_chats();
                        self.ev(Ev::Toast(tr("Sent")));
                    }
                    Err(e) => self.ev(Ev::Error(explain(&e))),
                }
            }
            Cmd::Listen(chat, mid) => {
                let Some((peer, _)) = self.peers.get(&chat).cloned() else { return false };
                let dir = data_dir().join("voice");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(format!("{chat}-{mid}.ogg"));
                if !path.exists() {
                    let part = dir.join(format!("{chat}-{mid}.part"));
                    let m = self.client.get_messages_by_id(peer, &[mid]).await.ok().and_then(|mut v| v.pop().flatten());
                    let ok = match m {
                        Some(m) => m.download_media(&part).await.unwrap_or(false),
                        None => false,
                    };
                    if !ok {
                        let _ = std::fs::remove_file(&part);
                        self.ev(Ev::Toast(tr("Could not load the voice message")));
                        return false;
                    }
                    let _ = std::fs::rename(&part, &path);
                }
                self.ev(Ev::Play(path.to_string_lossy().to_string()));
            }
            Cmd::Profile(id) => self.profile(id).await,
            Cmd::SetPhoto(p) => self.set_photo(p).await,
            Cmd::AvatarDone(id, path) => self.ev(Ev::Avatar(id, path)),
            Cmd::OpenName(name) => {
                self.find(&name).await;
                // the one just found is the newest of the people
                let n = name.trim_start_matches('@').to_lowercase();
                let hit = self.people.iter().find(|(_, (_, r))| r.last.to_lowercase() == format!("@{n}")).map(|(id, p)| (*id, p.clone()));
                if let Some((id, p)) = hit {
                    if !self.peers.contains_key(&id) {
                        self.peers.insert(id, p);
                        self.push_chats();
                    }
                    self.ev(Ev::Opened(id));
                }
            }
            Cmd::OpenUser(uid) => {
                if !self.peers.contains_key(&uid) {
                    let Some(p) = self.people.get(&uid).cloned() else { return false };
                    self.peers.insert(uid, p);
                    self.push_chats();
                }
                self.ev(Ev::Opened(uid));
            }
            Cmd::Logout => {
                let _ = self.client.sign_out().await;
                self.session.forget();
                let _ = std::fs::remove_dir_all(data_dir().join("photos"));
                return true;
            }
        }
        false
    }
}

fn file_name(p: &str) -> String {
    std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

fn subtitle(r: &ChatRow) -> String {
    match r.kind {
        1 => tr("Group"),
        2 => tr("Channel"),
        3 => tr("Bot"),
        4 => tr("your own notes and files"),
        _ => String::new(),
    }
}

async fn run(mut rx: mpsc::UnboundedReceiver<Cmd>, tx: mpsc::UnboundedSender<Cmd>, mut send: Box<dyn Fn(Ev) + Send>) {
    loop {
        // the app's key first: without it Telegram answers nothing
        let (api_id, hash) = loop {
            if let Some(k) = api_key() {
                break k;
            }
            send(Ev::Auth(0, String::new()));
            match rx.recv().await {
                Some(Cmd::Api(id, hash)) if id > 0 && hash.trim().len() >= 8 => {
                    let _ = std::fs::create_dir_all(data_dir());
                    let _ = std::fs::write(api_file(), serde_json::json!({ "id": id, "hash": hash.trim() }).to_string());
                }
                Some(Cmd::Api(..)) => send(Ev::Error(tr("Both come from my.telegram.org: a number and a long code"))),
                Some(_) => {}
                None => return,
            }
        };
        let session = Arc::new(FileSession::open(data_dir().join("session.json")));
        let params = ConnectionParams {
            device_model: std::fs::read_to_string("/proc/device-tree/model").map(|m| m.trim_end_matches('\0').trim().to_string()).ok().filter(|m| !m.is_empty()).unwrap_or_else(|| "Cheip OS device".into()),
            system_version: "Cheip OS".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            ..Default::default()
        };
        let SenderPool { runner, updates, handle } = SenderPool::with_configuration(Arc::clone(&session), api_id, params);
        let client = Client::new(handle);
        let pool = tokio::spawn(runner.run());
        let mut w = Worker { client: client.clone(), session: Arc::clone(&session), hash, send, token: None, pass: None, peers: HashMap::new(), people: HashMap::new(), open: None, call: None, tx: tx.clone() };

        w.ev(Ev::Busy(true));
        let authed = loop {
            match client.is_authorized().await {
                Ok(a) => break a,
                Err(e) => {
                    // no network at start: say so and try again in a while
                    w.ev(Ev::Error(explain(&e)));
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            }
        };
        w.ev(Ev::Busy(false));
        let mut updates = Some(updates);
        let mut stream = None;
        if authed {
            w.signed_in().await;
        } else {
            w.ev(Ev::Auth(1, String::new()));
        }
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
        let mut saves = 0u32;
        let out = loop {
            // updates start once the account is in
            if stream.is_none() && w.token.is_none() && w.pass.is_none() && !w.peers.is_empty() {
                if let Some(u) = updates.take() {
                    match client.stream_updates(u, UpdatesConfiguration { catch_up: false }).await {
                        Ok(s) => stream = Some(s),
                        Err(e) => w.ev(Ev::Error(format!("Telegram: {e}"))),
                    }
                }
            }
            tokio::select! {
                c = rx.recv() => match c {
                    Some(c) => {
                        if w.cmd(c).await {
                            break true;
                        }
                    }
                    None => break false,
                },
                u = async { match stream.as_mut() { Some(s) => s.next().await, None => std::future::pending().await } } => match u {
                    Ok(u) => w.update(u).await,
                    Err(e) => {
                        w.ev(Ev::Error(explain(&e)));
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    }
                },
                _ = tick.tick() => {
                    saves += 1;
                    if saves % 4 == 0 {
                        session.save();
                    }
                    // nobody answered in 45 seconds
                    if w.call.as_ref().is_some_and(|c| c.outgoing && c.state == 1 && c.rang.is_some_and(|t| t.elapsed().as_secs() >= 45)) {
                        w.hang_up(tl::enums::PhoneCallDiscardReason::Missed, &tr("No answer")).await;
                    }
                }
            }
        };
        session.save();
        client.disconnect();
        pool.abort();
        send = w.send;
        if !out {
            return;
        }
        send(Ev::Chats(Vec::new()));
    }
}

/// Starts the Telegram thread. `send` is called from that thread
pub fn start(send: impl Fn(Ev) + Send + 'static) -> mpsc::UnboundedSender<Cmd> {
    let (tx, rx) = mpsc::unbounded_channel();
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                send(Ev::Error(trf("Could not start: %1", &[&e.to_string()])));
                return;
            }
        };
        rt.block_on(run(rx, tx2, Box::new(send)));
    });
    tx
}
