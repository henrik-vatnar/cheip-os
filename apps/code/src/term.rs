//! The terminal: a real Linux shell on a pseudo-terminal, and a screen of
//! cells that understands what programs write to it (colours, cursor moves,
//! clearing, full-screen programs like nano, htop or vi).
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, RawFd};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub fg: u32,
    pub bg: u32,
    pub bold: bool,
}

pub const FG: u32 = 0xffe6e6e6;
pub const BG: u32 = 0x00000000;

impl Default for Cell {
    fn default() -> Self {
        Cell { ch: ' ', fg: FG, bg: BG, bold: false }
    }
}

const PAL: [u32; 16] = [
    0xff1e1e1e, 0xffe5484d, 0xff46a758, 0xffe5b400, 0xff3e8ef7, 0xffb56be8, 0xff1fb5b5, 0xffd4d4d4, 0xff6b6b6b, 0xffff6369, 0xff6fd27a, 0xffffd23f, 0xff70a8ff, 0xffd18cff, 0xff4fd6d6, 0xffffffff,
];

fn color256(n: u16) -> u32 {
    match n {
        0..=15 => PAL[n as usize],
        16..=231 => {
            let n = n - 16;
            let v = |x: u16| if x == 0 { 0 } else { 55 + x as u32 * 40 };
            0xff000000 | v(n / 36) << 16 | v((n / 6) % 6) << 8 | v(n % 6)
        }
        _ => {
            let g = 8 + (n as u32 - 232) * 10;
            0xff000000 | g << 16 | g << 8 | g
        }
    }
}

pub struct Screen {
    pub cols: usize,
    pub rows: usize,
    pub grid: Vec<Vec<Cell>>,
    /// lines that went off the top, oldest first
    pub scroll: Vec<Vec<Cell>>,
    pub cx: usize,
    pub cy: usize,
    pub cursor_on: bool,
    pen: Cell,
    saved: (usize, usize),
    top: usize,
    bottom: usize,
    alt: Option<(Vec<Vec<Cell>>, usize, usize)>,
    /// something changed since the screen was last drawn
    pub dirty: bool,
}

impl Screen {
    pub fn new(cols: usize, rows: usize) -> Screen {
        Screen { cols, rows, grid: vec![vec![Cell::default(); cols]; rows], scroll: Vec::new(), cx: 0, cy: 0, cursor_on: true, pen: Cell::default(), saved: (0, 0), top: 0, bottom: rows - 1, alt: None, dirty: true }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(10);
        let rows = rows.max(4);
        for r in self.grid.iter_mut() {
            r.resize(cols, Cell::default());
        }
        while self.grid.len() > rows {
            let l = self.grid.remove(0);
            self.scroll.push(l);
            self.cy = self.cy.saturating_sub(1);
        }
        while self.grid.len() < rows {
            self.grid.push(vec![Cell::default(); cols]);
        }
        self.cols = cols;
        self.rows = rows;
        self.top = 0;
        self.bottom = rows - 1;
        self.cx = self.cx.min(cols - 1);
        self.cy = self.cy.min(rows - 1);
        self.dirty = true;
    }

    fn blank(&self) -> Cell {
        Cell { ch: ' ', fg: FG, bg: self.pen.bg, bold: false }
    }

    fn scroll_up(&mut self) {
        let l = self.grid.remove(self.top);
        if self.top == 0 && self.alt.is_none() {
            self.scroll.push(l);
            if self.scroll.len() > 2000 {
                self.scroll.remove(0);
            }
        }
        let b = self.blank();
        self.grid.insert(self.bottom, vec![b; self.cols]);
    }

    fn scroll_down(&mut self) {
        self.grid.remove(self.bottom);
        let b = self.blank();
        self.grid.insert(self.top, vec![b; self.cols]);
    }

    fn newline(&mut self) {
        if self.cy == self.bottom {
            self.scroll_up();
        } else if self.cy + 1 < self.rows {
            self.cy += 1;
        }
    }

