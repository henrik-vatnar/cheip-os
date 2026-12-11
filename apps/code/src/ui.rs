//! Code on screen: the open files, what the editor shows, the keys, the
//! folder, the problems, the assistant and the terminal.
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};

use super::ai::{self, Ai};
use super::buffer::{chars, Doc, Pos};
use super::lint::{self, Diag};
use super::syntax::{self, Lang};
use super::term::{self, Term};
use super::Win;
use crate::{CodeAiPart, CodeFile, CodeG, CodeLine, CodeProblem, CodeSel, CodeSpan, CodeTab, TermRow, TermSpan};

/// What the system gives the app
pub struct Host {
    pub tr: fn(&str) -> String,
    /// a folder chosen by the user (None: cancelled)
    pub pick_folder: fn(&Win, Box<dyn FnOnce(Option<String>)>),
    pub copy: fn(&str),
    pub paste: fn() -> Option<String>,
    /// the system's Share sheet: title, text
    pub share: fn(&Win, &str, &str),
    pub net_ok: fn() -> bool,
}

pub static HOST: std::sync::OnceLock<Host> = std::sync::OnceLock::new();

fn tr(s: &str) -> String {
    HOST.get().map(|h| (h.tr)(s)).unwrap_or_else(|| s.to_string())
}

struct Open {
    doc: Doc,
    lang: Lang,
    diags: Vec<Diag>,
    checked_by: String,
}

#[derive(Default)]
struct St {
    docs: Vec<Open>,
    at: usize,
    root: PathBuf,
    expanded: BTreeSet<PathBuf>,
    view: (usize, usize),
    hits: Vec<Pos>,
    term: Option<Term>,
    term_size: (usize, usize),
    answer: String,
    ai_mode: i32,
    started: bool,
}

thread_local! {
    static ST: Rc<RefCell<St>> = Rc::new(RefCell::new(St::default()));
    static LINT: slint::Timer = slint::Timer::default();
    static TOAST: slint::Timer = slint::Timer::default();
    static TERM_TICK: slint::Timer = slint::Timer::default();
}

static TERM_NEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// the sample screens: no real shell behind the terminal
static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn st() -> Rc<RefCell<St>> {
    ST.with(|s| s.clone())
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn settings_path() -> PathBuf {
    home().join(".config/cheip-code/settings.json")
}

fn toast(ui: &Win, t: &str) {
    let g = ui.global::<CodeG>();
    g.set_toast(t.into());
    let w = ui.as_weak();
    let t = t.to_string();
    TOAST.with(|tm| {
        tm.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(2600), move || {
            if let Some(ui) = w.upgrade() {
                let g = ui.global::<CodeG>();
                if g.get_toast() == t.as_str() {
                    g.set_toast("".into());
                }
            }
        })
    });
}

// ---------------- what the editor shows ----------------

fn spans_of(text: &str, lang: Lang, state: &mut u8) -> Vec<CodeSpan> {
    let runs = syntax::line(text, lang, state);
    let c: Vec<char> = text.chars().map(|x| if x == '\t' { ' ' } else { x }).collect();
    let mut out = Vec::new();
    let mut at = 0;
    let mut put = |a: usize, b: usize, k: i32, out: &mut Vec<CodeSpan>| {
        if b > a {
            let t: String = c[a..b].iter().collect();
            if k != 0 || !t.trim().is_empty() {
                out.push(CodeSpan { c: a as i32, t: t.into(), k });
            }
        }
    };
    for (a, n, k) in runs {
        if a > at {
            put(at, a, 0, &mut out);
        }
        put(a, (a + n).min(c.len()), k, &mut out);
        at = (a + n).min(c.len());
    }
    put(at, c.len(), 0, &mut out);
    out
}

fn push_view(ui: &Win, s: &St) {
    let g = ui.global::<CodeG>();
    let Some(o) = s.docs.get(s.at) else {
        g.set_has_doc(false);
        g.set_lines(ModelRc::default());
        g.set_total(1);
        return;
    };
    let d = &o.doc;
    let (first, count) = s.view;
    let a = first.saturating_sub(20).min(d.lines.len());
    let b = (first + count + 20).min(d.lines.len());
    // the state carried by block comments, from the top down to the view
    let mut state = 0u8;
    for l in &d.lines[..a] {
        syntax::line(l, o.lang, &mut state);
    }
    let mut v = Vec::with_capacity(b - a);
    for i in a..b {
        let diag = o.diags.iter().filter(|x| x.line == i).map(|x| if x.error { 2 } else { 1 }).max().unwrap_or(0);
        v.push(CodeLine { n: i as i32, spans: ModelRc::new(VecModel::from(spans_of(&d.lines[i], o.lang, &mut state))), diag });
    }
    g.set_lines(ModelRc::new(VecModel::from(v)));
    g.set_total(d.lines.len() as i32);
    g.set_longest(d.lines.iter().map(|l| chars(l)).max().unwrap_or(10).min(2000) as i32);
    g.set_has_doc(true);
    push_cursor(ui, s);
}

fn push_cursor(ui: &Win, s: &St) {
    let g = ui.global::<CodeG>();
    let Some(o) = s.docs.get(s.at) else { return };
    let d = &o.doc;
    g.set_cur_line(d.cur.line as i32);
    g.set_cur_col(d.cur.col as i32);
    g.set_dirty(d.dirty);
    let mut sel = Vec::new();
    if let Some((a, b)) = d.selection() {
        for l in a.line..=b.line {
            let c0 = if l == a.line { a.col as i32 } else { 0 };
            let c1 = if l == b.line { b.col as i32 } else { -1 };
            sel.push(CodeSel { n: l as i32, c0, c1 });
        }
    }
    g.set_has_sel(!sel.is_empty());
    g.set_sel(ModelRc::new(VecModel::from(sel)));
}

