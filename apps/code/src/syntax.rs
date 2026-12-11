//! Colours for the code: a small tokenizer per language, line by line, that
//! carries only "inside a block comment or a long string" from one line to
//! the next, so a change redraws fast.

/// 0 text, 1 keyword, 2 string, 3 comment, 4 number, 5 type or call,
/// 6 punctuation, 7 macro, attribute or tag, 8 constant (true, None...)
pub type Kind = i32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    Plain,
    Rust,
    Python,
    Js,
    C,
    Shell,
    Json,
    Toml,
    Yaml,
    Markdown,
    Html,
    Css,
    Slint,
    Go,
    Java,
    Sql,
}

pub fn lang_of(path: &str) -> Lang {
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = std::path::Path::new(path).file_name().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    match ext.as_str() {
        "rs" => Lang::Rust,
        "py" | "pyw" => Lang::Python,
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" => Lang::Js,
        "c" | "h" | "cpp" | "cc" | "hpp" | "cxx" => Lang::C,
        "sh" | "bash" | "zsh" => Lang::Shell,
        "json" => Lang::Json,
        "toml" => Lang::Toml,
        "yml" | "yaml" => Lang::Yaml,
        "md" | "markdown" => Lang::Markdown,
        "html" | "htm" | "xml" | "svg" => Lang::Html,
        "css" | "scss" => Lang::Css,
        "slint" => Lang::Slint,
        "go" => Lang::Go,
        "java" | "kt" | "kts" => Lang::Java,
        "sql" => Lang::Sql,
        _ if name == "APKBUILD" || name == "Makefile" || name.starts_with(".bash") => Lang::Shell,
        _ => Lang::Plain,
    }
}

pub fn lang_name(l: Lang) -> &'static str {
    match l {
        Lang::Plain => "Text",
        Lang::Rust => "Rust",
        Lang::Python => "Python",
        Lang::Js => "JavaScript",
        Lang::C => "C/C++",
        Lang::Shell => "Shell",
        Lang::Json => "JSON",
        Lang::Toml => "TOML",
        Lang::Yaml => "YAML",
        Lang::Markdown => "Markdown",
        Lang::Html => "HTML",
        Lang::Css => "CSS",
        Lang::Slint => "Slint",
        Lang::Go => "Go",
        Lang::Java => "Java",
        Lang::Sql => "SQL",
    }
}

/// what starts a line comment
pub fn comment_mark(l: Lang) -> &'static str {
    match l {
        Lang::Rust | Lang::Js | Lang::C | Lang::Slint | Lang::Go | Lang::Java | Lang::Css => "//",
        Lang::Python | Lang::Shell | Lang::Toml | Lang::Yaml => "#",
        Lang::Sql => "--",
        _ => "",
    }
}

