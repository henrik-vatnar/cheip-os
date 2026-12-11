//! The text of a file being edited: lines, the cursor, the selection and
//! the undo history. Columns count characters, not bytes, so accents and
//! emoji move the cursor by one.

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone)]
struct Snap {
    lines: Vec<String>,
    cur: Pos,
}

pub struct Doc {
    pub lines: Vec<String>,
    pub cur: Pos,
    /// the other end of the selection, when there is one
    pub anchor: Option<Pos>,
    pub path: String,
    pub dirty: bool,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// the column the cursor wants on lines going up and down
    want_col: usize,
    /// a run of typing is one undo step
    typing: bool,
}

fn byte_at(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map(|(i, _)| i).unwrap_or(s.len())
}

pub fn chars(s: &str) -> usize {
    s.chars().count()
}

impl Doc {
    pub fn new(path: &str, text: &str) -> Doc {
        let mut lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        Doc { lines, cur: Pos::default(), anchor: None, path: path.into(), dirty: false, undo: Vec::new(), redo: Vec::new(), want_col: 0, typing: false }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn line_len(&self, l: usize) -> usize {
        self.lines.get(l).map(|s| chars(s)).unwrap_or(0)
    }

    fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        Pos { line, col: p.col.min(self.line_len(line)) }
    }

    fn save_undo(&mut self, typing: bool) {
        if typing && self.typing {
            return;
        }
        self.typing = typing;
        self.undo.push(Snap { lines: self.lines.clone(), cur: self.cur });
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.redo.push(Snap { lines: std::mem::replace(&mut self.lines, s.lines), cur: self.cur });
        self.cur = self.clamp(s.cur);
        self.anchor = None;
        self.typing = false;
        self.dirty = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.undo.push(Snap { lines: std::mem::replace(&mut self.lines, s.lines), cur: self.cur });
        self.cur = self.clamp(s.cur);
        self.anchor = None;
        self.typing = false;
        self.dirty = true;
        true
    }

