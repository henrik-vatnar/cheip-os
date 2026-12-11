//! TV remote. The shell knows nothing about the infrared hardware or the TV
//! codes: a device that has a blaster ships a helper that holds both.
//!
//!   helper list                  the TVs, one per line (yours first)
//!   helper sets <tv>             its code sets: number, name, mark, tab separated (a TV you saved has the one set "Yours")
//!   helper send <tv> <key>       key: power volup voldown mute chup chdown
//!                                (error message on stderr)
//!   helper cands [tv]            the codes to try, best first: id and name, tab separated
//!   helper try <id> <key>        send one key of one of those codes
//!   helper custom save <name> <id> <key>...   keep that code for the keys that worked
//!   helper custom del <name>
//!
//! "Find my TV" tries the power codes one by one and asks the user if the TV
//! reacted; then it does the same for the other keys with the code that worked.
use crate::controller::{model, ui_handle, Shared};
use crate::*;
use slint::{ComponentHandle, Model, SharedString};
use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

const HELPER: &str = "/usr/libexec/cheip/cheip-ir";

/// A code is on its way: presses in the meantime are dropped, not queued
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn available() -> bool {
    Path::new(HELPER).exists()
}

const KEYS: [&str; 6] = ["power", "volup", "voldown", "mute", "chup", "chdown"];
const NAMES: [&str; 6] = ["Power", "Volume +", "Volume −", "Mute", "Channel +", "Channel −"];

/// Runs the helper, gives back its error line ("" when it worked) and what it printed
fn run(args: &[&str]) -> (String, String) {
    match Command::new(HELPER).args(args).output() {
        Ok(o) if o.status.success() => (String::new(), String::from_utf8_lossy(&o.stdout).into()),
        Ok(o) => (String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("Could not do that").to_string(), String::new()),
        Err(_) => ("Could not do that".into(), String::new()),
    }
}

/// Is the TV one that was saved (and so can be deleted)?
fn load_custom(tv: String) {
    std::thread::spawn(move || {
        let (_, out) = run(&["sets", tv.as_str()]);
        let lines: Vec<&str> = out.lines().collect();
        let custom = !tv.is_empty() && lines.len() == 1 && lines[0].split('\t').nth(1) == Some("Yours");
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui_handle() {
                ui.global::<Remote>().set_custom(custom);
            }
        });
    });
}

/// Sends with the helper in the background; the error, if any, goes to the status line
fn send(args: Vec<String>) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
        let (err, _) = run(&args);
        BUSY.store(false, Ordering::SeqCst);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui_handle() {
                ui.global::<Remote>().set_status(err.into());
            }
        });
    });
}

/// Where "Find my TV" is
#[derive(Default)]
struct Find {
    /// the codes to try, in order
    ids: Vec<String>,
    /// the code being tried for the power key
    index: usize,
    /// the key being asked about (0 power ... 5 channel -)
    step: usize,
    /// the code that made the TV react
    chosen: String,
    /// the keys that worked
    worked: Vec<usize>,
}

impl Find {
    /// Sends the key being asked about with the code being tried
    fn send(&self) {
        let id = if self.step == 0 { self.ids.get(self.index) } else { Some(&self.chosen) };
        if let Some(id) = id {
            send(vec!["try".into(), id.clone(), KEYS[self.step].into()]);
        }
    }

    /// The numbers and the phase the screen shows
    fn show(&self, phase: i32) {
        let Some(ui) = ui_handle() else { return };
        let r = ui.global::<Remote>();
        r.set_find_phase(phase);
        r.set_find_step(self.step.min(5) as i32);
        r.set_find_index(self.index as i32);
        r.set_find_total(self.ids.len() as i32);
        let worked: Vec<&str> = self.worked.iter().map(|&k| NAMES[k]).collect();
        r.set_find_worked(worked.join(", ").into());
    }

    /// The key has been answered: next one, or the end
    fn next_key(&mut self) {
        self.step += 1;
        if self.step >= KEYS.len() {
            self.show(2);
        } else {
            self.show(1);
            self.send();
        }
    }
}

