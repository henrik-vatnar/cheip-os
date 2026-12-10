//! Mail: IMAP to read and SMTP to send, straight to the mail server over
//! TLS (rustls, the same one the rest of the shell uses). No other service
//! in between, no background checks: the app talks to the server only while
//! it is open. The account lives in ~/.local/share/cheip-mail/account.json
//! (readable by the owner only)
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
pub struct Account {
    pub email: String,
    pub name: String,
    pub user: String,
    pub pass: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
}

/// Known providers: (imap host, port, smtp host, port, note shown at setup)
pub fn preset(email: &str) -> Option<(&'static str, u16, &'static str, u16)> {
    let dom = email.rsplit('@').next().unwrap_or("").to_lowercase();
    Some(match dom.as_str() {
        "gmail.com" | "googlemail.com" => ("imap.gmail.com", 993, "smtp.gmail.com", 465),
        "libero.it" | "inwind.it" | "iol.it" | "blu.it" | "giallo.it" => ("imapmail.libero.it", 993, "smtp.libero.it", 465),
        "virgilio.it" | "alice.it" | "tim.it" | "tin.it" => ("in.virgilio.it", 993, "out.virgilio.it", 465),
        "tiscali.it" => ("imap.tiscali.it", 993, "smtp.tiscali.it", 465),
        "aruba.it" | "pec.it" => ("imaps.aruba.it", 993, "smtps.aruba.it", 465),
        "icloud.com" | "me.com" | "mac.com" => ("imap.mail.me.com", 993, "smtp.mail.me.com", 587),
        "yahoo.com" | "yahoo.it" | "ymail.com" => ("imap.mail.yahoo.com", 993, "smtp.mail.yahoo.com", 465),
        "gmx.com" | "gmx.net" | "gmx.de" | "gmx.it" => ("imap.gmx.com", 993, "mail.gmx.com", 465),
        "zoho.com" | "zohomail.eu" => ("imap.zoho.com", 993, "smtp.zoho.com", 465),
        "proton.me" | "protonmail.com" => return None,
        "fastmail.com" => ("imap.fastmail.com", 993, "smtp.fastmail.com", 465),
        "yandex.com" | "yandex.ru" => ("imap.yandex.com", 993, "smtp.yandex.com", 465),
        "mail.ru" => ("imap.mail.ru", 993, "smtp.mail.ru", 465),
        _ => return None,
    })
}

/// Microsoft mail turned password logins off: it needs its own sign-in
pub fn is_microsoft(email: &str) -> bool {
    let dom = email.rsplit('@').next().unwrap_or("").to_lowercase();
    dom.starts_with("outlook.") || dom.starts_with("hotmail.") || dom.starts_with("live.") || dom == "msn.com"
}

pub fn is_gmail(acc: &Account) -> bool {
    acc.imap_host.ends_with("gmail.com")
}

fn dir() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".local/share/cheip-mail"))
}

pub fn cache_dir() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::PathBuf::from(home).join(".cache/cheip-mail"))
}

/// The account, with its password out of the vault. None while the vault
/// is still locked (the phone has not been unlocked since it started)
pub fn load_account() -> Option<Account> {
    let f = dir()?.join("account.json");
    let mut a: Account = serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()?;
    if a.pass.is_empty() {
        a.pass = crate::vault::get("mail")?;
    } else if crate::vault::unlocked() {
        // saved by 0.6.34 with the password in the file: into the vault,
        // out of the file
        let _ = save_account(&a);
    }
    Some(a)
}

/// The account in its file (private to the user), the password in the vault
pub fn save_account(a: &Account) -> io::Result<()> {
    let d = dir().ok_or_else(|| io::Error::other("no home"))?;
    std::fs::create_dir_all(&d)?;
    let f = d.join("account.json");
    let tmp = d.join("account.json.tmp");
    let mut on_disk = a.clone();
    // only if the vault took it: a locked vault must not cost the account
    if crate::vault::set("mail", Some(&a.pass)) {
        on_disk.pass = String::new();
    }
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut o = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        o.write_all(serde_json::to_string(&on_disk).unwrap_or_default().as_bytes())?;
    }
    std::fs::rename(tmp, f)
}

pub fn forget_account() {
    if let Some(d) = dir() {
        let _ = std::fs::remove_file(d.join("account.json"));
    }
    crate::vault::set("mail", None);
    if let Some(c) = cache_dir() {
        let _ = std::fs::remove_dir_all(c);
    }
}

// ---- TLS ----

trait Rw: Read + Write + Send {}
impl<T: Read + Write + Send> Rw for T {}