fn push_tabs(ui: &Win, s: &St) {
    let g = ui.global::<CodeG>();
    let tabs: Vec<CodeTab> = s.docs.iter().enumerate().map(|(i, o)| CodeTab { name: file_name(&o.doc.path).into(), dirty: o.doc.dirty, on: i == s.at }).collect();
    g.set_tabs(ModelRc::new(VecModel::from(tabs)));
    match s.docs.get(s.at) {
        Some(o) => {
            g.set_title(file_name(&o.doc.path).into());
            g.set_lang(syntax::lang_name(o.lang).into());
        }
        None => {
            g.set_title("".into());
            g.set_lang("".into());
        }
    }
    push_problems(ui, s);
}

fn push_problems(ui: &Win, s: &St) {
    let g = ui.global::<CodeG>();
    let diags = s.docs.get(s.at).map(|o| o.diags.clone()).unwrap_or_default();
    g.set_errors(diags.iter().filter(|d| d.error).count() as i32);
    g.set_warnings(diags.iter().filter(|d| !d.error).count() as i32);
    g.set_checked_by(s.docs.get(s.at).map(|o| o.checked_by.clone()).unwrap_or_default().into());
    let v: Vec<CodeProblem> = diags.iter().map(|d| CodeProblem { line: d.line as i32, col: d.col as i32, msg: d.msg.clone().into(), error: d.error }).collect();
    g.set_problems(ModelRc::new(VecModel::from(v)));
}

/// The cursor stays in view
fn reveal(ui: &Win, s: &St) {
    let g = ui.global::<CodeG>();
    if let Some(o) = s.docs.get(s.at) {
        g.set_reveal_line(o.doc.cur.line as i32);
        g.set_reveal_gen(g.get_reveal_gen() + 1);
    }
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

// ---------------- files ----------------

fn push_files(ui: &Win, s: &St) {
    let mut out = Vec::new();
    fn walk(dir: &Path, depth: i32, s: &St, out: &mut Vec<CodeFile>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut items: Vec<(bool, String, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name == "target" || name == "node_modules" || name == "__pycache__" {
                    return None;
                }
                Some((e.path().is_dir(), name, e.path()))
            })
            .collect();
        items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        for (is_dir, name, path) in items {
            if out.len() > 1500 {
                return;
            }
            let open = is_dir && s.expanded.contains(&path);
            let p = path.to_string_lossy().to_string();
            let shown = !is_dir && s.docs.iter().any(|o| o.doc.path == p);
            out.push(CodeFile { name: name.into(), path: p.into(), dir: is_dir, depth, open: open || shown });
            if open {
                walk(&path, depth + 1, s, out);
            }
        }
    }
    walk(&s.root, 0, s, &mut out);
    let g = ui.global::<CodeG>();
    g.set_root_name(file_name(&s.root.to_string_lossy()).into());
    g.set_files(ModelRc::new(VecModel::from(out)));
}

fn open_file(ui: &Win, path: &str) {
    let sw = st();
    let mut s = sw.borrow_mut();
    if let Some(i) = s.docs.iter().position(|o| o.doc.path == path) {
        s.at = i;
    } else {
        let meta = std::fs::metadata(path).ok();
        if meta.as_ref().is_some_and(|m| m.len() > 4_000_000) {
            drop(s);
            return toast(ui, &tr("This file is too big to edit here"));
        }
        let bytes = std::fs::read(path).unwrap_or_default();
        if bytes.iter().take(8000).any(|b| *b == 0) {
            drop(s);
            return toast(ui, &tr("This is not a text file"));
        }
        let text = String::from_utf8_lossy(&bytes).to_string();
        let lang = syntax::lang_of(path);
        let doc = Doc::new(path, &text);
        let diags = lint::brackets(&doc.lines, lang);
        s.docs.push(Open { doc, lang, diags, checked_by: String::new() });
        s.at = s.docs.len() - 1;
    }
    s.view = (0, 60);
    push_tabs(ui, &s);
    push_view(ui, &s);
    push_files(ui, &s);
    reveal(ui, &s);
}

fn save_doc(ui: &Win, s: &mut St) -> bool {
    let Some(o) = s.docs.get_mut(s.at) else { return false };
    let mut text = o.doc.text();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if let Some(dir) = Path::new(&o.doc.path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(&o.doc.path, text) {
        Ok(_) => {
            o.doc.dirty = false;
            let (path, lang) = (o.doc.path.clone(), o.lang);
            push_tabs(ui, s);
            push_cursor(ui, s);
            check_tools(ui, &path, lang, false);
            true
        }
        Err(e) => {
            toast(ui, &format!("{}: {e}", tr("Could not save")));
            false
        }
    }
}

/// The language's own tools, on the side; the result comes back to that file
fn check_tools(ui: &Win, path: &str, lang: Lang, full: bool) {
    let w = ui.as_weak();
    let path = path.to_string();
    std::thread::spawn(move || {
        let (d, by) = lint::tools(&path, lang, full);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let sw = st();
            let mut s = sw.borrow_mut();
            if let Some(o) = s.docs.iter_mut().find(|o| o.doc.path == path) {
                let mut all = lint::brackets(&o.doc.lines, o.lang);
                for x in d {
                    if !all.contains(&x) {
                        all.push(x);
                    }
                }
                all.sort_by_key(|x| (x.line, x.col));
                o.diags = all;
                o.checked_by = by;
            }
            push_problems(&ui, &s);
            push_view(&ui, &s);
        });
    });
}