fn keywords(l: Lang) -> &'static [&'static str] {
    match l {
        Lang::Rust => &["as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "type", "unsafe", "use", "where", "while"],
        Lang::Python => &["and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "self"],
        Lang::Js => &["async", "await", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else", "export", "extends", "finally", "for", "from", "function", "if", "import", "in", "instanceof", "interface", "let", "new", "of", "return", "static", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while", "yield"],
        Lang::C => &["auto", "break", "case", "class", "const", "continue", "default", "delete", "do", "else", "enum", "extern", "for", "goto", "if", "inline", "namespace", "new", "private", "protected", "public", "return", "sizeof", "static", "struct", "switch", "template", "typedef", "union", "using", "virtual", "volatile", "while", "#include", "#define", "#ifdef", "#ifndef", "#endif", "#if", "#else", "#pragma"],
        Lang::Shell => &["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "return", "local", "export", "set", "unset", "echo", "exit", "cd", "source", "readonly", "shift"],
        Lang::Slint => &["import", "export", "from", "component", "inherits", "property", "in", "out", "in-out", "callback", "if", "for", "struct", "global", "animate", "states", "transitions", "changed", "function", "public", "pure", "return", "root", "self", "parent"],
        Lang::Go => &["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var"],
        Lang::Java => &["abstract", "break", "case", "catch", "class", "continue", "default", "do", "else", "enum", "extends", "final", "finally", "for", "fun", "if", "implements", "import", "interface", "new", "package", "private", "protected", "public", "return", "static", "super", "switch", "this", "throw", "throws", "try", "val", "var", "void", "when", "while"],
        Lang::Sql => &["select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "join", "left", "right", "inner", "outer", "on", "group", "by", "order", "having", "limit", "and", "or", "not", "null", "as", "primary", "key", "index", "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE", "TABLE", "JOIN", "ON", "AND", "OR", "NOT", "NULL", "AS", "ORDER", "BY", "GROUP", "LIMIT"],
        Lang::Css => &["@media", "@import", "@keyframes", "!important"],
        _ => &[],
    }
}

fn constants(l: Lang) -> &'static [&'static str] {
    match l {
        Lang::Python => &["True", "False", "None"],
        Lang::Rust => &["true", "false", "None", "Some", "Ok", "Err"],
        Lang::Json | Lang::Toml | Lang::Yaml | Lang::Js | Lang::Slint | Lang::Go | Lang::Java | Lang::C => &["true", "false", "null", "undefined", "nil", "NULL", "nullptr"],
        _ => &[],
    }
}

/// The colour runs of one line: (first column, length, kind); `state` comes
/// from the line before (1: inside a block comment, 2: a long string) and
/// leaves for the next
pub fn line(text: &str, l: Lang, state: &mut u8) -> Vec<(usize, usize, Kind)> {
    let c: Vec<char> = text.chars().collect();
    let mut out: Vec<(usize, usize, Kind)> = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<(usize, usize, Kind)>, a: usize, b: usize, k: Kind| {
        if b > a && k != 0 {
            out.push((a, b - a, k));
        }
    };
    let starts = |i: usize, s: &str| s.chars().enumerate().all(|(j, ch)| c.get(i + j) == Some(&ch));
    if l == Lang::Plain {
        return out;
    }
    if l == Lang::Markdown {
        let t = text.trim_start();
        if t.starts_with('#') {
            push(&mut out, 0, c.len(), 1);
        } else if t.starts_with("```") {
            push(&mut out, 0, c.len(), 7);
        } else if t.starts_with('>') {
            push(&mut out, 0, c.len(), 3);
        } else if t.starts_with("- ") || t.starts_with("* ") {
            push(&mut out, 0, c.len() - t.len() + 1, 6);
        }
        return out;
    }
    let block = match l {
        Lang::Rust | Lang::Js | Lang::C | Lang::Slint | Lang::Go | Lang::Java | Lang::Css => Some(("/*", "*/")),
        Lang::Html => Some(("<!--", "-->")),
        _ => None,
    };
    let lc = comment_mark(l);
    let kw = keywords(l);
    let cs = constants(l);
    while i < c.len() {
        // carried over: a block comment or a triple-quoted string
        if *state == 1 {
            let end = block.map(|b| b.1).unwrap_or("*/");
            let a = i;
            while i < c.len() && !starts(i, end) {
                i += 1;
            }
            if i < c.len() {
                i += end.chars().count();
                *state = 0;
            }
            push(&mut out, a, i, 3);
            continue;
        }
        if *state == 2 {
            let a = i;
            while i < c.len() && !starts(i, "\"\"\"") {
                i += 1;
            }
            if i < c.len() {
                i += 3;
                *state = 0;
            }
            push(&mut out, a, i, 2);
            continue;
        }
        let ch = c[i];
        if let Some((open, _)) = block {
            if starts(i, open) {
                *state = 1;
                continue;
            }
        }
        if !lc.is_empty() && starts(i, lc) && !(l == Lang::Shell && i > 0 && c[i - 1] == '$') {
            push(&mut out, i, c.len(), 3);
            break;
        }
        if l == Lang::Python && starts(i, "\"\"\"") {
            *state = 2;
            push(&mut out, i, i + 3, 2);
            i += 3;
            continue;
        }
        if ch == '"' || ch == '\'' || ch == '`' {
            // a Rust lifetime is not a string
            if l == Lang::Rust && ch == '\'' && c.get(i + 2) != Some(&'\'') && !(c.get(i + 1) == Some(&'\\')) {
                let a = i;
                i += 1;
                while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                    i += 1;
                }
                push(&mut out, a, i, 7);
                continue;
            }
            let a = i;
            i += 1;
            while i < c.len() && c[i] != ch {
                if c[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(c.len());
            // a JSON or YAML key before its colon
            let key = matches!(l, Lang::Json) && c[i..].iter().find(|x| !x.is_whitespace()) == Some(&':');
            push(&mut out, a, i, if key { 5 } else { 2 });
            continue;
        }
        if ch.is_ascii_digit() {
            let a = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.' || c[i] == '_') {
                i += 1;
            }
            push(&mut out, a, i, 4);
            continue;
        }
        if ch.is_alphabetic() || ch == '_' || ch == '#' || ch == '@' || (ch == '-' && l == Lang::Slint) {
            let a = i;
            i += 1;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || (c[i] == '-' && matches!(l, Lang::Slint | Lang::Css | Lang::Html))) {
                i += 1;
            }
            let w: String = c[a..i].iter().collect();
            let next = c.get(i).copied();
            let k = if kw.contains(&w.as_str()) {
                1
            } else if cs.contains(&w.as_str()) {
                8
            } else if l == Lang::Rust && next == Some('!') {
                i += 1;
                7
            } else if w.starts_with('#') || w.starts_with('@') {
                7
            } else if next == Some('(') || w.chars().next().is_some_and(|f| f.is_uppercase()) {
                5
            } else if matches!(l, Lang::Toml | Lang::Yaml) && text.trim_start().starts_with(&w) && text.contains(if l == Lang::Toml { '=' } else { ':' }) {
                5
            } else if l == Lang::Shell && ch == '$' {
                7
            } else {
                0
            };
            push(&mut out, a, i, k);
            continue;
        }
        if l == Lang::Shell && ch == '$' {
            let a = i;
            i += 1;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '{' || c[i] == '}') {
                i += 1;
            }
            push(&mut out, a, i, 7);
            continue;
        }
        if l == Lang::Html && ch == '<' {
            let a = i;
            while i < c.len() && c[i] != ' ' && c[i] != '>' {
                i += 1;
            }
            push(&mut out, a, i, 7);
            continue;
        }
        if "{}()[];,.:=<>+-*/&|!?%^~".contains(ch) {
            push(&mut out, i, i + 1, 6);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust() {
        let mut st = 0;
        let r = line("let x = \"hi\"; // ok", Lang::Rust, &mut st);
        assert_eq!(r[0], (0, 3, 1));
        assert!(r.contains(&(8, 4, 2)));
        assert_eq!(r.last().unwrap().2, 3);
        let mut st = 0;
        line("/* a", Lang::Rust, &mut st);
        assert_eq!(st, 1);
        line("b */ x", Lang::Rust, &mut st);
        assert_eq!(st, 0);
    }
}