fn tls_config() -> Arc<rustls::ClientConfig> {
    static CFG: once_cell::sync::OnceCell<Arc<rustls::ClientConfig>> = once_cell::sync::OnceCell::new();
    CFG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("tls versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

fn tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::other("no address");
    for a in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&a, Duration::from_secs(12)) {
            Ok(s) => {
                s.set_read_timeout(Some(Duration::from_secs(40)))?;
                s.set_write_timeout(Some(Duration::from_secs(40)))?;
                return Ok(s);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn wrap(host: &str, s: TcpStream) -> io::Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>> {
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|_| io::Error::other("bad server name"))?;
    let conn = rustls::ClientConnection::new(tls_config(), name).map_err(io::Error::other)?;
    Ok(rustls::StreamOwned::new(conn, s))
}

// ---- IMAP ----

/// One response line, with its literals ({n} byte blocks) taken out: each
/// one stands as \u{1} in the text
pub struct Line {
    pub text: String,
    pub lits: Vec<Vec<u8>>,
}

pub struct Imap {
    r: BufReader<Box<dyn Rw>>,
    tag: u32,
    pub caps: String,
    pub selected: String,
    pub exists: u32,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn lit_len(s: &str) -> Option<usize> {
    let s = s.strip_suffix('}')?;
    let i = s.rfind('{')?;
    s[i + 1..].trim_end_matches('+').parse().ok()
}

impl Imap {
    pub fn connect(acc: &Account) -> io::Result<Imap> {
        net_allowed()?;
        let s = tcp(&acc.imap_host, acc.imap_port)?;
        let t = wrap(&acc.imap_host, s)?;
        Imap::start(Box::new(t), acc)
    }

    /// The greeting and the login, on a connection that is already open
    fn start(s: Box<dyn Rw>, acc: &Account) -> io::Result<Imap> {
        let mut m = Imap { r: BufReader::with_capacity(32 * 1024, s), tag: 0, caps: String::new(), selected: String::new(), exists: 0 };
        let hello = m.item()?;
        if !hello.text.starts_with("* OK") && !hello.text.starts_with("* PREAUTH") {
            return Err(io::Error::other(hello.text));
        }
        let user = if acc.user.is_empty() { &acc.email } else { &acc.user };
        if !hello.text.starts_with("* PREAUTH") {
            m.cmd(&format!("LOGIN {} {}", quote(user), quote(&acc.pass))).map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
        }
        let caps = m.cmd("CAPABILITY")?;
        m.caps = caps.iter().map(|l| l.text.to_uppercase()).collect::<Vec<_>>().join(" ");
        Ok(m)
    }

    fn item(&mut self) -> io::Result<Line> {
        let mut text = String::new();
        let mut lits = Vec::new();
        loop {
            let mut buf = Vec::new();
            if self.r.read_until(b'\n', &mut buf)? == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed"));
            }
            let s = String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string();
            if let Some(n) = lit_len(&s) {
                text.push_str(&s[..s.rfind('{').unwrap_or(s.len())]);
                text.push('\u{1}');
                let mut b = vec![0u8; n];
                self.r.read_exact(&mut b)?;
                lits.push(b);
                continue;
            }
            text.push_str(&s);
            return Ok(Line { text, lits });
        }
    }

    fn send_tagged(&mut self, c: &str) -> io::Result<String> {
        self.tag += 1;
        let t = format!("c{}", self.tag);
        let w = self.r.get_mut();
        w.write_all(format!("{t} {c}\r\n").as_bytes())?;
        w.flush()?;
        Ok(t)
    }

    fn finish(&mut self, t: &str) -> io::Result<Vec<Line>> {
        let mut out = Vec::new();
        let pre = format!("{t} ");
        loop {
            let l = self.item()?;
            if let Some(rest) = l.text.strip_prefix(&pre) {
                if rest.starts_with("OK") {
                    return Ok(out);
                }
                return Err(io::Error::other(rest.trim_start_matches("NO ").trim_start_matches("BAD ").to_string()));
            }
            if let Some(n) = l.text.strip_prefix("* ").and_then(|r| r.strip_suffix(" EXISTS")) {
                self.exists = n.trim().parse().unwrap_or(self.exists);
            }
            out.push(l);
        }
    }

    pub fn cmd(&mut self, c: &str) -> io::Result<Vec<Line>> {
        let t = self.send_tagged(c)?;
        self.finish(&t)
    }

    pub fn select(&mut self, folder: &str) -> io::Result<u32> {
        self.exists = 0;
        self.selected.clear();
        self.cmd(&format!("SELECT {}", quote(folder)))?;
        self.selected = folder.to_string();
        Ok(self.exists)
    }

    pub fn append(&mut self, folder: &str, msg: &[u8]) -> io::Result<()> {
        let t = self.send_tagged(&format!("APPEND {} (\\Seen) {{{}}}", quote(folder), msg.len()))?;
        loop {
            let l = self.item()?;
            if l.text.starts_with('+') {
                break;
            }
            if l.text.starts_with(&t) {
                return Err(io::Error::other(l.text));
            }
        }
        let w = self.r.get_mut();
        w.write_all(msg)?;
        w.write_all(b"\r\n")?;
        w.flush()?;
        self.finish(&t).map(|_| ())
    }

    pub fn logout(mut self) {
        let _ = self.cmd("LOGOUT");
    }
}

// ---- folders ----

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Folder {
    /// the server's name (modified UTF-7), used in commands
    pub raw: String,
    pub label: String,
    /// inbox, sent, drafts, trash, junk, all, other
    pub kind: String,
}

/// IMAP's modified UTF-7 folder names ("Posta &AOg-" and so on) to text
pub fn utf7_decode(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.split('&');
    if let Some(first) = it.next() {
        out.push_str(first);
    }
    for part in it {
        let Some(end) = part.find('-') else {
            out.push('&');
            out.push_str(part);
            continue;
        };
        let (enc, rest) = (&part[..end], &part[end + 1..]);
        if enc.is_empty() {
            out.push('&');
        } else {
            let b = b64_decode(&enc.replace(',', "/"));
            let units: Vec<u16> = b.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            out.push_str(&String::from_utf16_lossy(&units));
        }
        out.push_str(rest);
    }
    out
}

fn parse_list(l: &Line) -> Option<(String, String)> {
    let t = l.text.strip_prefix("* LIST ")?;
    let flags_end = t.find(')')?;
    let flags = t[..flags_end].trim_start_matches('(').to_string();
    let rest = t[flags_end + 1..].trim_start();
    // the delimiter: "/" or NIL
    let rest = if let Some(r) = rest.strip_prefix("NIL") {
        r.trim_start()
    } else {
        let r = rest.strip_prefix('"')?;
        let mut i = 0;
        let b = r.as_bytes();
        while i < b.len() && b[i] != b'"' {
            if b[i] == b'\\' {
                i += 1;
            }
            i += 1;
        }
        r.get(i + 1..)?.trim_start()
    };
    let name = if rest == "\u{1}" {
        String::from_utf8_lossy(l.lits.first()?).to_string()
    } else if let Some(q) = rest.strip_prefix('"') {
        q.strip_suffix('"').unwrap_or(q).replace("\\\"", "\"").replace("\\\\", "\\")
    } else {
        rest.to_string()
    };
    Some((flags, name))
}

pub fn folders(m: &mut Imap) -> io::Result<Vec<Folder>> {
    let lines = m.cmd("LIST \"\" \"*\"")?;
    let mut v = Vec::new();
    for l in &lines {
        let Some((flags, raw)) = parse_list(l) else { continue };
        let f = flags.to_lowercase();
        if f.contains("\\noselect") || f.contains("\\nonexistent") {
            continue;
        }
        let low = raw.to_lowercase();
        let leaf = low.rsplit(['/', '.']).next().unwrap_or(&low).to_string();
        let kind = if raw.eq_ignore_ascii_case("INBOX") {
            "inbox"
        } else if f.contains("\\sent") || matches!(leaf.as_str(), "sent" | "sent mail" | "sent items" | "sent messages" | "posta inviata" | "inviata" | "inviati") {
            "sent"
        } else if f.contains("\\trash") || matches!(leaf.as_str(), "trash" | "deleted" | "deleted items" | "deleted messages" | "cestino" | "bin") {
            "trash"
        } else if f.contains("\\junk") || matches!(leaf.as_str(), "spam" | "junk" | "junk e-mail" | "posta indesiderata" | "bulk mail") {
            "junk"
        } else if f.contains("\\drafts") || matches!(leaf.as_str(), "drafts" | "bozze" | "draft") {
            "drafts"
        } else if f.contains("\\all") || f.contains("\\important") || f.contains("\\flagged") {
            "all"
        } else {
            "other"
        };
        let label = match kind {
            "inbox" => "Inbox".to_string(),
            "sent" => "Sent".to_string(),
            "trash" => "Trash".to_string(),
            "junk" => "Spam".to_string(),
            "drafts" => "Drafts".to_string(),
            _ => {
                let d = utf7_decode(&raw);
                d.strip_prefix("[Gmail]/").or_else(|| d.strip_prefix("INBOX.")).unwrap_or(&d).to_string()
            }
        };
        // one of each special folder (Gmail lists some twice under labels)
        if kind != "other" && kind != "all" && v.iter().any(|x: &Folder| x.kind == kind) {
            continue;
        }
        v.push(Folder { raw, label, kind: kind.into() });
    }
    let rank = |k: &str| match k {
        "inbox" => 0,
        "sent" => 1,
        "drafts" => 2,
        "junk" => 3,
        "trash" => 4,
        "other" => 5,
        _ => 6,
    };
    v.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then(a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    if !v.iter().any(|f| f.kind == "inbox") {
        v.insert(0, Folder { raw: "INBOX".into(), label: "Inbox".into(), kind: "inbox".into() });
    }
    Ok(v)
}

// ---- message list ----

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Summary {
    pub uid: u32,
    pub from: String,
    pub addr: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub seen: bool,
    pub attach: bool,
    #[serde(default)]
    pub flag: bool,
}

/// What follows `key` in a FETCH response: a literal, a quoted string or NIL
fn section(l: &Line, key: &str) -> Vec<u8> {
    let Some(p) = l.text.find(key) else { return Vec::new() };
    let after = &l.text[p + key.len()..];
    // skip the rest of "[HEADER.FIELDS (...)]" and a "<0>" the server echoes
    let mut rest = after;
    if !key.ends_with(']') {
        if let Some(i) = rest.find(']') {
            rest = &rest[i + 1..];
        }
    }
    if rest.starts_with('<') {
        if let Some(i) = rest.find('>') {
            rest = &rest[i + 1..];
        }
    }
    let rest = rest.trim_start();
    if rest.starts_with('\u{1}') {
        let idx = l.text[..l.text.len() - rest.len()].matches('\u{1}').count();
        return l.lits.get(idx).cloned().unwrap_or_default();
    }
    if let Some(q) = rest.strip_prefix('"') {
        if let Some(e) = q.find('"') {
            return q[..e].as_bytes().to_vec();
        }
    }
    Vec::new()
}

fn num_after(text: &str, key: &str) -> Option<u32> {
    let p = text.find(key)? + key.len();
    text[p..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

fn header_text(v: &str) -> String {
    // encoded words were decoded by mailparse; collapse folding
    v.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Name <addr>" to (name, addr)
pub fn split_addr(v: &str) -> (String, String) {
    if let Ok(list) = mailparse::addrparse(v) {
        for a in list.iter() {
            match a {
                mailparse::MailAddr::Single(s) => return (s.display_name.clone().unwrap_or_default().trim_matches('"').to_string(), s.addr.clone()),
                mailparse::MailAddr::Group(g) => {
                    if let Some(s) = g.addrs.first() {
                        return (s.display_name.clone().unwrap_or_default(), s.addr.clone());
                    }
                }
            }
        }
    }
    (String::new(), v.trim().to_string())
}

/// The first text of a message, from its headers and the first bytes of its
/// body: enough for the line under the subject
fn snippet(headers: &[u8], text: &[u8]) -> (String, bool) {
    let mut raw = headers.to_vec();
    if !raw.ends_with(b"\r\n\r\n") && !raw.ends_with(b"\n\n") {
        raw.extend_from_slice(b"\r\n");
    }
    raw.extend_from_slice(text);
    let Ok(m) = mailparse::parse_mail(&raw) else { return (String::new(), false) };
    let attach = m.ctype.mimetype.eq_ignore_ascii_case("multipart/mixed");
    let body = best_text(&m, true).map(|(t, _)| t).unwrap_or_default();
    let s: String = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
    (s, attach)
}

pub fn list(m: &mut Imap, folder: &str, count: u32, before_seq: Option<u32>) -> io::Result<(Vec<Summary>, u32)> {
    let n = m.select(folder)?;
    if n == 0 {
        return Ok((Vec::new(), 0));
    }
    let top = before_seq.map(|b| b.saturating_sub(1)).unwrap_or(n).min(n);
    if top == 0 {
        return Ok((Vec::new(), 0));
    }
    let lo = top.saturating_sub(count - 1).max(1);
    let lines = m.cmd(&format!("FETCH {lo}:{top} {LIST_ITEMS}"))?;
    Ok((summaries(&lines), lo))
}

const LIST_ITEMS: &str = "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING)] BODY.PEEK[TEXT]<0.1500>)";

/// The list rows out of FETCH answers, newest first
fn summaries(lines: &[Line]) -> Vec<Summary> {
    let mut v = Vec::new();
    for l in lines {
        if !l.text.contains(" FETCH ") {
            continue;
        }
        let Some(uid) = num_after(&l.text, "UID ") else { continue };
        let flags = l.text.find("FLAGS (").map(|p| &l.text[p + 7..]).and_then(|f| f.find(')').map(|e| f[..e].to_string())).unwrap_or_default();
        let hdr = section(l, "BODY[HEADER.FIELDS");
        let txt = section(l, "BODY[TEXT]");
        let (heads, _) = mailparse::parse_headers(&hdr).unwrap_or_default();
        let get = |k: &str| heads.iter().find(|h| h.get_key().eq_ignore_ascii_case(k)).map(|h| header_text(&h.get_value())).unwrap_or_default();
        let (name, addr) = split_addr(&get("From"));
        let mut date = mailparse::dateparse(&get("Date")).unwrap_or(0);
        if date == 0 {
            // no Date header (it happens): when the server took it in
            if let Some(d) = l.text.find("INTERNALDATE \"").map(|p| &l.text[p + 14..]).and_then(|d| d.find('"').map(|e| &d[..e])) {
                date = chrono::DateTime::parse_from_str(d.trim(), "%d-%b-%Y %H:%M:%S %z").map(|t| t.timestamp()).unwrap_or(0);
            }
        }
        let (snip, attach) = snippet(&hdr, &txt);
        v.push(Summary {
            uid,
            from: if name.is_empty() { addr.clone() } else { name },
            addr,
            subject: get("Subject"),
            snippet: snip,
            date,
            seen: flags.contains("\\Seen"),
            attach,
            flag: flags.contains("\\Flagged"),
        });
    }
    v.sort_by(|a, b| b.uid.cmp(&a.uid));
    v.dedup_by_key(|s| s.uid);
    v
}

/// Mail in `folder` with these words anywhere (sender, subject, text): the
/// newest `max`
pub fn search(m: &mut Imap, folder: &str, words: &str, max: usize) -> io::Result<Vec<Summary>> {
    m.select(folder)?;
    let words = words.trim();
    let lines = if words.is_ascii() {
        m.cmd(&format!("UID SEARCH TEXT {}", quote(words)))?
    } else {
        // other alphabets go as a literal, with the charset named
        let t = m.send_tagged(&format!("UID SEARCH CHARSET UTF-8 TEXT {{{}}}", words.len()))?;
        loop {
            let l = m.item()?;
            if l.text.starts_with('+') {
                break;
            }
            if let Some(rest) = l.text.strip_prefix(&format!("{t} ")) {
                return Err(io::Error::other(rest.to_string()));
            }
        }
        let w = m.r.get_mut();
        w.write_all(words.as_bytes())?;
        w.write_all(b"\r\n")?;
        w.flush()?;
        m.finish(&t)?
    };
    let mut uids: Vec<u32> = lines
        .iter()
        .filter_map(|l| l.text.strip_prefix("* SEARCH"))
        .flat_map(|r| r.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>())
        .collect();
    uids.sort_unstable();
    uids.dedup();
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let pick: Vec<String> = uids.iter().rev().take(max).map(|u| u.to_string()).collect();
    let lines = m.cmd(&format!("UID FETCH {} {LIST_ITEMS}", pick.join(",")))?;
    Ok(summaries(&lines))
}

// ---- one message ----

#[derive(Clone, Default, Debug)]
pub struct Attachment {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Default, Debug)]
pub struct Message {
    pub uid: u32,
    pub from: String,
    pub addr: String,
    pub reply_to: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub date: i64,
    pub text: String,
    pub html: Option<String>,
    pub message_id: String,
    pub references: String,
    pub atts: Vec<Attachment>,
}

/// The readable text of a message: text/plain, or text/html made plain.
/// (text, came from html)
fn best_text(m: &mailparse::ParsedMail, lenient: bool) -> Option<(String, bool)> {
    let mt = m.ctype.mimetype.to_lowercase();
    if m.subparts.is_empty() {
        let disp = m.get_content_disposition();
        if disp.disposition == mailparse::DispositionType::Attachment {
            return None;
        }
        let body = match m.get_body() {
            Ok(b) => b,
            Err(_) if lenient => String::from_utf8_lossy(&m.get_body_raw().unwrap_or_default()).to_string(),
            Err(_) => return None,
        };
        if mt == "text/plain" || mt.is_empty() {
            return Some((body, false));
        }
        if mt == "text/html" {
            return Some((html_to_text(&body), true));
        }
        return None;
    }
    // alternatives: the plain one first; mixed: the first readable part
    if mt == "multipart/alternative" {
        if let Some(p) = m.subparts.iter().find(|p| p.ctype.mimetype.eq_ignore_ascii_case("text/plain")) {
            if let Some(t) = best_text(p, lenient) {
                if !t.0.trim().is_empty() {
                    return Some(t);
                }
            }
        }
    }
    m.subparts.iter().find_map(|p| best_text(p, lenient))
}

fn find_html(m: &mailparse::ParsedMail) -> Option<String> {
    if m.subparts.is_empty() {
        if m.ctype.mimetype.eq_ignore_ascii_case("text/html") && m.get_content_disposition().disposition != mailparse::DispositionType::Attachment {
            return m.get_body().ok();
        }
        return None;
    }
    m.subparts.iter().find_map(find_html)
}

fn collect_atts(m: &mailparse::ParsedMail, out: &mut Vec<Attachment>) {
    if !m.subparts.is_empty() {
        for p in &m.subparts {
            collect_atts(p, out);
        }
        return;
    }
    let d = m.get_content_disposition();
    let name = d.params.get("filename").cloned().or_else(|| m.ctype.params.get("name").cloned());
    let is_att = d.disposition == mailparse::DispositionType::Attachment || (name.is_some() && !m.ctype.mimetype.starts_with("text/"));
    if is_att {
        if let Ok(data) = m.get_body_raw() {
            out.push(Attachment { name: name.unwrap_or_else(|| "attachment".into()), data });
        }
    }
}

pub fn fetch(m: &mut Imap, folder: &str, uid: u32) -> io::Result<Message> {
    if m.selected != folder {
        m.select(folder)?;
    }
    let lines = m.cmd(&format!("UID FETCH {uid} (BODY.PEEK[])"))?;
    let raw = lines.iter().find(|l| l.text.contains(" FETCH ")).map(|l| section(l, "BODY[]")).unwrap_or_default();
    if raw.is_empty() {
        return Err(io::Error::other("The message is gone from the server"));
    }
    let _ = m.cmd(&format!("UID STORE {uid} +FLAGS.SILENT (\\Seen)"));
    let p = mailparse::parse_mail(&raw).map_err(io::Error::other)?;
    let get = |k: &str| p.headers.iter().find(|h| h.get_key().eq_ignore_ascii_case(k)).map(|h| header_text(&h.get_value())).unwrap_or_default();
    let (name, addr) = split_addr(&get("From"));
    let mut atts = Vec::new();
    collect_atts(&p, &mut atts);
    let (text, _) = best_text(&p, true).unwrap_or_default();
    Ok(Message {
        uid,
        from: if name.is_empty() { addr.clone() } else { name },
        addr,
        reply_to: get("Reply-To"),
        to: get("To"),
        cc: get("Cc"),
        subject: get("Subject"),
        date: mailparse::dateparse(&get("Date")).unwrap_or(0),
        text: tidy(&text),
        html: find_html(&p),
        message_id: get("Message-ID"),
        references: get("References"),
        atts,
    })
}

/// To the trash (or gone for good when already there)
pub fn delete(m: &mut Imap, folder: &str, uid: u32, trash: Option<&str>) -> io::Result<()> {
    if m.selected != folder {
        m.select(folder)?;
    }
    if let Some(t) = trash.filter(|t| *t != folder) {
        if m.caps.contains("MOVE") {
            return m.cmd(&format!("UID MOVE {uid} {}", quote(t))).map(|_| ());
        }
        m.cmd(&format!("UID COPY {uid} {}", quote(t)))?;
    }
    m.cmd(&format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)"))?;
    if m.caps.contains("UIDPLUS") {
        m.cmd(&format!("UID EXPUNGE {uid}"))?;
    } else {
        m.cmd("EXPUNGE")?;
    }
    Ok(())
}

pub fn mark_unread(m: &mut Imap, folder: &str, uid: u32) -> io::Result<()> {
    set_flag(m, folder, uid, "\\Seen", false)
}

/// Unread mail in the inbox that came after `after` (a UID), and the newest
/// UID there is now. With `after` 0 nothing is listed: only where we are
pub fn new_mail(m: &mut Imap, after: u32) -> io::Result<(Vec<Summary>, u32)> {
    m.select("INBOX")?;
    let nums = |lines: &[Line]| -> Vec<u32> {
        lines.iter().filter_map(|l| l.text.strip_prefix("* SEARCH")).flat_map(|r| r.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>()).collect()
    };
    // "n:*" always answers with the last mail, also when it is older than n
    let top = nums(&m.cmd("UID SEARCH UID *")?).into_iter().max().unwrap_or(0);
    if after == 0 || top <= after {
        return Ok((Vec::new(), top.max(after)));
    }
    let mut fresh: Vec<u32> = nums(&m.cmd(&format!("UID SEARCH UNSEEN UID {}:*", after + 1))?).into_iter().filter(|u| *u > after).collect();
    fresh.sort_unstable();
    if fresh.is_empty() {
        return Ok((Vec::new(), top));
    }
    let pick: Vec<String> = fresh.iter().rev().take(5).map(|u| u.to_string()).collect();
    let lines = m.cmd(&format!("UID FETCH {} {LIST_ITEMS}", pick.join(",")))?;
    Ok((summaries(&lines), top))
}

/// \\Seen, \\Flagged (the star) on or off
pub fn set_flag(m: &mut Imap, folder: &str, uid: u32, flag: &str, on: bool) -> io::Result<()> {
    if m.selected != folder {
        m.select(folder)?;
    }
    m.cmd(&format!("UID STORE {uid} {}FLAGS.SILENT ({flag})", if on { '+' } else { '-' })).map(|_| ())
}

/// To another folder (archive, spam, any)
pub fn move_to(m: &mut Imap, folder: &str, uid: u32, dest: &str) -> io::Result<()> {
    if dest == folder {
        return Ok(());
    }
    delete(m, folder, uid, Some(dest))
}

// ---- text ----

fn entity(e: &str) -> Option<String> {
    Some(match e {
        "amp" => "&".into(),
        "lt" => "<".into(),
        "gt" => ">".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        "nbsp" => " ".into(),
        "zwnj" | "zwj" | "shy" => String::new(),
        "rsquo" | "lsquo" => "'".into(),
        "rdquo" | "ldquo" => "\"".into(),
        "hellip" => "...".into(),
        "mdash" | "ndash" => "-".into(),
        "euro" => "€".into(),
        "copy" => "©".into(),
        "egrave" => "è".into(),
        "eacute" => "é".into(),
        "agrave" => "à".into(),
        "ograve" => "ò".into(),
        "ugrave" => "ù".into(),
        "igrave" => "ì".into(),
        _ => {
            let n = e.strip_prefix('#')?;
            let c = if let Some(h) = n.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok()? } else { n.parse().ok()? };
            char::from_u32(c)?.to_string()
        }
    })
}

/// HTML mail as plain text: blocks become lines, tags go, entities decode
pub fn html_to_text(h: &str) -> String {
    let low = h.to_lowercase();
    let mut out = String::with_capacity(h.len() / 3);
    let b = h.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            // whole blocks that are not text
            let skip = ["<style", "<script", "<head", "<title"].iter().find(|t| low[i..].starts_with(*t)).map(|t| t[1..].to_string());
            if let Some(tag) = skip {
                let close = format!("</{tag}");
                i = low[i..].find(&close).map(|p| i + p).unwrap_or(b.len());
                i = low[i..].find('>').map(|p| i + p + 1).unwrap_or(b.len());
                continue;
            }
            if low[i..].starts_with("<!--") {
                i = low[i..].find("-->").map(|p| i + p + 3).unwrap_or(b.len());
                continue;
            }
            let end = low[i..].find('>').map(|p| i + p).unwrap_or(b.len());
            let tag = &low[i + 1..end.min(low.len())];
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            match name.as_str() {
                "br" | "tr" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "table" | "ul" | "ol" | "blockquote" | "hr" => out.push('\n'),
                "li" if !tag.starts_with('/') => out.push_str("\n• "),
                "td" | "th" => out.push(' '),
                _ => {}
            }
            if name == "p" || name == "h1" || name == "h2" || name == "h3" {
                out.push('\n');
            }
            i = end + 1;
            continue;
        }
        if b[i] == b'&' {
            if let Some(e) = h[i + 1..].find(';').filter(|e| *e <= 8) {
                if let Some(s) = entity(&h[i + 1..i + 1 + e]) {
                    out.push_str(&s);
                    i += e + 2;
                    continue;
                }
            }
        }
        let ch = h[i..].chars().next().unwrap_or(' ');
        if ch == '\n' || ch == '\r' || ch == '\t' {
            out.push(' ');
        } else {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out
}

/// Lines trimmed, runs of blank lines down to one, long text capped
fn tidy(t: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for l in t.lines() {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(&l);
        out.push('\n');
    }
    let out = out.trim().to_string();
    if out.chars().count() > 30000 {
        let mut s: String = out.chars().take(30000).collect();
        s.push_str("\n\n[...]");
        return s;
    }
    out
}

// ---- sending ----

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    s
}

fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match B64.iter().position(|x| *x == c) {
            Some(v) => v as u32,
            None => continue,
        };
        buf = buf << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

/// A header value, as an encoded word when it is not plain ASCII
fn enc_header(v: &str) -> String {
    if v.is_ascii() {
        return v.to_string();
    }
    // encoded words hold 75 characters at most: long text goes in several
    let mut words = Vec::new();
    let mut cur = String::new();
    for c in v.chars() {
        if cur.len() + c.len_utf8() > 42 {
            words.push(format!("=?UTF-8?B?{}?=", b64(cur.as_bytes())));
            cur.clear();
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        words.push(format!("=?UTF-8?B?{}?=", b64(cur.as_bytes())));
    }
    words.join("\r\n ")
}

pub struct Outgoing {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
    pub in_reply_to: String,
    pub references: String,
}

/// Addresses typed in "To": separated by commas, semicolons or spaces
pub fn parse_recipients(s: &str) -> Vec<String> {
    s.split([',', ';', ' ', '\n'])
        .map(|a| a.trim().trim_matches(['<', '>']).to_string())
        .filter(|a| a.contains('@') && a.contains('.'))
        .collect()
}

pub fn build(acc: &Account, o: &Outgoing) -> Vec<u8> {
    let now = chrono::Local::now();
    let host = acc.email.rsplit('@').next().unwrap_or("cheipos.local");
    let from = if acc.name.is_empty() { acc.email.clone() } else { format!("{} <{}>", enc_header(&acc.name), acc.email) };
    let mut m = String::new();
    m.push_str(&format!("From: {from}\r\n"));
    m.push_str(&format!("To: {}\r\n", o.to.join(", ")));
    if !o.cc.is_empty() {
        m.push_str(&format!("Cc: {}\r\n", o.cc.join(", ")));
    }
    m.push_str(&format!("Subject: {}\r\n", enc_header(&o.subject)));
    m.push_str(&format!("Date: {}\r\n", now.to_rfc2822()));
    m.push_str(&format!("Message-ID: <{}.{}@{}>\r\n", now.timestamp_millis(), std::process::id(), host));
    if !o.in_reply_to.is_empty() {
        m.push_str(&format!("In-Reply-To: {}\r\n", o.in_reply_to));
        m.push_str(&format!("References: {}\r\n", if o.references.is_empty() { o.in_reply_to.clone() } else { format!("{} {}", o.references, o.in_reply_to) }));
    }
    m.push_str("MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\nUser-Agent: Cheip OS Mail\r\n\r\n");
    let body = o.body.replace("\r\n", "\n").replace('\n', "\r\n");
    let enc = b64(body.as_bytes());
    for chunk in enc.as_bytes().chunks(76) {
        m.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        m.push_str("\r\n");
    }
    m.into_bytes()
}

fn smtp_reply<S: Read>(s: &mut S) -> io::Result<(u16, String)> {
    let mut all = String::new();
    loop {
        let mut line = Vec::new();
        let mut b = [0u8; 1];
        loop {
            if s.read(&mut b)? == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "mail server closed the connection"));
            }
            line.push(b[0]);
            if b[0] == b'\n' {
                break;
            }
        }
        let l = String::from_utf8_lossy(&line).trim_end().to_string();
        all.push_str(&l);
        all.push('\n');
        if l.len() < 4 || l.as_bytes()[3] != b'-' {
            let code = l.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
            return Ok((code, all));
        }
    }
}

fn smtp_cmd<S: Read + Write>(s: &mut S, c: &str, ok: &[u16]) -> io::Result<String> {
    s.write_all(c.as_bytes())?;
    s.write_all(b"\r\n")?;
    s.flush()?;
    let (code, text) = smtp_reply(s)?;
    if ok.contains(&code) {
        Ok(text)
    } else {
        Err(io::Error::other(text.lines().last().unwrap_or("").to_string()))
    }
}

/// Settings > Apps > Mail > Network
fn net_allowed() -> io::Result<()> {
    if crate::perms::allowed("mail", "net") {
        Ok(())
    } else {
        Err(io::Error::other("Network is turned off for Mail in Settings > Apps"))
    }
}

pub fn send(acc: &Account, to: &[String], msg: &[u8]) -> io::Result<()> {
    net_allowed()?;
    let mut plain = tcp(&acc.smtp_host, acc.smtp_port)?;
    if acc.smtp_port == 465 {
        return smtp_session(Box::new(wrap(&acc.smtp_host, plain)?), true, acc, to, msg);
    }
    // STARTTLS: hello in the clear, then everything over TLS
    let (c, t) = smtp_reply(&mut plain)?;
    if c != 220 {
        return Err(io::Error::other(t));
    }
    smtp_cmd(&mut plain, "EHLO cheipos", &[250])?;
    smtp_cmd(&mut plain, "STARTTLS", &[220])?;
    smtp_session(Box::new(wrap(&acc.smtp_host, plain)?), false, acc, to, msg)
}

/// One mail over an open (encrypted) connection. `greet`: the server
/// speaks first (it does not after STARTTLS)
fn smtp_session(mut s: Box<dyn Rw>, greet: bool, acc: &Account, to: &[String], msg: &[u8]) -> io::Result<()> {
    if greet {
        let (c, t) = smtp_reply(&mut s)?;
        if c != 220 {
            return Err(io::Error::other(t));
        }
    }
    let caps = smtp_cmd(&mut s, "EHLO cheipos", &[250])?.to_uppercase();
    let user = if acc.user.is_empty() { &acc.email } else { &acc.user };
    let auth_line = caps.lines().find(|l| l.contains("AUTH")).unwrap_or("").to_string();
    let auth = if auth_line.contains("PLAIN") || !auth_line.contains("LOGIN") {
        smtp_cmd(&mut s, &format!("AUTH PLAIN {}", b64(format!("\0{user}\0{}", acc.pass).as_bytes())), &[235])
    } else {
        smtp_cmd(&mut s, "AUTH LOGIN", &[334])
            .and_then(|_| smtp_cmd(&mut s, &b64(user.as_bytes()), &[334]))
            .and_then(|_| smtp_cmd(&mut s, &b64(acc.pass.as_bytes()), &[235]))
    };
    auth.map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
    smtp_cmd(&mut s, &format!("MAIL FROM:<{}>", acc.email), &[250])?;
    for r in to {
        smtp_cmd(&mut s, &format!("RCPT TO:<{r}>"), &[250, 251]).map_err(|e| io::Error::other(format!("{r}: {e}")))?;
    }
    smtp_cmd(&mut s, "DATA", &[354])?;
    // dot-stuffing: a line that starts with "." gets one more
    let mut data = Vec::with_capacity(msg.len() + 16);
    let mut start = true;
    for &c in msg {
        if start && c == b'.' {
            data.push(b'.');
        }
        data.push(c);
        start = c == b'\n';
    }
    if !data.ends_with(b"\r\n") {
        data.extend_from_slice(b"\r\n");
    }
    data.extend_from_slice(b".");
    s.write_all(&data)?;
    smtp_cmd(&mut s, "", &[250])?;
    let _ = smtp_cmd(&mut s, "QUIT", &[221]);
    Ok(())
}

/// The words to show for a failure
pub fn explain(e: &io::Error, acc: &Account) -> String {
    let t = e.to_string();
    let low = t.to_lowercase();
    if e.kind() == io::ErrorKind::PermissionDenied || low.contains("authenticat") || low.contains("invalid credentials") || low.contains("login") {
        if is_gmail(acc) {
            return "Google refused the password. Gmail needs an app password: myaccount.google.com/apppasswords".into();
        }
        return "The server refused the email or the password".into();
    }
    if low.contains("failed to lookup") || low.contains("name or service") || low.contains("no address") || low.contains("resolve") {
        return "No connection to the mail server. Check Wi-Fi or data".into();
    }
    if low.contains("timed out") || low.contains("would block") {
        return "The mail server did not answer in time".into();
    }
    if low.contains("certificate") {
        if low.contains("notvalidyet") || low.contains("expired") {
            return "The date of this device looks wrong, so the mail server cannot be trusted. Set date and time in Settings and try again".into();
        }
        if low.contains("notvalidforname") || low.contains("not valid for name") {
            return "That server name is not the one on its certificate. Check the server settings".into();
        }
        return "The server's security certificate is not valid".into();
    }
    if low.contains("connection refused") || low.contains("unreachable") {
        return "The mail server did not take the connection. Check the server settings".into();
    }
    let t: String = t.chars().take(140).collect();
    format!("Mail error: {t}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_roundtrip() {
        for s in ["", "a", "ab", "abc", "\0user\0pass", "Ciao è"] {
            assert_eq!(b64_decode(&b64(s.as_bytes())), s.as_bytes());
        }
        assert_eq!(b64(b"\0u\0p"), "AHUAcA==");
    }

    #[test]
    fn utf7() {
        assert_eq!(utf7_decode("Posta &AOg- qui"), "Posta è qui");
        assert_eq!(utf7_decode("A&-B"), "A&B");
        assert_eq!(utf7_decode("INBOX"), "INBOX");
    }

    #[test]
    fn list_line() {
        let l = Line { text: "* LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/Sent Mail\"".into(), lits: vec![] };
        assert_eq!(parse_list(&l), Some(("\\HasNoChildren \\Sent".into(), "[Gmail]/Sent Mail".into())));
        let l = Line { text: "* LIST (\\HasNoChildren) \".\" INBOX.Archive".into(), lits: vec![] };
        assert_eq!(parse_list(&l).map(|x| x.1), Some("INBOX.Archive".into()));
    }

    #[test]
    fn fetch_sections() {
        let l = Line {
            text: "* 3 FETCH (UID 77 FLAGS (\\Seen) INTERNALDATE \"x\" BODY[HEADER.FIELDS (FROM SUBJECT)] \u{1} BODY[TEXT]<0> \u{1})".into(),
            lits: vec![b"From: A <a@b.c>\r\nSubject: Hi\r\n\r\n".to_vec(), b"hello there".to_vec()],
        };
        assert_eq!(num_after(&l.text, "UID "), Some(77));
        assert!(section(&l, "BODY[HEADER.FIELDS").starts_with(b"From"));
        assert_eq!(section(&l, "BODY[TEXT]"), b"hello there");
        let l2 = Line { text: "* 1 FETCH (UID 5 BODY[] \u{1})".into(), lits: vec![b"raw".to_vec()] };
        assert_eq!(section(&l2, "BODY[]"), b"raw");
    }

    #[test]
    fn html_plain() {
        let t = html_to_text("<html><head><style>p{}</style></head><body><p>Ciao&nbsp;Eugenio</p><br>riga &amp; due<ul><li>uno</li></ul></body>");
        let t = tidy(&t);
        assert!(t.contains("Ciao Eugenio"));
        assert!(t.contains("riga & due"));
        assert!(t.contains("• uno"));
        assert!(!t.contains("p{}"));
    }

    #[test]
    fn snippet_multipart() {
        let h = b"Content-Type: multipart/alternative; boundary=\"XX\"\r\n";
        let body = b"--XX\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nCiao =C3=A8 tutto ok\r\n--XX\r\nContent-Type: text/html\r\n\r\n<p>x</p>\r\n--XX--\r\n";
        let (s, _) = snippet(h, body);
        assert_eq!(s, "Ciao è tutto ok");
    }

    #[test]
    fn recipients() {
        assert_eq!(parse_recipients("a@b.it, <c@d.com>; nope"), vec!["a@b.it", "c@d.com"]);
    }

    // ---- a mail server on this machine, speaking like the real ones ----

    use std::io::BufRead;
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct Stored {
        uid: u32,
        flags: String,
        raw: Vec<u8>,
    }

    #[derive(Default)]
    struct Store {
        boxes: Vec<(String, String, Vec<Stored>)>, // raw name, list flags, mail
        next: u32,
        log: Vec<String>,
    }

    fn split_raw(raw: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let p = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4).unwrap_or(raw.len());
        (raw[..p].to_vec(), raw[p..].to_vec())
    }

    fn args(line: &str) -> Vec<String> {
        // quoted strings and bare words
        let mut v = Vec::new();
        let mut it = line.chars().peekable();
        while let Some(&c) = it.peek() {
            if c == ' ' {
                it.next();
            } else if c == '"' {
                it.next();
                let mut s = String::new();
                while let Some(c) = it.next() {
                    if c == '\\' {
                        if let Some(n) = it.next() {
                            s.push(n);
                        }
                    } else if c == '"' {
                        break;
                    } else {
                        s.push(c);
                    }
                }
                v.push(s);
            } else {
                let mut s = String::new();
                while let Some(&c) = it.peek() {
                    if c == ' ' {
                        break;
                    }
                    s.push(c);
                    it.next();
                }
                v.push(s);
            }
        }
        v
    }

    fn fetch_line(seq: usize, m: &Stored, full: bool) -> Vec<u8> {
        let mut o = Vec::new();
        if full {
            o.extend_from_slice(format!("* {seq} FETCH (UID {} BODY[] {{{}}}\r\n", m.uid, m.raw.len()).as_bytes());
            o.extend_from_slice(&m.raw);
            o.extend_from_slice(b")\r\n");
            return o;
        }
        let (h, t) = split_raw(&m.raw);
        // only the asked header fields, like a server does
        let mut hdr = Vec::new();
        let mut keep = false;
        for line in h.split_inclusive(|c| *c == b'\n') {
            let l = String::from_utf8_lossy(line).to_lowercase();
            if !line.starts_with(b" ") && !line.starts_with(b"\t") {
                keep = ["from:", "subject:", "date:", "content-type:", "content-transfer-encoding:"].iter().any(|k| l.starts_with(k));
            }
            if keep && line != b"\r\n" {
                hdr.extend_from_slice(line);
            }
        }
        hdr.extend_from_slice(b"\r\n");
        let t = &t[..t.len().min(1500)];
        o.extend_from_slice(
            format!(
                "* {seq} FETCH (UID {} FLAGS ({}) INTERNALDATE \"02-Dec-2026 10:11:12 +0100\" BODY[HEADER.FIELDS (FROM SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING)] {{{}}}\r\n",
                m.uid,
                m.flags,
                hdr.len()
            )
            .as_bytes(),
        );
        o.extend_from_slice(&hdr);
        if t.is_empty() {
            o.extend_from_slice(b" BODY[TEXT]<0> \"\")\r\n");
        } else {
            o.extend_from_slice(format!(" BODY[TEXT]<0> {{{}}}\r\n", t.len()).as_bytes());
            o.extend_from_slice(t);
            o.extend_from_slice(b")\r\n");
        }
        o
    }

    fn uid_set(spec: &str) -> Vec<u32> {
        spec.split(',').filter_map(|x| x.parse().ok()).collect()
    }

    fn imap_server(sock: TcpStream, st: Arc<Mutex<Store>>) {
        let mut w = sock.try_clone().unwrap();
        let mut r = std::io::BufReader::new(sock);
        w.write_all(b"* OK Gimap ready for requests\r\n").unwrap();
        let mut sel: Option<usize> = None;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end().to_string();
            let Some((tag, rest)) = line.split_once(' ') else { continue };
            let a = args(rest);
            let cmd = a.first().map(|c| c.to_uppercase()).unwrap_or_default();
            let mut s = st.lock().unwrap();
            s.log.push(rest.to_string());
            let mut out: Vec<u8> = Vec::new();
            let mut done = format!("{tag} OK Success\r\n");
            match cmd.as_str() {
                "LOGIN" => {
                    if a.get(2).map(|p| p.as_str()) != Some("pa ss\"w\\d") {
                        done = format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials (Failure)\r\n");
                    } else {
                        out.extend_from_slice(b"* CAPABILITY IMAP4rev1 UIDPLUS MOVE\r\n");
                    }
                }
                "CAPABILITY" => out.extend_from_slice(b"* CAPABILITY IMAP4rev1 UNSELECT IDLE NAMESPACE UIDPLUS MOVE LITERAL+\r\n"),
                "LIST" => {
                    out.extend_from_slice(b"* LIST (\\HasChildren \\Noselect) \"/\" \"[Gmail]\"\r\n");
                    for (name, flags, _) in &s.boxes {
                        out.extend_from_slice(format!("* LIST ({flags}) \"/\" \"{name}\"\r\n").as_bytes());
                    }
                    // a name sent as a literal
                    out.extend_from_slice(b"* LIST (\\HasNoChildren) \"/\" {7}\r\nRicette\r\n");
                }
                "SELECT" => match s.boxes.iter().position(|b| Some(&b.0) == a.get(1)) {
                    Some(i) => {
                        sel = Some(i);
                        out.extend_from_slice(format!("* FLAGS (\\Answered \\Flagged \\Draft \\Deleted \\Seen)\r\n* {} EXISTS\r\n* 0 RECENT\r\n* OK [UIDVALIDITY 1] UIDs valid.\r\n", s.boxes[i].2.len()).as_bytes());
                        done = format!("{tag} OK [READ-WRITE] {} selected. (Success)\r\n", a[1]);
                    }
                    None => done = format!("{tag} NO [NONEXISTENT] Unknown Mailbox: {} (Failure)\r\n", a.get(1).cloned().unwrap_or_default()),
                },
                "FETCH" => {
                    let (lo, hi) = a[1].split_once(':').map(|(l, h)| (l.parse::<usize>().unwrap(), h.parse::<usize>().unwrap())).unwrap();
                    let b = &s.boxes[sel.unwrap()].2;
                    for seq in lo..=hi.min(b.len()) {
                        out.extend(fetch_line(seq, &b[seq - 1], false));
                    }
                }
                "UID" => {
                    let sub = a[1].to_uppercase();
                    let bi = sel.unwrap();
                    match sub.as_str() {
                        "FETCH" => {
                            let full = rest.contains("BODY.PEEK[]");
                            for u in uid_set(&a[2]) {
                                if let Some(p) = s.boxes[bi].2.iter().position(|m| m.uid == u) {
                                    out.extend(fetch_line(p + 1, &s.boxes[bi].2[p], full));
                                }
                            }
                        }
                        "STORE" => {
                            let u: u32 = a[2].parse().unwrap();
                            let flag = a[4].trim_matches(['(', ')']).to_string();
                            if let Some(m) = s.boxes[bi].2.iter_mut().find(|m| m.uid == u) {
                                let mut f: Vec<String> = m.flags.split_whitespace().map(String::from).filter(|x| *x != flag).collect();
                                if a[3].starts_with('+') {
                                    f.push(flag);
                                }
                                m.flags = f.join(" ");
                            }
                        }
                        "MOVE" => {
                            let u: u32 = a[2].parse().unwrap();
                            let Some(di) = s.boxes.iter().position(|b| b.0 == a[3]) else {
                                w.write_all(format!("{tag} NO [TRYCREATE] No folder\r\n").as_bytes()).unwrap();
                                continue;
                            };
                            if let Some(p) = s.boxes[bi].2.iter().position(|m| m.uid == u) {
                                let m = s.boxes[bi].2.remove(p);
                                s.boxes[di].2.push(m);
                                out.extend_from_slice(format!("* OK [COPYUID 1 {u} 900] (Success)\r\n* {} EXPUNGE\r\n", p + 1).as_bytes());
                            }
                        }
                        "EXPUNGE" => {
                            let u: u32 = a[2].parse().unwrap();
                            if let Some(p) = s.boxes[bi].2.iter().position(|m| m.uid == u && m.flags.contains("\\Deleted")) {
                                s.boxes[bi].2.remove(p);
                                out.extend_from_slice(format!("* {} EXPUNGE\r\n", p + 1).as_bytes());
                            }
                        }
                        "SEARCH" => {
                            let mut word = a.last().cloned().unwrap_or_default();
                            if let Some(n) = lit_len(&word) {
                                drop(s);
                                w.write_all(b"+ go ahead\r\n").unwrap();
                                let mut b = vec![0u8; n];
                                r.read_exact(&mut b).unwrap();
                                let mut crlf = String::new();
                                r.read_line(&mut crlf).unwrap();
                                word = String::from_utf8(b).unwrap();
                                s = st.lock().unwrap();
                            }
                            let low = word.to_lowercase();
                            let top = s.boxes[bi].2.iter().map(|m| m.uid).max().unwrap_or(0);
                            let hits: Vec<String> = if rest.contains(" TEXT ") {
                                s.boxes[bi].2.iter().filter(|m| String::from_utf8_lossy(&m.raw).to_lowercase().contains(&low)).map(|m| m.uid.to_string()).collect()
                            } else if word == "*" {
                                s.boxes[bi].2.iter().filter(|m| m.uid == top).map(|m| m.uid.to_string()).collect()
                            } else {
                                // UNSEEN UID n:* (and * is the last one, whatever n)
                                let from: u32 = word.trim_end_matches(":*").parse().unwrap();
                                s.boxes[bi].2.iter().filter(|m| (m.uid >= from || m.uid == top) && !m.flags.contains("\\Seen")).map(|m| m.uid.to_string()).collect()
                            };
                            out.extend_from_slice(format!("* SEARCH {}\r\n", hits.join(" ")).as_bytes());
                        }
                        _ => done = format!("{tag} BAD Unknown command\r\n"),
                    }
                }
                "APPEND" => {
                    let n = lit_len(rest).unwrap();
                    let bi = s.boxes.iter().position(|b| b.0 == a[1]).unwrap();
                    drop(s);
                    w.write_all(b"+ go ahead\r\n").unwrap();
                    let mut b = vec![0u8; n];
                    r.read_exact(&mut b).unwrap();
                    let mut crlf = String::new();
                    r.read_line(&mut crlf).unwrap();
                    s = st.lock().unwrap();
                    s.next += 1;
                    let uid = s.next;
                    s.boxes[bi].2.push(Stored { uid, flags: "\\Seen".into(), raw: b });
                    done = format!("{tag} OK [APPENDUID 1 {uid}] (Success)\r\n");
                }
                "LOGOUT" => {
                    w.write_all(format!("* BYE LOGOUT Requested\r\n{tag} OK 73 good day (Success)\r\n").as_bytes()).unwrap();
                    return;
                }
                _ => done = format!("{tag} BAD Unknown command\r\n"),
            }
            drop(s);
            out.extend_from_slice(done.as_bytes());
            w.write_all(&out).unwrap();
        }
    }

    fn mailbox() -> Arc<Mutex<Store>> {
        let mk = |uid: u32, flags: &str, raw: &str| Stored { uid, flags: flags.into(), raw: raw.replace('\n', "\r\n").into_bytes() };
        let inbox = vec![
            mk(11, "\\Seen", "From: Mario Rossi <mario@example.it>\nTo: me@example.it\nSubject: Ciao\nDate: Tue, 1 Dec 2026 09:30:00 +0100\nMessage-ID: <a1@example.it>\nContent-Type: text/plain; charset=utf-8\n\nPrima riga.\n.punto a inizio riga\nfine {5}\n"),
            mk(
                12,
                "",
                "From: =?UTF-8?B?R2hvZnJhbiDDqA==?= <g@example.com>\nTo: me@example.it, altro@example.org\nCc: terzo@example.net\nSubject: =?UTF-8?Q?Perch=C3=A9_no?=\nDate: Wed, 2 Dec 2026 18:00:00 +0100\nMessage-ID: <b2@example.com>\nReferences: <a0@example.com>\nMIME-Version: 1.0\nContent-Type: multipart/alternative; boundary=\"B1\"\n\n--B1\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: quoted-printable\n\nCi vediamo gioved=C3=AC\n--B1\nContent-Type: text/html; charset=utf-8\n\n<p>Ci vediamo <b>gioved&igrave;</b></p>\n--B1--\n",
            ),
            mk(
                13,
                "\\Flagged",
                "From: fatture@example.it\nSubject: Fattura\nDate: Thu, 3 Dec 2026 08:00:00 +0100\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=\"M\"\n\n--M\nContent-Type: text/html; charset=utf-8\n\n<html><body><h1>Fattura 12</h1><p>In allegato</p></body></html>\n--M\nContent-Type: application/pdf; name=\"fattura.pdf\"\nContent-Disposition: attachment; filename=\"fattura.pdf\"\nContent-Transfer-Encoding: base64\n\nJVBERi0xLjQK\n--M--\n",
            ),
            mk(14, "", "From: vuoto@example.it\nMIME-Version: 1.0\n\n"),
        ];
        Arc::new(Mutex::new(Store {
            boxes: vec![
                ("INBOX".into(), "\\HasNoChildren".into(), inbox),
                ("[Gmail]/Posta inviata".into(), "\\HasNoChildren \\Sent".into(), vec![]),
                ("[Gmail]/Cestino".into(), "\\HasNoChildren \\Trash".into(), vec![]),
                ("[Gmail]/Tutti i messaggi".into(), "\\All \\HasNoChildren".into(), vec![]),
                ("Lavoro &AOg-".into(), "\\HasNoChildren".into(), vec![]),
            ],
            next: 100,
            log: Vec::new(),
        }))
    }

    fn acc(pass: &str) -> Account {
        Account { email: "me@example.it".into(), name: "Eugenio è".into(), user: "me@example.it".into(), pass: pass.into(), ..Default::default() }
    }

    fn imap_client(st: &Arc<Mutex<Store>>, pass: &str) -> io::Result<Imap> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let st = st.clone();
        std::thread::spawn(move || {
            if let Ok((s, _)) = l.accept() {
                imap_server(s, st);
            }
        });
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        Imap::start(Box::new(s), &acc(pass))
    }

    const PASS: &str = "pa ss\"w\\d";

    #[test]
    fn server_login() {
        let st = mailbox();
        let e = imap_client(&st, "wrong").err().expect("a wrong password must fail");
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(explain(&e, &acc("x")), "The server refused the email or the password");
        let m = imap_client(&st, PASS).expect("login");
        assert!(m.caps.contains("MOVE") && m.caps.contains("UIDPLUS"));
        m.logout();
    }

    #[test]
    fn server_folders_and_list() {
        let st = mailbox();
        let mut m = imap_client(&st, PASS).unwrap();
        let f = folders(&mut m).unwrap();
        let names: Vec<(&str, &str)> = f.iter().map(|x| (x.label.as_str(), x.kind.as_str())).collect();
        assert_eq!(names, vec![("Inbox", "inbox"), ("Sent", "sent"), ("Trash", "trash"), ("Lavoro è", "other"), ("Ricette", "other"), ("Tutti i messaggi", "all")]);
        assert_eq!(f[1].raw, "[Gmail]/Posta inviata");

        let (rows, lo) = list(&mut m, "INBOX", 20, None).unwrap();
        assert_eq!(lo, 1);
        assert_eq!(rows.iter().map(|r| r.uid).collect::<Vec<_>>(), vec![14, 13, 12, 11]);
        let r11 = &rows[3];
        assert_eq!((r11.from.as_str(), r11.addr.as_str(), r11.subject.as_str()), ("Mario Rossi", "mario@example.it", "Ciao"));
        assert!(r11.seen && !r11.flag && !r11.attach);
        assert!(r11.snippet.starts_with("Prima riga. .punto a inizio riga fine {5}"), "{}", r11.snippet);
        assert_eq!(r11.date, 1796113800);
        let r12 = &rows[2];
        assert_eq!((r12.from.as_str(), r12.subject.as_str(), r12.snippet.as_str()), ("Ghofran è", "Perché no", "Ci vediamo giovedì"));
        assert!(!r12.seen);
        let r13 = &rows[1];
        assert!(r13.attach && r13.flag);
        assert_eq!(r13.snippet, "Fattura 12 In allegato");
        assert_eq!(r13.from, "fatture@example.it");
        // no subject, no date, no text: the row is still there, with the server's date
        let r14 = &rows[0];
        assert_eq!((r14.subject.as_str(), r14.snippet.as_str()), ("", ""));
        assert!(r14.date > 0);

        // pages: two at a time, then the two older
        let (p1, lo) = list(&mut m, "INBOX", 2, None).unwrap();
        assert_eq!((p1.iter().map(|r| r.uid).collect::<Vec<_>>(), lo), (vec![14, 13], 3));
        let (p2, lo) = list(&mut m, "INBOX", 2, Some(lo)).unwrap();
        assert_eq!((p2.iter().map(|r| r.uid).collect::<Vec<_>>(), lo), (vec![12, 11], 1));
        // an empty folder and one that is not there
        assert!(list(&mut m, "[Gmail]/Cestino", 20, None).unwrap().0.is_empty());
        let e = list(&mut m, "Nope", 20, None).unwrap_err();
        assert!(e.to_string().contains("Unknown Mailbox"), "{e}");
        // the connection is still good after a "no"
        assert_eq!(list(&mut m, "INBOX", 20, None).unwrap().0.len(), 4);
    }

    #[test]
    fn server_read_flag_move() {
        let st = mailbox();
        let mut m = imap_client(&st, PASS).unwrap();
        list(&mut m, "INBOX", 20, None).unwrap();
        let msg = fetch(&mut m, "INBOX", 12).unwrap();
        assert_eq!(msg.text, "Ci vediamo giovedì");
        assert!(msg.html.as_deref().unwrap_or("").contains("<b>"));
        assert_eq!((msg.to.as_str(), msg.cc.as_str(), msg.message_id.as_str()), ("me@example.it, altro@example.org", "terzo@example.net", "<b2@example.com>"));
        assert!(st.lock().unwrap().boxes[0].2[1].flags.contains("\\Seen"), "reading marks it read");
        let msg = fetch(&mut m, "INBOX", 11).unwrap();
        assert_eq!(msg.text, "Prima riga.\n.punto a inizio riga\nfine {5}");
        let msg = fetch(&mut m, "INBOX", 13).unwrap();
        assert_eq!(msg.atts.len(), 1);
        assert_eq!((msg.atts[0].name.as_str(), msg.atts[0].data.as_slice()), ("fattura.pdf", &b"%PDF-1.4\n"[..]));
        assert!(msg.text.contains("Fattura 12"));
        assert!(fetch(&mut m, "INBOX", 999).is_err());

        mark_unread(&mut m, "INBOX", 12).unwrap();
        assert!(!st.lock().unwrap().boxes[0].2[1].flags.contains("\\Seen"));
        set_flag(&mut m, "INBOX", 12, "\\Flagged", true).unwrap();
        assert!(st.lock().unwrap().boxes[0].2[1].flags.contains("\\Flagged"));

        delete(&mut m, "INBOX", 11, Some("[Gmail]/Cestino")).unwrap();
        assert_eq!(st.lock().unwrap().boxes[0].2.len(), 3);
        assert_eq!(st.lock().unwrap().boxes[2].2[0].uid, 11);
        move_to(&mut m, "INBOX", 13, "Lavoro &AOg-").unwrap();
        assert_eq!(st.lock().unwrap().boxes[4].2[0].uid, 13);
        // in the trash already: gone for good
        delete(&mut m, "[Gmail]/Cestino", 11, Some("[Gmail]/Cestino")).unwrap();
        assert!(st.lock().unwrap().boxes[2].2.is_empty());
        // the list follows
        assert_eq!(list(&mut m, "INBOX", 20, None).unwrap().0.iter().map(|r| r.uid).collect::<Vec<_>>(), vec![14, 12]);
    }

    #[test]
    fn server_search_and_append() {
        let st = mailbox();
        let mut m = imap_client(&st, PASS).unwrap();
        let hits = search(&mut m, "INBOX", "fattura", 50).unwrap();
        assert_eq!(hits.iter().map(|r| r.uid).collect::<Vec<_>>(), vec![13]);
        assert_eq!(hits[0].subject, "Fattura");
        assert_eq!(search(&mut m, "INBOX", "example", 2).unwrap().iter().map(|r| r.uid).collect::<Vec<_>>(), vec![14, 13]);
        assert!(search(&mut m, "INBOX", "nonesiste", 50).unwrap().is_empty());
        // other alphabets travel as a literal
        assert!(search(&mut m, "INBOX", "giovedì", 50).unwrap().is_empty());
        assert!(st.lock().unwrap().log.iter().any(|l| l.contains("CHARSET UTF-8")));

        let out = Outgoing { to: vec!["a@b.it".into()], cc: vec!["c@d.it".into()], subject: "Prova è".into(), body: "Ciao\n.riga\n".into(), in_reply_to: String::new(), references: String::new() };
        let raw = build(&acc(PASS), &out);
        m.append("[Gmail]/Posta inviata", &raw).unwrap();
        let (rows, _) = list(&mut m, "[Gmail]/Posta inviata", 20, None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].from.as_str(), rows[0].subject.as_str(), rows[0].snippet.as_str()), ("Eugenio è", "Prova è", "Ciao .riga"));
        let back = fetch(&mut m, "[Gmail]/Posta inviata", rows[0].uid).unwrap();
        assert_eq!((back.to.as_str(), back.cc.as_str(), back.text.as_str()), ("a@b.it", "c@d.it", "Ciao\n.riga"));
    }

    #[test]
    fn server_new_mail() {
        let st = mailbox();
        let mut m = imap_client(&st, PASS).unwrap();
        // the first look only takes note of where the inbox is
        assert_eq!(new_mail(&mut m, 0).unwrap().1, 14);
        let (fresh, top) = new_mail(&mut m, 14).unwrap();
        assert!(fresh.is_empty());
        assert_eq!(top, 14);
        // 12 and 14 are unread, 13 is read
        st.lock().unwrap().boxes[0].2[2].flags = "\\Seen".into();
        let (fresh, top) = new_mail(&mut m, 11).unwrap();
        assert_eq!((fresh.iter().map(|r| r.uid).collect::<Vec<_>>(), top), (vec![14, 12], 14));
        assert_eq!(fresh[1].subject, "Perché no");
        // the last mail was read on another device: nothing to say
        st.lock().unwrap().boxes[0].2[3].flags = "\\Seen".into();
        assert!(new_mail(&mut m, 13).unwrap().0.is_empty());
        // an empty inbox
        st.lock().unwrap().boxes[0].2.clear();
        assert_eq!(new_mail(&mut m, 14).unwrap().1, 14);
    }

    /// (what the server got as mail, the commands)
    fn smtp_server(sock: TcpStream, login_only: bool, got: Arc<Mutex<(Vec<u8>, Vec<String>)>>) {
        let mut w = sock.try_clone().unwrap();
        let mut r = std::io::BufReader::new(sock);
        w.write_all(b"220 smtp.example.it ESMTP ready\r\n").unwrap();
        let mut step = 0;
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let l = line.trim_end().to_string();
            got.lock().unwrap().1.push(l.clone());
            let up = l.to_uppercase();
            let reply: String = if step > 0 {
                // AUTH LOGIN: the name, then the password
                step += 1;
                if step == 2 {
                    "334 UGFzc3dvcmQ6".into()
                } else {
                    step = 0;
                    if b64_decode(&l) == PASS.as_bytes() { "235 2.7.0 Accepted".into() } else { "535 5.7.8 Username and Password not accepted".into() }
                }
            } else if up.starts_with("EHLO") {
                format!("250-smtp.example.it at your service\r\n250-SIZE 35882577\r\n250-8BITMIME\r\n250-AUTH {}\r\n250 SMTPUTF8", if login_only { "LOGIN XOAUTH2" } else { "LOGIN PLAIN XOAUTH2" })
            } else if up.starts_with("AUTH PLAIN") {
                let want = format!("\0me@example.it\0{PASS}");
                if b64_decode(&l[11..]) == want.as_bytes() { "235 2.7.0 Accepted".into() } else { "535 5.7.8 Username and Password not accepted".into() }
            } else if up == "AUTH LOGIN" {
                step = 1;
                "334 VXNlcm5hbWU6".into()
            } else if up.starts_with("MAIL FROM") {
                "250 2.1.0 OK".into()
            } else if up.starts_with("RCPT TO") {
                if l.contains("nobody@") { "550 5.1.1 No such user".into() } else { "250 2.1.5 OK".into() }
            } else if up == "DATA" {
                w.write_all(b"354 Go ahead\r\n").unwrap();
                let mut data = Vec::new();
                loop {
                    let mut b = Vec::new();
                    r.read_until(b'\n', &mut b).unwrap();
                    if b == b".\r\n" {
                        break;
                    }
                    // the extra dot comes off
                    data.extend_from_slice(if b.starts_with(b".") { &b[1..] } else { &b });
                }
                got.lock().unwrap().0 = data;
                "250 2.0.0 OK queued".into()
            } else if up == "QUIT" {
                w.write_all(b"221 2.0.0 closing connection\r\n").unwrap();
                return;
            } else {
                "500 what".into()
            };
            w.write_all(format!("{reply}\r\n").as_bytes()).unwrap();
        }
    }

    fn smtp_try(login_only: bool, pass: &str, to: &[&str], msg: &[u8]) -> (io::Result<()>, Vec<u8>, Vec<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let got = Arc::new(Mutex::new((Vec::new(), Vec::new())));
        let g2 = got.clone();
        let h = std::thread::spawn(move || {
            if let Ok((s, _)) = l.accept() {
                smtp_server(s, login_only, g2);
            }
        });
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let to: Vec<String> = to.iter().map(|x| x.to_string()).collect();
        let r = smtp_session(Box::new(s), true, &acc(pass), &to, msg);
        let _ = h.join();
        let g = got.lock().unwrap();
        (r, g.0.clone(), g.1.clone())
    }

    #[test]
    fn server_send() {
        let out = Outgoing {
            to: vec!["a@b.it".into()],
            cc: vec!["c@d.it".into()],
            subject: "Un oggetto lungo con lettere accentate: perché così è più difficile da spedire bene".into(),
            body: "Ciao,\n.una riga col punto\n\nultima è".into(),
            in_reply_to: "<x@y>".into(),
            references: "<w@y>".into(),
        };
        let raw = build(&acc(PASS), &out);
        assert!(raw.split(|c| *c == b'\n').all(|l| l.len() <= 78), "no line over 78 characters");
        let (r, data, cmds) = smtp_try(false, PASS, &["a@b.it", "c@d.it"], &raw);
        r.expect("send");
        assert_eq!(data, raw, "the server has the mail byte for byte");
        assert!(cmds.iter().any(|c| c.starts_with("AUTH PLAIN")));
        assert_eq!(cmds.iter().filter(|c| c.starts_with("RCPT TO")).count(), 2);
        // what the other side reads
        let p = mailparse::parse_mail(&data).unwrap();
        let get = |k: &str| p.headers.iter().find(|h| h.get_key().eq_ignore_ascii_case(k)).map(|h| h.get_value()).unwrap_or_default();
        assert_eq!(get("Subject"), out.subject);
        assert_eq!(get("From"), "Eugenio è <me@example.it>");
        assert_eq!((get("To"), get("Cc")), ("a@b.it".to_string(), "c@d.it".to_string()));
        assert_eq!(get("References"), "<w@y> <x@y>");
        assert_eq!(p.get_body().unwrap(), "Ciao,\r\n.una riga col punto\r\n\r\nultima è");

        // a server that only knows AUTH LOGIN
        let (r, data, cmds) = smtp_try(true, PASS, &["a@b.it"], b"Subject: x\r\n\r\n.\r\n..\r\nfine");
        r.expect("send with AUTH LOGIN");
        assert_eq!(data, b"Subject: x\r\n\r\n.\r\n..\r\nfine\r\n");
        assert!(cmds.contains(&"AUTH LOGIN".to_string()));

        // wrong password, and an address the server does not know
        let (r, _, _) = smtp_try(false, "wrong", &["a@b.it"], &raw);
        assert_eq!(r.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let (r, _, _) = smtp_try(false, PASS, &["nobody@b.it"], &raw);
        let e = r.unwrap_err().to_string();
        assert!(e.contains("nobody@b.it") && e.contains("No such user"), "{e}");
    }
}