/// After a pause in typing: brackets and quotes checked again
fn lint_soon(ui: &Win) {
    let w = ui.as_weak();
    LINT.with(|t| {
        t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(900), move || {
            let Some(ui) = w.upgrade() else { return };
            let sw = st();
            let mut s = sw.borrow_mut();
            let at = s.at;
            if let Some(o) = s.docs.get_mut(at) {
                let tools: Vec<Diag> = o.diags.iter().filter(|d| !d.msg.starts_with('\'')).cloned().collect();
                let mut all = lint::brackets(&o.doc.lines, o.lang);
                // the tools' messages stay until the next save, on lines that still exist
                all.extend(tools.into_iter().filter(|d| d.line < o.doc.lines.len()));
                all.sort_by_key(|x| (x.line, x.col));
                o.diags = all;
            }
            push_problems(&ui, &s);
            push_view(&ui, &s);
        })
    });
}

// ---------------- keys ----------------

fn after_edit(ui: &Win, s: &St, changed: bool) {
    if changed {
        push_view(ui, s);
        push_tabs(ui, s);
        lint_soon(ui);
    } else {
        push_cursor(ui, s);
    }
    reveal(ui, s);
}

/// One key on the editor: true when it was used
fn key(ui: &Win, k: &str, ctrl: bool, shift: bool) -> bool {
    if ctrl && k.eq_ignore_ascii_case("f") {
        ui.global::<CodeG>().set_panel(5);
        return true;
    }
    let sw = st();
    let mut s = sw.borrow_mut();
    if ctrl && k.eq_ignore_ascii_case("s") {
        save_doc(ui, &mut s);
        return true;
    }
    let at = s.at;
    let Some(o) = s.docs.get_mut(at) else { return false };
    let lang = o.lang;
    let d = &mut o.doc;
    let mut changed = true;
    if ctrl {
        match k.to_lowercase().as_str() {
            "z" if shift => changed = d.redo(),
            "z" => changed = d.undo(),
            "y" => changed = d.redo(),
            "a" => {
                d.select_all();
                changed = false;
            }
            "c" => {
                let t = d.selected_text();
                if let Some(h) = HOST.get() {
                    (h.copy)(&t);
                }
                changed = false;
            }
            "x" => {
                let t = d.selected_text();
                if let Some(h) = HOST.get() {
                    (h.copy)(&t);
                }
                changed = d.delete_selection();
            }
            "v" => match HOST.get().and_then(|h| (h.paste)()) {
                Some(t) => d.insert(&t),
                None => changed = false,
            },
            "/" => d.toggle_comment(syntax::comment_mark(lang)),
            "d" => {
                let l = d.lines[d.cur.line].clone();
                let line = d.cur.line;
                d.place(Pos { line, col: d.line_len(line) }, false);
                d.insert(&format!("\n{l}"));
            }
            _ => return false,
        }
        after_edit(ui, &s, changed);
        return true;
    }
    match k {
        "\u{8}" => d.backspace(),
        "\u{7f}" => d.delete(),
        "\n" | "\r" => d.newline(),
        "\t" => d.indent(shift),
        "\u{19}" => d.indent(true),
        "\u{f700}" => {
            d.up(shift);
            changed = false;
        }
        "\u{f701}" => {
            d.down(shift);
            changed = false;
        }
        "\u{f702}" => {
            d.left(shift);
            changed = false;
        }
        "\u{f703}" => {
            d.right(shift);
            changed = false;
        }
        "\u{f729}" => {
            d.home(shift);
            changed = false;
        }
        "\u{f72b}" => {
            d.end(shift);
            changed = false;
        }
        "\u{f72c}" => {
            for _ in 0..20 {
                d.up(shift);
            }
            changed = false;
        }
        "\u{f72d}" => {
            for _ in 0..20 {
                d.down(shift);
            }
            changed = false;
        }
        "\u{1b}" => {
            d.anchor = None;
            changed = false;
        }
        t if t.chars().all(|c| !c.is_control() || c == '\n') && !t.is_empty() && !t.chars().any(|c| ('\u{f700}'..='\u{f8ff}').contains(&c)) => {
            if chars(t) == 1 {
                d.type_char(t);
            } else {
                d.insert(t);
            }
        }
        _ => return false,
    }
    after_edit(ui, &s, changed);
    true
}

/// A key of the row above the keyboard
fn edit(ui: &Win, k: &str) {
    match k {
        "⇥" => {
            key(ui, "\t", false, false);
        }
        "←" => {
            key(ui, "\u{f702}", false, false);
        }
        "→" => {
            key(ui, "\u{f703}", false, false);
        }
        "↑" => {
            key(ui, "\u{f700}", false, false);
        }
        "↓" => {
            key(ui, "\u{f701}", false, false);
        }
        "⤺" => {
            key(ui, "z", true, false);
        }
        "⤻" => {
            key(ui, "y", true, false);
        }
        "//" => {
            key(ui, "/", true, false);
        }
        "\u{0}discard" | "\u{0}save-close" => {
            let i = ui.global::<CodeG>().get_ask_close();
            ui.global::<CodeG>().set_ask_close(-1);
            let sw = st();
            let mut s = sw.borrow_mut();
            if i < 0 || i as usize >= s.docs.len() {
                return;
            }
            if k.ends_with("save-close") {
                let keep = s.at;
                s.at = i as usize;
                if !save_doc(ui, &mut s) {
                    s.at = keep;
                    return;
                }
                s.at = keep;
            }
            close_doc(ui, &mut s, i as usize);
        }
        t => {
            key(ui, t, false, false);
        }
    }
}