    /// start and end of the selection, in order
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let a = self.anchor?;
        if a == self.cur {
            return None;
        }
        Some(if a < self.cur { (a, self.cur) } else { (self.cur, a) })
    }

    pub fn selected_text(&self) -> String {
        let Some((a, b)) = self.selection() else { return String::new() };
        if a.line == b.line {
            let l = &self.lines[a.line];
            return l[byte_at(l, a.col)..byte_at(l, b.col)].to_string();
        }
        let mut out = String::new();
        let first = &self.lines[a.line];
        out.push_str(&first[byte_at(first, a.col)..]);
        for l in &self.lines[a.line + 1..b.line] {
            out.push('\n');
            out.push_str(l);
        }
        out.push('\n');
        let last = &self.lines[b.line];
        out.push_str(&last[..byte_at(last, b.col)]);
        out
    }

    fn remove_range(&mut self, a: Pos, b: Pos) {
        let tail = {
            let l = &self.lines[b.line];
            l[byte_at(l, b.col)..].to_string()
        };
        let head = {
            let l = &self.lines[a.line];
            l[..byte_at(l, a.col)].to_string()
        };
        self.lines.splice(a.line..=b.line, [head + &tail]);
        self.cur = a;
    }

    /// the selection goes away; true when there was one
    fn cut_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.remove_range(a, b);
                self.anchor = None;
                true
            }
            None => {
                self.anchor = None;
                false
            }
        }
    }

    pub fn delete_selection(&mut self) -> bool {
        if self.selection().is_none() {
            return false;
        }
        self.save_undo(false);
        self.cut_selection()
    }

    /// Text typed or pasted at the cursor, over the selection
    pub fn insert(&mut self, text: &str) {
        let typing = chars(text) == 1 && text != "\n";
        self.save_undo(typing);
        self.cut_selection();
        let l = self.cur.line;
        let at = byte_at(&self.lines[l], self.cur.col);
        let tail = self.lines[l].split_off(at);
        let mut parts = text.split('\n');
        let first = parts.next().unwrap_or("");
        self.lines[l].push_str(first);
        let mut line = l;
        let mut col = chars(&self.lines[l]);
        for p in parts {
            line += 1;
            self.lines.insert(line, p.to_string());
            col = chars(p);
        }
        self.lines[line].push_str(&tail);
        self.cur = Pos { line, col };
        self.want_col = col;
    }

    /// Return: a new line with the indent of this one (one level more after
    /// an opening bracket or a colon)
    pub fn newline(&mut self) {
        let l = &self.lines[self.cur.line];
        let indent: String = l.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let before: String = l.chars().take(self.cur.col).collect();
        let after: String = l.chars().skip(self.cur.col).collect();
        let opens = before.trim_end().ends_with(['{', '(', '[', ':']);
        let closes = after.trim_start().starts_with(['}', ')', ']']);
        if opens && closes {
            let inner = format!("\n{indent}    \n{indent}");
            self.insert(&inner);
            self.cur = Pos { line: self.cur.line - 1, col: chars(&indent) + 4 };
        } else if opens {
            self.insert(&format!("\n{indent}    "));
        } else {
            self.insert(&format!("\n{indent}"));
        }
        self.typing = false;
    }

    /// A bracket or a quote typed: its pair too, the cursor between them
    pub fn type_char(&mut self, c: &str) {
        let next: Option<char> = self.lines[self.cur.line].chars().nth(self.cur.col);
        let pair = match c {
            "(" => Some(")"),
            "[" => Some("]"),
            "{" => Some("}"),
            "\"" => Some("\""),
            "'" => Some("'"),
            _ => None,
        };
        // typing the closing one that is already there: step over it
        if [")", "]", "}", "\"", "'"].contains(&c) && next.map(|n| n.to_string()) == Some(c.to_string()) && self.selection().is_none() {
            self.cur.col += 1;
            return;
        }
        match pair {
            Some(p) if self.selection().is_none() && next.is_none_or(|n| n.is_whitespace() || ")]};,".contains(n)) => {
                self.insert(&format!("{c}{p}"));
                self.cur.col -= 1;
            }
            _ => self.insert(c),
        }
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cur.col == 0 && self.cur.line == 0 {
            return;
        }
        self.save_undo(true);
        if self.cur.col == 0 {
            let l = self.lines.remove(self.cur.line);
            self.cur.line -= 1;
            self.cur.col = self.line_len(self.cur.line);
            self.lines[self.cur.line].push_str(&l);
        } else {
            let line = &mut self.lines[self.cur.line];
            // four spaces of indent go at once
            let before: String = line.chars().take(self.cur.col).collect();
            let n = if before.ends_with("    ") && before.trim().is_empty() { 4 } else { 1 };
            let a = byte_at(line, self.cur.col - n);
            let b = byte_at(line, self.cur.col);
            line.replace_range(a..b, "");
            self.cur.col -= n;
        }
        self.want_col = self.cur.col;
    }

    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        self.save_undo(true);
        let len = self.line_len(self.cur.line);
        if self.cur.col >= len {
            if self.cur.line + 1 < self.lines.len() {
                let next = self.lines.remove(self.cur.line + 1);
                self.lines[self.cur.line].push_str(&next);
            }
        } else {
            let line = &mut self.lines[self.cur.line];
            let a = byte_at(line, self.cur.col);
            let b = byte_at(line, self.cur.col + 1);
            line.replace_range(a..b, "");
        }
    }

    fn move_to(&mut self, p: Pos, select: bool) {
        if select {
            if self.anchor.is_none() {
                self.anchor = Some(self.cur);
            }
        } else {
            self.anchor = None;
        }
        self.cur = self.clamp(p);
        self.typing = false;
    }

    pub fn left(&mut self, select: bool) {
        if !select && self.selection().is_some() {
            let (a, _) = self.selection().unwrap();
            self.move_to(a, false);
            return;
        }
        let p = if self.cur.col > 0 { Pos { col: self.cur.col - 1, ..self.cur } } else if self.cur.line > 0 { Pos { line: self.cur.line - 1, col: self.line_len(self.cur.line - 1) } } else { self.cur };
        self.move_to(p, select);
        self.want_col = self.cur.col;
    }

    pub fn right(&mut self, select: bool) {
        if !select && self.selection().is_some() {
            let (_, b) = self.selection().unwrap();
            self.move_to(b, false);
            return;
        }
        let len = self.line_len(self.cur.line);
        let p = if self.cur.col < len { Pos { col: self.cur.col + 1, ..self.cur } } else if self.cur.line + 1 < self.lines.len() { Pos { line: self.cur.line + 1, col: 0 } } else { self.cur };
        self.move_to(p, select);
        self.want_col = self.cur.col;
    }

    pub fn up(&mut self, select: bool) {
        if self.cur.line == 0 {
            return self.move_to(Pos { line: 0, col: 0 }, select);
        }
        let w = self.want_col;
        self.move_to(Pos { line: self.cur.line - 1, col: w }, select);
    }

    pub fn down(&mut self, select: bool) {
        if self.cur.line + 1 >= self.lines.len() {
            let len = self.line_len(self.cur.line);
            return self.move_to(Pos { col: len, ..self.cur }, select);
        }
        let w = self.want_col;
        self.move_to(Pos { line: self.cur.line + 1, col: w }, select);
    }

    pub fn home(&mut self, select: bool) {
        // first the start of the text, then the very start
        let ind = self.lines[self.cur.line].chars().take_while(|c| c.is_whitespace()).count();
        let col = if self.cur.col == ind { 0 } else { ind };
        self.move_to(Pos { col, ..self.cur }, select);
        self.want_col = col;
    }

    pub fn end(&mut self, select: bool) {
        let col = self.line_len(self.cur.line);
        self.move_to(Pos { col, ..self.cur }, select);
        self.want_col = col;
    }

    pub fn place(&mut self, p: Pos, select: bool) {
        self.move_to(p, select);
        self.want_col = self.cur.col;
    }

    /// the word under a position, selected
    pub fn select_word(&mut self, p: Pos) {
        let p = self.clamp(p);
        let line: Vec<char> = self.lines[p.line].chars().collect();
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut a = p.col;
        while a > 0 && line.get(a - 1).is_some_and(|c| word(*c)) {
            a -= 1;
        }
        let mut b = p.col;
        while line.get(b).is_some_and(|c| word(*c)) {
            b += 1;
        }
        self.anchor = Some(Pos { line: p.line, col: a });
        self.cur = Pos { line: p.line, col: b };
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Pos::default());
        let last = self.lines.len() - 1;
        self.cur = Pos { line: last, col: self.line_len(last) };
    }

    /// Tab: four spaces, or the chosen lines one level in (out with `back`)
    pub fn indent(&mut self, back: bool) {
        let multi = self.selection().is_some_and(|(a, b)| a.line != b.line);
        if !multi && !back {
            self.insert("    ");
            return;
        }
        self.save_undo(false);
        let (a, b) = self.selection().unwrap_or((self.cur, self.cur));
        for l in a.line..=b.line {
            let line = &mut self.lines[l];
            if back {
                let n = line.chars().take(4).take_while(|c| *c == ' ').count();
                line.replace_range(..n, "");
            } else {
                line.insert_str(0, "    ");
            }
        }
        self.cur = self.clamp(self.cur);
        if let Some(an) = self.anchor {
            self.anchor = Some(self.clamp(an));
        }
    }

    /// Comment or uncomment the chosen lines with the language's mark
    pub fn toggle_comment(&mut self, mark: &str) {
        if mark.is_empty() {
            return;
        }
        self.save_undo(false);
        let (a, b) = self.selection().unwrap_or((self.cur, self.cur));
        let all = (a.line..=b.line).all(|l| self.lines[l].trim_start().starts_with(mark) || self.lines[l].trim().is_empty());
        for l in a.line..=b.line {
            let line = &mut self.lines[l];
            if line.trim().is_empty() {
                continue;
            }
            let ind = line.len() - line.trim_start().len();
            if all {
                let rest = line[ind + mark.len()..].strip_prefix(' ').unwrap_or(&line[ind + mark.len()..]).to_string();
                *line = format!("{}{}", &line[..ind], rest);
            } else {
                line.insert_str(ind, &format!("{mark} "));
            }
        }
        self.cur = self.clamp(self.cur);
        self.anchor = None;
    }

    /// Every place a text appears (line, column), from the cursor on
    pub fn find_all(&self, what: &str, case: bool) -> Vec<Pos> {
        if what.is_empty() {
            return Vec::new();
        }
        let w = if case { what.to_string() } else { what.to_lowercase() };
        let mut out = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            let hay = if case { l.clone() } else { l.to_lowercase() };
            let mut from = 0;
            while let Some(b) = hay[from..].find(&w) {
                let at = from + b;
                out.push(Pos { line: i, col: chars(&hay[..at]) });
                from = at + w.len().max(1);
                if out.len() > 5000 {
                    return out;
                }
            }
        }
        out
    }

    /// One replacement (the selection, when it is a match) or all of them
    pub fn replace(&mut self, what: &str, with: &str, all: bool, case: bool) -> usize {
        if what.is_empty() {
            return 0;
        }
        if all {
            let hits = self.find_all(what, case);
            if hits.is_empty() {
                return 0;
            }
            self.save_undo(false);
            let n = chars(what);
            for p in hits.iter().rev() {
                let line = &mut self.lines[p.line];
                let a = byte_at(line, p.col);
                let b = byte_at(line, p.col + n);
                line.replace_range(a..b, with);
            }
            self.cur = self.clamp(self.cur);
            self.anchor = None;
            return hits.len();
        }
        let sel = self.selected_text();
        let same = if case { sel == what } else { sel.to_lowercase() == what.to_lowercase() };
        if same {
            self.insert(with);
            1
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit() {
        let mut d = Doc::new("a.rs", "fn main() {}");
        d.place(Pos { line: 0, col: 11 }, false);
        d.newline();
        assert_eq!(d.lines, vec!["fn main() {", "    ", "}"]);
        d.insert("let à = 1;");
        assert_eq!(d.lines[1], "    let à = 1;");
        d.undo();
        assert_eq!(d.lines[1], "    ");
        d.select_all();
        assert_eq!(d.selected_text(), "fn main() {\n    \n}");
        d.toggle_comment("//");
        assert_eq!(d.lines[0], "// fn main() {");
        assert_eq!(d.replace("main", "start", true, true), 1);
    }
}
