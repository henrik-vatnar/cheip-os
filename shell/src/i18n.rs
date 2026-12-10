//! Words the Rust code shows (Settings rows, page titles), translated with
//! the same files as the interface: translations/<lang>/LC_MESSAGES/cheip-shell.po,
//! built into the program (build.rs lists them). The interface's own words
//! (@tr in the .slint files) are switched by Slint itself.

use std::collections::HashMap;
use std::sync::Mutex;

include!(concat!(env!("OUT_DIR"), "/langs.rs"));

static CUR: Mutex<Option<(String, HashMap<String, String>)>> = Mutex::new(None);

/// The languages there is a file for: (code, name in that language)
pub fn languages() -> Vec<(&'static str, &'static str)> {
    let mut v = vec![("en", "English")];
    v.extend(LANGS.iter().map(|(code, name, _)| (*code, *name)));
    v
}

fn unescape(s: &str) -> String {
    s.replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\")
}

fn parse(po: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut id: Option<String> = None;
    // entries with a context (the one-letter weekdays) are Slint's alone
    let mut ctx = false;
    for line in po.lines() {
        if line.starts_with("msgctxt ") {
            ctx = true;
        } else if let Some(v) = line.strip_prefix("msgid \"").and_then(|v| v.strip_suffix('"')) {
            id = if ctx { None } else { Some(unescape(v)) };
            ctx = false;
        } else if let Some(v) = line.strip_prefix("msgstr \"").and_then(|v| v.strip_suffix('"')) {
            if let Some(k) = id.take() {
                if !k.is_empty() && !v.is_empty() {
                    map.insert(k, unescape(v));
                }
            }
        }
    }
    map
}

/// Switch the language of the Rust words and of the interface ("en" or "":
/// the words as written)
pub fn set(lang: &str) {
    let found = LANGS.iter().find(|(code, _, _)| *code == lang);
    *CUR.lock().unwrap_or_else(|e| e.into_inner()) = found.map(|(code, _, po)| (code.to_string(), parse(po)));
    let _ = slint::select_bundled_translation(if found.is_some() { lang } else { "" });
}

/// The current language code ("en" when none is set)
pub fn current() -> String {
    CUR.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(c, _)| c.clone()).unwrap_or_else(|| "en".into())
}

/// The word in the current language, or as written when there is no
/// translation for it
pub fn tr(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    CUR.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|(_, m)| m.get(s).cloned()).unwrap_or_else(|| s.to_string())
}