fn close_doc(ui: &Win, s: &mut St, i: usize) {
    s.docs.remove(i);
    if s.at >= s.docs.len() {
        s.at = s.docs.len().saturating_sub(1);
    } else if s.at > i {
        s.at -= 1;
    }
    s.view = (0, 60);
    push_tabs(ui, s);
    push_view(ui, s);
    push_files(ui, s);
}

// ---------------- the terminal ----------------

fn push_term(ui: &Win, s: &St) {
    let Some(t) = s.term.as_ref() else { return };
    let Ok(mut sc) = t.screen.lock() else { return };
    sc.dirty = false;
    let col = |c: u32| slint::Color::from_argb_encoded(c);
    let rows: Vec<TermRow> = sc
        .grid
        .iter()
        .map(|r| {
            let mut spans: Vec<TermSpan> = Vec::new();
            let mut i = 0;
            // the last cell that is not a plain blank
            let end = r.iter().rposition(|c| c.ch != ' ' || c.bg != term::BG).map(|x| x + 1).unwrap_or(0);
            while i < end {
                let c = r[i];
                let mut j = i;
                let mut text = String::new();
                while j < end && r[j].fg == c.fg && r[j].bg == c.bg && r[j].bold == c.bold {
                    text.push(r[j].ch);
                    j += 1;
                }
                if !(text.trim().is_empty() && c.bg == term::BG) {
                    spans.push(TermSpan { x: i as i32, t: text.into(), fg: col(c.fg), bg: if c.bg == term::BG { slint::Color::from_argb_u8(0, 0, 0, 0) } else { col(c.bg) }, bold: c.bold });
                }
                i = j;
            }
            TermRow { spans: ModelRc::new(VecModel::from(spans)) }
        })
        .collect();
    let g = ui.global::<CodeG>();
    g.set_term(ModelRc::new(VecModel::from(rows)));
    g.set_term_cx(sc.cx as i32);
    g.set_term_cy(sc.cy as i32);
    g.set_term_cursor(sc.cursor_on);
}

fn term_start(ui: &Win, s: &mut St, cols: usize, rows: usize) {
    let dir = s.root.to_string_lossy().to_string();
    match Term::start(&dir, cols, rows, || TERM_NEW.store(true, std::sync::atomic::Ordering::Relaxed)) {
        Ok(t) => {
            s.term = Some(t);
            // the screen is drawn at most 30 times a second, only when it changed
            let w = ui.as_weak();
            TERM_TICK.with(|tm| {
                tm.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(33), move || {
                    if !TERM_NEW.swap(false, std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let Some(ui) = w.upgrade() else { return };
                    let sw = st();
                    let mut s = sw.borrow_mut();
                    if s.term.as_ref().is_some_and(|t| !t.alive()) {
                        s.term = None;
                        ui.global::<CodeG>().set_term(ModelRc::default());
                        return;
                    }
                    push_term(&ui, &s);
                })
            });
        }
        Err(e) => toast(ui, &format!("{}: {e}", tr("The terminal could not start"))),
    }
}

// ---------------- the assistant ----------------

fn load_settings(ui: &Win) {
    let g = ui.global::<CodeG>();
    let v: serde_json::Value = std::fs::read_to_string(settings_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    g.set_ai_endpoint(s("endpoint").into());
    g.set_ai_model(s("model").into());
    g.set_ai_key(s("key").into());
    if let Some(f) = v["font"].as_i64() {
        g.set_font_size(f.clamp(9, 28) as i32);
    }
    g.set_ai_ready(!s("key").trim().is_empty());
    if let Some(r) = v["root"].as_str().filter(|r| Path::new(r).is_dir()) {
        st().borrow_mut().root = PathBuf::from(r);
    }
}

fn save_settings(ui: &Win) {
    let g = ui.global::<CodeG>();
    let v = serde_json::json!({
        "endpoint": g.get_ai_endpoint().trim(),
        "model": g.get_ai_model().trim(),
        "key": g.get_ai_key().trim(),
        "font": g.get_font_size(),
        "root": st().borrow().root.to_string_lossy(),
    });
    let p = settings_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap_or_default());
    // the key is only for this user
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    g.set_ai_ready(!g.get_ai_key().trim().is_empty());
}