pub fn wire(ui: &AppWindow, st: &Shared) {
    if !available() {
        return;
    }
    let remote = ui.global::<Remote>();

    load_brands(st.borrow().store.data.prefs.get("remote_brand").cloned().unwrap_or_default());

    let state = st.clone();
    let weak = ui.as_weak();
    remote.on_pick(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let r = ui.global::<Remote>();
        let Some(name) = r.get_brands().row_data(i as usize) else { return };
        r.set_brand_name(name.clone());
        r.set_status("".into());
        load_custom(name.to_string());
        let mut s = state.borrow_mut();
        s.store.data.prefs.insert("remote_brand".into(), name.to_string());
        s.store.save();
    });
    let weak = ui.as_weak();
    remote.on_send(move |key| {
        let Some(ui) = weak.upgrade() else { return };
        let remote = ui.global::<Remote>();
        if let Some(brand) = remote.get_brands().row_data(remote.get_brand() as usize) {
            send(vec!["send".into(), brand.to_string(), key.to_string()]);
        }
    });
    let weak = ui.as_weak();
    remote.on_delete_custom(move || {
        let Some(ui) = weak.upgrade() else { return };
        let r = ui.global::<Remote>();
        let Some(brand) = r.get_brands().row_data(r.get_brand() as usize) else { return };
        std::thread::spawn(move || {
            let _ = run(&["custom", "del", brand.as_str()]);
            load_brands(String::new());
        });
    });

    // Find my TV
    let find = Rc::new(RefCell::new(Find::default()));
    let weak = ui.as_weak();
    remote.on_find_open(move || {
        let Some(ui) = weak.upgrade() else { return };
        let r = ui.global::<Remote>();
        r.set_status("".into());
        r.set_find_phase(0);
        r.set_finding(true);
    });
    let f = find.clone();
    let weak = ui.as_weak();
    remote.on_find_start(move |brand| {
        let Some(ui) = weak.upgrade() else { return };
        let r = ui.global::<Remote>();
        r.set_status("".into());
        let (err, out) = run(&["cands", brand.as_str()]);
        let ids: Vec<String> = out.lines().filter_map(|l| l.split('\t').next()).map(String::from).collect();
        if ids.is_empty() {
            r.set_status(if err.is_empty() { "No codes".into() } else { err.into() });
            return;
        }
        *f.borrow_mut() = Find { ids, ..Find::default() };
        f.borrow().show(1);
        f.borrow().send();
    });
    let f = find.clone();
    remote.on_find_send(move || f.borrow().send());
    let f = find.clone();
    remote.on_find_yes(move || {
        let mut f = f.borrow_mut();
        if f.step == 0 {
            f.chosen = f.ids[f.index].clone();
        }
        let step = f.step;
        f.worked.push(step);
        f.next_key();
    });
    let f = find.clone();
    remote.on_find_no(move || {
        let mut f = f.borrow_mut();
        if f.step == 0 {
            // the next code, sent at once
            f.index += 1;
            if f.index >= f.ids.len() {
                f.index = f.ids.len() - 1;
                f.show(3);
            } else {
                f.show(1);
                f.send();
            }
        } else {
            f.next_key();
        }
    });
    let f = find.clone();
    let weak = ui.as_weak();
    remote.on_find_restart(move || {
        *f.borrow_mut() = Find::default();
        if let Some(ui) = weak.upgrade() {
            let r = ui.global::<Remote>();
            r.set_status("".into());
            r.set_find_phase(0);
        }
    });
    let f = find.clone();
    let weak = ui.as_weak();
    remote.on_find_save(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        let name = name.trim().to_string();
        let f = f.borrow();
        let mut args: Vec<String> = vec!["custom".into(), "save".into(), name.clone(), f.chosen.clone()];
        args.extend(f.worked.iter().map(|&k| KEYS[k].to_string()));
        let r = ui.global::<Remote>();
        r.set_status("".into());
        std::thread::spawn(move || {
            let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
            let (err, _) = run(&args);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = ui_handle() else { return };
                let r = ui.global::<Remote>();
                r.set_status(err.clone().into());
                if err.is_empty() {
                    r.set_finding(false);
                    load_brands(name);
                }
            });
        });
    });
}

/// The TVs, with `wanted` chosen if it is there
fn load_brands(wanted: String) {
    std::thread::spawn(move || {
        let (_, out) = run(&["list"]);
        let names: Vec<String> = out.lines().map(String::from).collect();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = ui_handle() else { return };
            let remote = ui.global::<Remote>();
            let current = names.iter().position(|n| *n == wanted).unwrap_or(0);
            let name = names.get(current).cloned().unwrap_or_default();
            remote.set_brands(model(names.into_iter().map(SharedString::from).collect()));
            remote.set_brand(current as i32);
            remote.set_brand_name(name.clone().into());
            load_custom(name);
        });
    });
}