    fn sgr(&mut self, p: &[u16]) {
        let mut i = 0;
        if p.is_empty() {
            self.pen = Cell::default();
            return;
        }
        while i < p.len() {
            match p[i] {
                0 => self.pen = Cell::default(),
                1 => self.pen.bold = true,
                22 => self.pen.bold = false,
                7 => std::mem::swap(&mut self.pen.fg, &mut self.pen.bg),
                30..=37 => self.pen.fg = PAL[(p[i] - 30) as usize + if self.pen.bold { 8 } else { 0 }],
                39 => self.pen.fg = FG,
                40..=47 => self.pen.bg = PAL[(p[i] - 40) as usize],
                49 => self.pen.bg = BG,
                90..=97 => self.pen.fg = PAL[(p[i] - 90 + 8) as usize],
                100..=107 => self.pen.bg = PAL[(p[i] - 100 + 8) as usize],
                38 | 48 => {
                    let fg = p[i] == 38;
                    let c = match p.get(i + 1) {
                        Some(5) => {
                            i += 2;
                            p.get(i).map(|n| color256(*n))
                        }
                        Some(2) => {
                            i += 4;
                            Some(0xff000000 | (*p.get(i - 2).unwrap_or(&0) as u32) << 16 | (*p.get(i - 1).unwrap_or(&0) as u32) << 8 | *p.get(i).unwrap_or(&0) as u32)
                        }
                        _ => None,
                    };
                    if let Some(c) = c {
                        if fg {
                            self.pen.fg = c;
                        } else {
                            self.pen.bg = c;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

impl vte::Perform for Screen {
    fn print(&mut self, c: char) {
        if self.cx >= self.cols {
            self.cx = 0;
            self.newline();
        }
        let mut cell = self.pen;
        cell.ch = c;
        self.grid[self.cy][self.cx] = cell;
        self.cx += 1;
        self.dirty = true;
    }

    fn execute(&mut self, b: u8) {
        match b {
            b'\n' | 0x0b | 0x0c => self.newline(),
            b'\r' => self.cx = 0,
            0x08 => self.cx = self.cx.saturating_sub(1),
            b'\t' => self.cx = ((self.cx / 8 + 1) * 8).min(self.cols - 1),
            _ => {}
        }
        self.dirty = true;
    }

    fn csi_dispatch(&mut self, params: &vte::Params, inter: &[u8], _ignore: bool, action: char) {
        let p: Vec<u16> = params.iter().map(|x| x.first().copied().unwrap_or(0)).collect();
        let n = |i: usize| p.get(i).copied().filter(|v| *v > 0).unwrap_or(1) as usize;
        let private = inter.first() == Some(&b'?');
        self.dirty = true;
        match action {
            'A' => self.cy = self.cy.saturating_sub(n(0)),
            'B' => self.cy = (self.cy + n(0)).min(self.rows - 1),
            'C' => self.cx = (self.cx + n(0)).min(self.cols - 1),
            'D' => self.cx = self.cx.saturating_sub(n(0)),
            'E' => {
                self.cy = (self.cy + n(0)).min(self.rows - 1);
                self.cx = 0;
            }
            'F' => {
                self.cy = self.cy.saturating_sub(n(0));
                self.cx = 0;
            }
            'G' | '`' => self.cx = (n(0) - 1).min(self.cols - 1),
            'd' => self.cy = (n(0) - 1).min(self.rows - 1),
            'H' | 'f' => {
                self.cy = (n(0) - 1).min(self.rows - 1);
                self.cx = (n(1) - 1).min(self.cols - 1);
            }
            'J' => {
                let b = self.blank();
                let (cx, cy) = (self.cx.min(self.cols - 1), self.cy);
                match p.first().copied().unwrap_or(0) {
                    0 => {
                        self.grid[cy][cx..].fill(b);
                        for r in self.grid[cy + 1..].iter_mut() {
                            r.fill(b);
                        }
                    }
                    1 => {
                        for r in self.grid[..cy].iter_mut() {
                            r.fill(b);
                        }
                        self.grid[cy][..=cx].fill(b);
                    }
                    _ => {
                        for r in self.grid.iter_mut() {
                            r.fill(b);
                        }
                    }
                }
            }
            'K' => {
                let b = self.blank();
                let (cx, cy) = (self.cx.min(self.cols - 1), self.cy);
                match p.first().copied().unwrap_or(0) {
                    0 => self.grid[cy][cx..].fill(b),
                    1 => self.grid[cy][..=cx].fill(b),
                    _ => self.grid[cy].fill(b),
                }
            }
            'X' => {
                let b = self.blank();
                let end = (self.cx + n(0)).min(self.cols);
                let cy = self.cy;
                self.grid[cy][self.cx.min(self.cols)..end].fill(b);
            }
            'P' => {
                let cy = self.cy;
                for _ in 0..n(0) {
                    if self.cx < self.cols {
                        self.grid[cy].remove(self.cx);
                        let b = self.blank();
                        self.grid[cy].push(b);
                    }
                }
            }
            '@' => {
                let cy = self.cy;
                for _ in 0..n(0) {
                    if self.cx < self.cols {
                        let b = self.blank();
                        self.grid[cy].insert(self.cx, b);
                        self.grid[cy].pop();
                    }
                }
            }
            'L' => {
                for _ in 0..n(0) {
                    if self.cy <= self.bottom {
                        self.grid.remove(self.bottom);
                        let b = self.blank();
                        self.grid.insert(self.cy, vec![b; self.cols]);
                    }
                }
            }
            'M' => {
                for _ in 0..n(0) {
                    if self.cy <= self.bottom {
                        self.grid.remove(self.cy);
                        let b = self.blank();
                        self.grid.insert(self.bottom, vec![b; self.cols]);
                    }
                }
            }
            'S' => (0..n(0)).for_each(|_| self.scroll_up()),
            'T' => (0..n(0)).for_each(|_| self.scroll_down()),
            'r' => {
                self.top = (n(0) - 1).min(self.rows - 1);
                self.bottom = p.get(1).copied().filter(|v| *v > 0).map(|v| v as usize - 1).unwrap_or(self.rows - 1).min(self.rows - 1);
                if self.top >= self.bottom {
                    self.top = 0;
                    self.bottom = self.rows - 1;
                }
                self.cx = 0;
                self.cy = 0;
            }
            'm' => self.sgr(&p),
            's' => self.saved = (self.cx, self.cy),
            'u' => (self.cx, self.cy) = self.saved,
            'h' | 'l' if private => {
                let on = action == 'h';
                for v in &p {
                    match v {
                        25 => self.cursor_on = on,
                        1049 | 47 | 1047 => {
                            if on && self.alt.is_none() {
                                let g = std::mem::replace(&mut self.grid, vec![vec![Cell::default(); self.cols]; self.rows]);
                                self.alt = Some((g, self.cx, self.cy));
                            } else if !on {
                                if let Some((g, x, y)) = self.alt.take() {
                                    self.grid = g;
                                    self.grid.resize(self.rows, vec![Cell::default(); self.cols]);
                                    self.cx = x.min(self.cols - 1);
                                    self.cy = y.min(self.rows - 1);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, _inter: &[u8], _ignore: bool, b: u8) {
        match b {
            b'7' => self.saved = (self.cx, self.cy),
            b'8' => (self.cx, self.cy) = self.saved,
            b'D' => self.newline(),
            b'M' => {
                if self.cy == self.top {
                    self.scroll_down();
                } else {
                    self.cy = self.cy.saturating_sub(1);
                }
            }
            b'c' => *self = Screen::new(self.cols, self.rows),
            _ => {}
        }
        self.dirty = true;
    }
}

/// A shell running on a pseudo-terminal, its screen kept up to date by a
/// thread that reads what it writes
pub struct Term {
    pub screen: Arc<Mutex<Screen>>,
    master: RawFd,
    writer: std::fs::File,
    pid: libc::pid_t,
}

fn winsize(fd: RawFd, cols: usize, rows: usize) {
    let ws = libc::winsize { ws_row: rows as u16, ws_col: cols as u16, ws_xpixel: 0, ws_ypixel: 0 };
    unsafe {
        libc::ioctl(fd, libc::TIOCSWINSZ, &ws);
    }
}

impl Term {
    /// The user's shell in `dir`, `cols` x `rows`; `changed` is called (from
    /// the reading thread) when the screen has something new
    pub fn start(dir: &str, cols: usize, rows: usize, changed: impl Fn() + Send + 'static) -> Result<Term, String> {
        let mut master: libc::c_int = 0;
        let mut slave: libc::c_int = 0;
        let r = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) };
        if r != 0 {
            return Err("no pseudo-terminal".into());
        }
        winsize(master, cols, rows);
        let shell = ["/bin/bash", "/bin/zsh", "/bin/ash", "/bin/sh"].into_iter().find(|p| std::path::Path::new(p).exists()).unwrap_or("/bin/sh");
        let c = |s: &str| std::ffi::CString::new(s).unwrap_or_default();
        let (sh, login, dir_c) = (c(shell), c("-l"), c(dir));
        let env = [
            c("TERM=xterm-256color"),
            c("COLORTERM=truecolor"),
            c(&format!("HOME={}", std::env::var("HOME").unwrap_or_else(|_| "/".into()))),
            c(&format!("PATH={}", std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".into()))),
            c(&format!("USER={}", std::env::var("USER").unwrap_or_default())),
            c("LANG=C.UTF-8"),
            c("PS1=\\[\\e[1;32m\\]\\u@cheip\\[\\e[0m\\]:\\[\\e[1;34m\\]\\w\\[\\e[0m\\]\\$ "),
        ];
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            return Err("fork failed".into());
        }
        if pid == 0 {
            unsafe {
                libc::close(master);
                libc::setsid();
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                libc::dup2(slave, 0);
                libc::dup2(slave, 1);
                libc::dup2(slave, 2);
                if slave > 2 {
                    libc::close(slave);
                }
                libc::chdir(dir_c.as_ptr());
                let argv = [sh.as_ptr(), login.as_ptr(), std::ptr::null()];
                let mut envp: Vec<*const libc::c_char> = env.iter().map(|e| e.as_ptr()).collect();
                envp.push(std::ptr::null());
                libc::execve(sh.as_ptr(), argv.as_ptr(), envp.as_ptr());
                libc::_exit(127);
            }
        }
        unsafe {
            libc::close(slave);
        }
        let screen = Arc::new(Mutex::new(Screen::new(cols, rows)));
        let mut reader = unsafe { std::fs::File::from_raw_fd(libc::dup(master)) };
        let writer = unsafe { std::fs::File::from_raw_fd(libc::dup(master)) };
        let s2 = screen.clone();
        std::thread::spawn(move || {
            let mut parser = vte::Parser::new();
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut s) = s2.lock() {
                            parser.advance(&mut *s, &buf[..n]);
                        }
                        changed();
                    }
                }
            }
            if let Ok(mut s) = s2.lock() {
                s.cursor_on = false;
                s.dirty = true;
            }
            changed();
        });
        Ok(Term { screen, master, writer, pid })
    }

    pub fn write(&mut self, data: &[u8]) {
        let _ = self.writer.write_all(data);
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        if let Ok(mut s) = self.screen.lock() {
            if s.cols == cols && s.rows == rows {
                return;
            }
            s.resize(cols, rows);
        }
        winsize(self.master, cols, rows);
    }

    pub fn alive(&self) -> bool {
        unsafe { libc::waitpid(self.pid, std::ptr::null_mut(), libc::WNOHANG) == 0 }
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        unsafe {
            libc::kill(-self.pid, libc::SIGHUP);
            libc::kill(self.pid, libc::SIGHUP);
            libc::close(self.master);
            libc::waitpid(self.pid, std::ptr::null_mut(), libc::WNOHANG);
        }
    }
}

/// What a key of the keyboard sends to the shell
pub fn key_bytes(key: &str, ctrl: bool) -> Vec<u8> {
    match key {
        "\u{8}" => vec![0x7f],
        "\n" | "\r" => vec![b'\r'],
        "\t" => vec![b'\t'],
        "\u{1b}" => vec![0x1b],
        "\u{f700}" => b"\x1b[A".to_vec(),
        "\u{f701}" => b"\x1b[B".to_vec(),
        "\u{f702}" => b"\x1b[D".to_vec(),
        "\u{f703}" => b"\x1b[C".to_vec(),
        "\u{f729}" => b"\x1b[H".to_vec(),
        "\u{f72b}" => b"\x1b[F".to_vec(),
        "\u{7f}" => b"\x1b[3~".to_vec(),
        k if ctrl && k.chars().count() == 1 => {
            let c = k.chars().next().unwrap_or(' ').to_ascii_lowercase();
            if c.is_ascii_lowercase() {
                vec![c as u8 - b'a' + 1]
            } else {
                k.as_bytes().to_vec()
            }
        }
        k => k.as_bytes().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen() {
        let mut s = Screen::new(20, 5);
        let mut p = vte::Parser::new();
        p.advance(&mut s, b"hi\x1b[31mred\x1b[0m\r\nnext\x1b[2;3Hx");
        assert_eq!(s.grid[0][0].ch, 'h');
        assert_eq!(s.grid[0][2].fg, PAL[1]);
        assert_eq!(s.grid[1][2].ch, 'x');
    }
}