fn ask_ai(ui: &Win, mode: i32) {
    let g = ui.global::<CodeG>();
    if g.get_ai_key().trim().is_empty() {
        g.set_panel(6);
        return toast(ui, &tr("Add your API key first"));
    }
    if HOST.get().is_some_and(|h| !(h.net_ok)()) {
        return toast(ui, &tr("Code is not allowed to use the network (Settings, Apps)"));
    }
    let (file, lang, code, sel, problems) = {
        let s = st();
        let s = s.borrow();
        let Some(o) = s.docs.get(s.at) else {
            drop(s);
            if mode != 0 {
                return toast(ui, &tr("Open a file first"));
            }
            return run_ai(ui, mode, "You are the coding assistant of the Code editor on Cheip OS, a Linux phone.".into(), g.get_ai_question().to_string());
        };
        let probs: Vec<String> = o.diags.iter().map(|d| format!("line {}: {}", d.line + 1, d.msg)).collect();
        (file_name(&o.doc.path), syntax::lang_name(o.lang).to_string(), o.doc.text(), o.doc.selected_text(), probs.join("\n"))
    };
    let code: String = code.chars().take(60_000).collect();
    let task = match mode {
        1 => "Fix the problems in this file. Answer with one short sentence, then the whole corrected file in one fenced code block.".to_string(),
        2 => format!("Explain {} simply and briefly.", if sel.is_empty() { "this file" } else { "the selected code" }),
        3 => format!("Improve {} (clarity, speed, safety) without changing what it does. One short sentence, then the improved code in one fenced code block.", if sel.is_empty() { "this file" } else { "the selected code" }),
        4 => "Write tests for this code in the usual way for its language. Answer with the tests in one fenced code block.".to_string(),
        _ => g.get_ai_question().to_string(),
    };
    let q = format!(
        "File: {file} ({lang})\n\n```\n{code}\n```\n{}{}\n\n{task}",
        if sel.is_empty() { String::new() } else { format!("\nSelected:\n```\n{sel}\n```\n") },
        if problems.is_empty() { String::new() } else { format!("\nProblems found:\n{problems}\n") }
    );
    run_ai(ui, mode, "You are the coding assistant of the Code editor on Cheip OS, a Linux phone. Be brief and exact. Put code in fenced blocks.".into(), q);
}

fn run_ai(ui: &Win, mode: i32, system: String, q: String) {
    let g = ui.global::<CodeG>();
    let a = Ai { endpoint: g.get_ai_endpoint().to_string(), key: g.get_ai_key().to_string(), model: g.get_ai_model().to_string() };
    g.set_ai_busy(true);
    g.set_ai_has_code(false);
    g.set_panel(4);
    st().borrow_mut().ai_mode = mode;
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let r = a.ask(&system, &q);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = w.upgrade() else { return };
            let g = ui.global::<CodeG>();
            g.set_ai_busy(false);
            match r {
                Ok(t) => {
                    g.set_ai_has_code(!ai::code_blocks(&t).is_empty());
                    set_answer(&g, &t);
                    st().borrow_mut().answer = t;
                }
                Err(e) => set_answer(&g, &format!("{}\n\n{e}", tr("The assistant did not answer."))),
            }
        });
    });
}

// ---------------- the wiring ----------------

