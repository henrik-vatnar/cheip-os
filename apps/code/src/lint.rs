//! Problems in the code: what the language's own tools say (the Rust
//! compiler, Python, Node, the shell, gcc), plus a check of brackets and
//! quotes that works for every language and needs no tool.
use super::syntax::Lang;
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct Diag {
    /// 0-based
    pub line: usize,
    pub col: usize,
    pub msg: String,
    /// true: an error, false: a warning
    pub error: bool,
}

/// Brackets that do not close, close the wrong one or close nothing
pub fn brackets(lines: &[String], lang: Lang) -> Vec<Diag> {
    let mut out = Vec::new();
    let mut stack: Vec<(char, usize, usize)> = Vec::new();
    let mut st = 0u8;
    for (i, l) in lines.iter().enumerate() {
        // strings and comments do not count
        let spans = super::syntax::line(l, lang, &mut st);
        let skip = |col: usize| spans.iter().any(|(a, n, k)| (*k == 2 || *k == 3) && col >= *a && col < a + n);
        for (j, c) in l.chars().enumerate() {
            if skip(j) {
                continue;
            }
            match c {
                '(' | '[' | '{' => stack.push((c, i, j)),
                ')' | ']' | '}' => {
                    let want = match c {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    match stack.pop() {
                        Some((o, _, _)) if o == want => {}
                        Some((o, ol, oc)) => {
                            out.push(Diag { line: i, col: j, msg: format!("'{c}' closes '{o}' opened on line {}", ol + 1), error: true });
                            let _ = oc;
                        }
                        None => out.push(Diag { line: i, col: j, msg: format!("'{c}' closes nothing"), error: true }),
                    }
                }
                _ => {}
            }
        }
    }
    for (o, l, c) in stack.into_iter().take(5) {
        out.push(Diag { line: l, col: c, msg: format!("'{o}' is never closed"), error: true });
    }
    out.truncate(50);
    out
}

fn which(p: &str) -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| Path::new(d).join(p).exists())
}

/// "file:line:col: message" lines, the way compilers print them
fn parse_lines(text: &str, file: &str) -> Vec<Diag> {
    let name = Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut out = Vec::new();
    for l in text.lines() {
        let Some(rest) = l.find(&name).map(|i| &l[i + name.len()..]) else { continue };
        let mut it = rest.trim_start_matches(':').splitn(3, ':');
        let (Some(a), Some(b)) = (it.next(), it.next()) else { continue };
        let Ok(line) = a.trim().parse::<usize>() else { continue };
        let (col, msg) = match b.trim().parse::<usize>() {
            Ok(c) => (c, it.next().unwrap_or("").trim().to_string()),
            Err(_) => (1, format!("{b}{}", it.next().map(|x| format!(":{x}")).unwrap_or_default()).trim().to_string()),
        };
        let error = !msg.to_lowercase().starts_with("warning");
        out.push(Diag { line: line.saturating_sub(1), col: col.saturating_sub(1), msg, error });
    }
    out
}

/// The language's own check of a saved file; empty when the tool is not on
/// the phone. Slow tools (cargo) only when asked
pub fn tools(path: &str, lang: Lang, full: bool) -> (Vec<Diag>, String) {
    let run = |cmd: &str, args: &[&str], dir: Option<&Path>| -> Option<String> {
        if !which(cmd) {
            return None;
        }
        let mut c = Command::new(cmd);
        c.args(args);
        if let Some(d) = dir {
            c.current_dir(d);
        }
        let o = c.output().ok()?;
        Some(format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (out, tool) = match lang {
        Lang::Python => (run("python3", &["-m", "py_compile", path], None), "Python"),
        Lang::Js => (run("node", &["--check", path], None), "Node"),
        Lang::Shell => (run("sh", &["-n", path], None), "sh"),
        Lang::C => (run("gcc", &["-fsyntax-only", path], None).or_else(|| run("clang", &["-fsyntax-only", path], None)), "gcc"),
        Lang::Rust if full => {
            // the crate the file belongs to
            let mut d = Path::new(path).parent().map(|p| p.to_path_buf());
            while let Some(x) = d.clone() {
                if x.join("Cargo.toml").exists() {
                    break;
                }
                d = x.parent().map(|p| p.to_path_buf());
            }
            match d {
                Some(dir) => (run("cargo", &["check", "--message-format=short", "-q"], Some(&dir)), "cargo"),
                None => (run("rustc", &["--edition=2021", "--crate-type=lib", "--emit=metadata", "-o", "/tmp/cheip-code-check", path], None), "rustc"),
            }
        }
        Lang::Json => {
            let t = std::fs::read_to_string(path).unwrap_or_default();
            return match serde_json::from_str::<serde_json::Value>(&t) {
                Ok(_) => (Vec::new(), "JSON".into()),
                Err(e) => (vec![Diag { line: e.line().saturating_sub(1), col: e.column().saturating_sub(1), msg: e.to_string(), error: true }], "JSON".into()),
            };
        }
        _ => (None, ""),
    };
    match out {
        Some(text) => {
            let mut d = parse_lines(&text, path);
            // Python prints its own way: File "x", line 3
            if lang == Lang::Python && d.is_empty() && !text.trim().is_empty() {
                let line = text.split("line ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
                let msg = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
                d.push(Diag { line: line - 1, col: 0, msg, error: true });
            }
            (d, tool.to_string())
        }
        None => (Vec::new(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn find() {
        let l: Vec<String> = ["fn a() {", "  let s = \"(\";", "  (]", "}"].iter().map(|s| s.to_string()).collect();
        let d = brackets(&l, Lang::Rust);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, 2);
        let p = parse_lines("src/main.rs:3:5: error: expected `;`", "/x/src/main.rs");
        assert_eq!(p[0].line, 2);
        assert!(p[0].error);
    }
}