pub fn wire(ui: &Win) {
    let g = ui.global::<CodeG>();
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        let code = home().join("Code");
        let _ = std::fs::create_dir_all(&code);
        s.root = if code.is_dir() { code } else { home() };
        s.view = (0, 60);
    }
    let w = ui.as_weak();
    g.on_opened(move || {
        let Some(ui) = w.upgrade() else { return };
        let first = !st().borrow().started;
        if first {
            st().borrow_mut().started = true;
            load_settings(&ui);
        }
        let s = st();
        let s = s.borrow();
        push_files(&ui, &s);
        push_tabs(&ui, &s);
        push_view(&ui, &s);
    });
    let w = ui.as_weak();
    g.on_key(move |k, ctrl, shift| w.upgrade().is_some_and(|ui| key(&ui, &k, ctrl, shift)));
    let w = ui.as_weak();
    g.on_edit(move |k| {
        if let Some(ui) = w.upgrade() {
            edit(&ui, &k);
        }
    });
    let w = ui.as_weak();
    g.on_tap(move |line, col, extend| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let at = s.at;
        if let Some(o) = s.docs.get_mut(at) {
            o.doc.place(Pos { line: line.max(0) as usize, col: col.max(0) as usize }, extend);
        }
        push_cursor(&ui, &s);
    });
    let w = ui.as_weak();
    g.on_hold(move |line, col| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let at = s.at;
        if let Some(o) = s.docs.get_mut(at) {
            o.doc.select_word(Pos { line: line.max(0) as usize, col: col.max(0) as usize });
        }
        push_cursor(&ui, &s);
    });
    let w = ui.as_weak();
    g.on_view(move |first, count| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let (f, c) = (first.max(0) as usize, count.max(1) as usize);
        let (of, oc) = s.view;
        // redrawn only when the view leaves what is already laid out
        if f + c + 5 > of + oc + 20 || f + 5 < of.saturating_sub(0) || s.view == (0, 0) {
            s.view = (f.saturating_sub(10), c + 20);
            push_view(&ui, &s);
        }
    });
    let w = ui.as_weak();
    g.on_pick_tab(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        if (i as usize) < s.docs.len() {
            s.at = i as usize;
            s.view = (0, 60);
            push_tabs(&ui, &s);
            push_view(&ui, &s);
            reveal(&ui, &s);
        }
    });
    let w = ui.as_weak();
    g.on_close_tab(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let Some(o) = s.docs.get(i as usize) else { return };
        if o.doc.dirty {
            ui.global::<CodeG>().set_ask_close(i);
            return;
        }
        close_doc(&ui, &mut s, i as usize);
    });
    let w = ui.as_weak();
    g.on_open_file(move |p| {
        if let Some(ui) = w.upgrade() {
            open_file(&ui, &p);
        }
    });
    let w = ui.as_weak();
    g.on_toggle_dir(move |p| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let p = PathBuf::from(p.as_str());
        if !s.expanded.remove(&p) {
            s.expanded.insert(p);
        }
        push_files(&ui, &s);
    });
    let w = ui.as_weak();
    g.on_open_folder(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some(h) = HOST.get() else { return };
        let w2 = ui.as_weak();
        (h.pick_folder)(&ui, Box::new(move |dir| {
            let (Some(ui), Some(dir)) = (w2.upgrade(), dir) else { return };
            {
                let sw = st();
                let mut s = sw.borrow_mut();
                s.root = PathBuf::from(dir);
                s.expanded.clear();
                push_files(&ui, &s);
            }
            save_settings(&ui);
        }));
    });
    let w = ui.as_weak();
    g.on_new_name(move || {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<CodeG>();
        let name = g.get_name_text().trim().trim_start_matches('/').to_string();
        let mode = g.get_naming();
        if name.is_empty() || name.contains("..") {
            return;
        }
        g.set_naming(0);
        let sw = st();
        let mut s = sw.borrow_mut();
        // next to the open file, or in the folder
        let base = s.docs.get(s.at).and_then(|o| Path::new(&o.doc.path).parent().map(|p| p.to_path_buf())).filter(|_| mode >= 3).unwrap_or_else(|| s.root.clone());
        let path = base.join(&name);
        match mode {
            1 => {
                if path.exists() {
                    drop(s);
                    return toast(&ui, &tr("A file with this name is already there"));
                }
                if let Some(d) = path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::write(&path, "");
                drop(s);
                open_file(&ui, &path.to_string_lossy());
            }
            2 => {
                let _ = std::fs::create_dir_all(&path);
                s.expanded.insert(path);
                push_files(&ui, &s);
            }
            3 | 4 => {
                let at = s.at;
                let Some(o) = s.docs.get_mut(at) else { return };
                let old = o.doc.path.clone();
                o.doc.path = path.to_string_lossy().to_string();
                o.lang = syntax::lang_of(&o.doc.path);
                if mode == 3 && std::fs::rename(&old, &path).is_err() {
                    o.doc.path = old;
                    drop(s);
                    return toast(&ui, &tr("Could not rename it"));
                }
                if mode == 4 {
                    save_doc(&ui, &mut s);
                }
                push_tabs(&ui, &s);
                push_view(&ui, &s);
                push_files(&ui, &s);
            }
            _ => {}
        }
    });
    let w = ui.as_weak();
    g.on_save(move || {
        let Some(ui) = w.upgrade() else { return };
        if ui.global::<CodeG>().get_panel() == 6 {
            save_settings(&ui);
            return toast(&ui, &tr("Saved"));
        }
        let sw = st();
        let mut s = sw.borrow_mut();
        if save_doc(&ui, &mut s) {
            drop(s);
            toast(&ui, &tr("Saved"));
        }
    });
    let w = ui.as_weak();
    g.on_export(move || {
        let Some(ui) = w.upgrade() else { return };
        let (path, text) = {
            let s = st();
            let s = s.borrow();
            let Some(o) = s.docs.get(s.at) else { return };
            (o.doc.path.clone(), o.doc.text())
        };
        // a copy in Downloads, and the text to share
        let dl = home().join("Downloads");
        let _ = std::fs::create_dir_all(&dl);
        let _ = std::fs::write(dl.join(file_name(&path)), &text);
        if let Some(h) = HOST.get() {
            (h.share)(&ui, &file_name(&path), &text);
        }
        toast(&ui, &tr("A copy is in Downloads"));
    });
    let w = ui.as_weak();
    g.on_check(move || {
        let Some(ui) = w.upgrade() else { return };
        let (path, lang) = {
            let sw = st();
            let mut s = sw.borrow_mut();
            if s.docs.get(s.at).is_some_and(|o| o.doc.dirty) {
                save_doc(&ui, &mut s);
            }
            let Some(o) = s.docs.get(s.at) else { return };
            (o.doc.path.clone(), o.lang)
        };
        toast(&ui, &tr("Checking…"));
        check_tools(&ui, &path, lang, true);
    });
    let w = ui.as_weak();
    g.on_goto(move |line, col| {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let at = s.at;
        if let Some(o) = s.docs.get_mut(at) {
            o.doc.place(Pos { line: line.max(0) as usize, col: col.max(0) as usize }, false);
        }
        push_cursor(&ui, &s);
        reveal(&ui, &s);
    });
    // ---- find and replace ----
    let w = ui.as_weak();
    g.on_find_next(move |fwd| {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<CodeG>();
        let what = g.get_find_text().to_string();
        let case = g.get_find_case();
        let sw = st();
        let mut s = sw.borrow_mut();
        let at = s.at;
        let Some(o) = s.docs.get_mut(at) else { return };
        let hits = o.doc.find_all(&what, case);
        if hits.is_empty() {
            g.set_find_count(tr("none").into());
            return;
        }
        let cur = o.doc.selection().map(|(a, _)| a).unwrap_or(o.doc.cur);
        let i = if fwd { hits.iter().position(|p| *p > cur).unwrap_or(0) } else { hits.iter().rposition(|p| *p < cur).unwrap_or(hits.len() - 1) };
        let p = hits[i];
        o.doc.place(p, false);
        o.doc.place(Pos { col: p.col + chars(&what), ..p }, true);
        g.set_find_count(format!("{}/{}", i + 1, hits.len()).into());
        s.hits = hits;
        push_cursor(&ui, &s);
        reveal(&ui, &s);
    });
    g.on_find(|_| {});
    let w = ui.as_weak();
    g.on_replace(move |all| {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<CodeG>();
        let (what, with, case) = (g.get_find_text().to_string(), g.get_replace_text().to_string(), g.get_find_case());
        let n = {
            let sw = st();
            let mut s = sw.borrow_mut();
            let at = s.at;
            let Some(o) = s.docs.get_mut(at) else { return };
            let n = o.doc.replace(&what, &with, all, case);
            after_edit(&ui, &s, n > 0);
            n
        };
        if all {
            toast(&ui, &format!("{n} {}", tr("replaced")));
        } else {
            g.invoke_find_next(true);
        }
    });
    // ---- the assistant ----
    let w = ui.as_weak();
    g.on_ai(move |mode| {
        if let Some(ui) = w.upgrade() {
            ask_ai(&ui, mode);
        }
    });
    let w = ui.as_weak();
    g.on_ai_apply(move || {
        let Some(ui) = w.upgrade() else { return };
        let sw = st();
        let mut s = sw.borrow_mut();
        let Some(code) = ai::code_blocks(&s.answer).into_iter().next() else { return };
        let (mode, at) = (s.ai_mode, s.at);
        let Some(o) = s.docs.get_mut(at) else { return };
        // a fix of the whole file replaces the whole file
        if o.doc.selection().is_none() && mode == 1 {
            o.doc.select_all();
        }
        o.doc.insert(&code);
        after_edit(&ui, &s, true);
        drop(s);
        ui.global::<CodeG>().set_panel(0);
    });
    let w = ui.as_weak();
    g.on_ai_save(move || {
        let Some(ui) = w.upgrade() else { return };
        let code = ai::code_blocks(&st().borrow().answer).into_iter().next().unwrap_or_default();
        let root = st().borrow().root.clone();
        let mut n = 1;
        let path = loop {
            let p = root.join(format!("assistant-{n}.txt"));
            if !p.exists() {
                break p;
            }
            n += 1;
        };
        let _ = std::fs::write(&path, code);
        open_file(&ui, &path.to_string_lossy());
        ui.global::<CodeG>().set_panel(0);
    });
    let w = ui.as_weak();
    g.on_font(move |d| {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<CodeG>();
        g.set_font_size((g.get_font_size() + d).clamp(9, 28));
        save_settings(&ui);
    });
    // ---- the terminal ----
    let w = ui.as_weak();
    g.on_term_size(move |cols, rows| {
        let Some(ui) = w.upgrade() else { return };
        if DEMO.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let sw = st();
        let mut s = sw.borrow_mut();
        let size = (cols.max(10) as usize, rows.max(4) as usize);
        s.term_size = size;
        match s.term.as_mut() {
            Some(t) => t.resize(size.0, size.1),
            None => term_start(&ui, &mut s, size.0, size.1),
        }
        TERM_NEW.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let w = ui.as_weak();
    g.on_term_key(move |k| {
        let Some(ui) = w.upgrade() else { return };
        let g = ui.global::<CodeG>();
        let ctrl = g.get_term_ctrl();
        if ctrl {
            g.set_term_ctrl(false);
        }
        let sw = st();
        let mut s = sw.borrow_mut();
        if s.term.is_none() {
            let (c, r) = s.term_size;
            term_start(&ui, &mut s, c.max(40), r.max(12));
        }
        if let Some(t) = s.term.as_mut() {
            t.write(&term::key_bytes(&k, ctrl));
        }
    });
    let w = ui.as_weak();
    g.on_term_paste(move || {
        let _ = w.upgrade();
        if let Some(t) = HOST.get().and_then(|h| (h.paste)()) {
            if let Some(term) = st().borrow_mut().term.as_mut() {
                term.write(t.as_bytes());
            }
        }
    });
}

/// The Store forgets the app: the terminal stops
pub fn stop() {
    let sw = st();
    let mut s = sw.borrow_mut();
    s.term = None;
    TERM_TICK.with(|t| t.stop());
}

/// Sample work for the Store pictures and the layout checks: a small
/// project, a file with a problem, the terminal, the assistant
pub fn demo(ui: &Win, mode: &str) {
    DEMO.store(true, std::sync::atomic::Ordering::Relaxed);
    ui.global::<CodeG>().set_demo(true);
    let root = home().join("Code/weather-bot");
    let _ = std::fs::create_dir_all(root.join("src"));
    let main = root.join("src/main.rs");
    let _ = std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"weather-bot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nureq = { version = \"2\", features = [\"json\"] }\nserde_json = \"1\"\n",
    );
    let _ = std::fs::write(root.join("README.md"), "# Weather bot\n\nTells the weather of a city, every morning.\n");
    let _ = std::fs::write(root.join("deploy.sh"), "#!/bin/sh\n# build and copy to the phone\ncargo build --release\nscp target/release/weather-bot user@172.16.42.1:\n");
    let _ = std::fs::write(
        &main,
        "use serde_json::Value;\n\n/// The temperature of a city, from Open-Meteo\nfn temperature(lat: f64, lon: f64) -> Option<f64> {\n    let url = format!(\n        \"https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m\"\n    );\n    let v: Value = ureq::get(&url).call().ok()?.into_json().ok()?;\n    v[\"current\"][\"temperature_2m\"].as_f64()\n}\n\nfn main() {\n    // Sesto Calende\n    let (lat, lon) = (45.7275, 8.6321);\n    match temperature(lat, lon) {\n        Some(t) => println!(\"It is {t:.1} °C outside\"),\n        None => eprintln!(\"No weather right now\"),\n    }\n    let days = vec![\"Mon\", \"Tue\", \"Wed\";\n    for d in &days {\n        println!(\"{d}\");\n    }\n}\n",
    );
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        s.root = home().join("Code/weather-bot");
        s.expanded.insert(root.join("src"));
        s.started = true;
    }
    open_file(ui, &root.join("README.md").to_string_lossy());
    open_file(ui, &main.to_string_lossy());
    let g = ui.global::<CodeG>();
    {
        let sw = st();
        let mut s = sw.borrow_mut();
        let at = s.at;
        if let Some(o) = s.docs.get_mut(at) {
            o.doc.place(Pos { line: 18, col: 20 }, false);
            o.checked_by = "cargo".into();
            o.diags.clear();
            o.diags.push(Diag { line: 18, col: 39, msg: "error: expected one of `,`, `.`, `?`, `]`, or an operator, found `;`".into(), error: true });
            o.diags.sort_by_key(|d| (d.line, d.col));
        }
        push_problems(ui, &s);
        push_view(ui, &s);
    }
    g.set_ai_ready(true);
    match mode {
        "files" => g.set_panel(1),
        "problems" => g.set_panel(3),
        "ai" => {
            g.set_panel(4);
            let a = "The vec! on line 19 is missing its closing bracket before the semicolon.\n\n```rust\nlet days = vec![\"Mon\", \"Tue\", \"Wed\"];\n```\n\nThe rest of the file is fine: `temperature` returns None when the network or the answer fails, and main prints either case.";
            set_answer(&g, a);
            g.set_ai_has_code(true);
            st().borrow_mut().answer = a.into();
        }
        "term" => {
            g.set_panel(2);
            let sw = st();
            let mut s = sw.borrow_mut();
            let mut sc = term::Screen::new(52, 18);
            let mut p = vte::Parser::new();
            p.advance(&mut sc, b"\x1b[1;32mcheip@cheip\x1b[0m:\x1b[1;34m~/Code/weather-bot\x1b[0m$ cargo run -q\r\nIt is 7.4 \xc2\xb0C outside\r\nMon\r\nTue\r\nWed\r\n\x1b[1;32mcheip@cheip\x1b[0m:\x1b[1;34m~/Code/weather-bot\x1b[0m$ uname -sm\r\nLinux armv7l\r\n\x1b[1;32mcheip@cheip\x1b[0m:\x1b[1;34m~/Code/weather-bot\x1b[0m$ ls\r\n\x1b[1;34msrc\x1b[0m  Cargo.toml  README.md  \x1b[1;32mdeploy.sh\x1b[0m\r\n\x1b[1;32mcheip@cheip\x1b[0m:\x1b[1;34m~/Code/weather-bot\x1b[0m$ ");
            // shown like a live one, without a shell behind it
            let screen = std::sync::Arc::new(std::sync::Mutex::new(sc));
            drop(s);
            show_screen(ui, &screen);
        }
        _ => g.set_panel(0),
    }
}

/// The answer as prose and code blocks, so code reads like code
fn set_answer(g: &CodeG, text: &str) {
    g.set_ai_answer(text.into());
    let mut parts: Vec<CodeAiPart> = Vec::new();
    let mut buf = String::new();
    let mut code = false;
    let mut flush = |buf: &mut String, code: bool, parts: &mut Vec<CodeAiPart>| {
        let t = buf.trim_matches('\n').to_string();
        if !t.trim().is_empty() {
            let t = if code { t } else { t.replace('`', "") };
            parts.push(CodeAiPart { code, t: t.into() });
        }
        buf.clear();
    };
    for l in text.lines() {
        if l.trim_start().starts_with("```") {
            flush(&mut buf, code, &mut parts);
            code = !code;
            continue;
        }
        buf.push_str(l);
        buf.push('\n');
    }
    flush(&mut buf, code, &mut parts);
    g.set_ai_parts(ModelRc::new(VecModel::from(parts)));
}

fn show_screen(ui: &Win, screen: &std::sync::Arc<std::sync::Mutex<term::Screen>>) {
    let col = |c: u32| slint::Color::from_argb_encoded(c);
    let Ok(sc) = screen.lock() else { return };
    let rows: Vec<TermRow> = sc
        .grid
        .iter()
        .map(|r| {
            let mut spans = Vec::new();
            let mut i = 0;
            let end = r.iter().rposition(|c| c.ch != ' ').map(|x| x + 1).unwrap_or(0);
            while i < end {
                let c = r[i];
                let mut j = i;
                let mut t = String::new();
                while j < end && r[j].fg == c.fg && r[j].bold == c.bold {
                    t.push(r[j].ch);
                    j += 1;
                }
                spans.push(TermSpan { x: i as i32, t: t.into(), fg: col(c.fg), bg: slint::Color::from_argb_u8(0, 0, 0, 0), bold: c.bold });
                i = j;
            }
            TermRow { spans: ModelRc::new(VecModel::from(spans)) }
        })
        .collect();
    let g = ui.global::<CodeG>();
    g.set_term(ModelRc::new(VecModel::from(rows)));
    g.set_term_cx(sc.cx as i32);
    g.set_term_cy(sc.cy as i32);
    g.set_term_cursor(true);
}
