//! Novagram inside the shell: the Telegram client whose files live in
//! apps/novagram (interface, Telegram thread, session file). Here only what
//! ties it to the system: notifications, the start with the shell when an
//! account is signed in, what an uninstall removes.
#[path = "../../apps/novagram/src/call.rs"]
mod call;
#[path = "../../apps/novagram/src/session.rs"]
mod session;
#[path = "../../apps/novagram/src/tg.rs"]
mod tg;
#[path = "../../apps/novagram/src/ui.rs"]
mod ui;

pub type Win = crate::AppWindow;
use slint::ComponentHandle;

/// A message for a chat that is not on screen: in the shade it can be
/// answered (and a voice message played) without opening Novagram
fn notify(ui: &Win, who: &str, what: &str) {
    let Some(st) = crate::controller::shared() else { return };
    let Ok(mut st) = st.try_borrow_mut() else { return };
    let id = crate::controller::post(ui, &mut st, "novagram", who, what, crate::feedback::Sound::Message);
    let (chat, mid, voice) = ui::last_note();
    if id < 0 || chat == 0 {
        return;
    }
    NOTES.with(|n| {
        let mut n = n.borrow_mut();
        n.insert(id, (chat, mid, voice));
        // the shade keeps 8 cards: older notes are of no use
        let keep: Vec<i32> = st.notifs.iter().map(|x| x.id).collect();
        n.retain(|k, _| keep.contains(k));
    });
    if mid > 0 {
        let actions = 1 + if voice { 2 } else { 0 };
        for x in st.notifs.iter_mut().filter(|x| x.id == id) {
            x.actions = actions;
        }
        crate::controller::push_notifs(ui, &st);
        let mut h = ui.global::<crate::Shell>().get_headsup();
        if h.id == id {
            h.actions = actions;
            ui.global::<crate::Shell>().set_headsup(h);
        }
    }
}

thread_local! {
    /// notification id -> chat, message, voice
    static NOTES: std::cell::RefCell<std::collections::HashMap<i32, (i64, i32, bool)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

fn note(id: i32) -> Option<(i64, i32, bool)> {
    NOTES.with(|n| n.borrow().get(&id).copied())
}

/// An answer written in a notification
pub fn reply(id: i32, text: &str) {
    if let Some((chat, mid, _)) = note(id) {
        ui::reply_from_note(chat, mid, text);
    }
}

/// The voice message of a notification, played here
pub fn play(id: i32) {
    if let Some((chat, mid, true)) = note(id) {
        ui::play_from_note(chat, mid);
    }
}

/// The notification tapped: its chat opens
pub fn open_note(ui: &Win, id: i32) {
    if let Some((chat, _, _)) = note(id) {
        ui::open_from_note(ui, chat);
    }
}

thread_local! {
    static WAIT: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
}

pub fn wire(ui: &Win) {
    // The session file (the keys of the account) is sealed with the vault's
    // key: readable only once the phone has been unlocked
    let _ = session::CODEC.set(session::Codec { seal: crate::vault::seal_bytes, open: crate::vault::open_bytes });
    let _ = tg::TR.set(crate::i18n::tr);
    let _ = ui::NET_OK.set(|| crate::perms::allowed("novagram", "net"));
    let _ = ui::HOST.set(ui::Host {
        pick: |ui, answer| {
            crate::ctl_pick::ask(ui, &crate::i18n::tr("Send photos and files"), false, true, "Pictures", move |v| answer(v.unwrap_or_default()));
        },
        open_url: |ui, url| crate::ctl_wl::open_url(ui, url),
        rec_start: voice::rec_start,
        rec_level: voice::rec_level,
        rec_stop: voice::rec_stop,
        play: voice::play,
        pause: voice::pause,
        play_pos: voice::play_pos,
        stop: voice::stop,
        video_open: video::open,
        video_toggle: video::toggle,
        video_seek: video::seek,
        video_close: video::close,
        video_state: video::state,
        ring: |on| {
            if let Some(st) = crate::controller::shared() {
                if let Ok(mut st) = st.try_borrow_mut() {
                    if on {
                        crate::controller::start_ring(&mut st);
                    } else {
                        crate::controller::stop_ring(&mut st);
                    }
                }
            }
        },
        wake: |_ui| crate::ctl_bright::screen_on(),
        speaker: |_on| {},
    });
    ui::wire(ui, notify);
    // signed in already: Telegram starts a little after the shell, so new
    // messages are announced without opening the app first. Behind a PIN it
    // waits for the first unlock (before that the session cannot be opened)
    if ui::has_account() {
        let w = slint::ComponentHandle::as_weak(ui);
        let t = slint::Timer::default();
        let started = std::time::Instant::now();
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(5), move || {
            if started.elapsed().as_secs() < 25 || !crate::vault::unlocked() {
                return;
            }
            WAIT.with(|t| t.borrow_mut().take());
            if let Some(ui) = w.upgrade() {
                ui::start(&ui, notify);
            }
        });
        WAIT.with(|x| *x.borrow_mut() = Some(t));
    }
}

/// Text (or files) shared from another app: Novagram asks which chat
pub fn share(ui: &Win, text: &str, files: Vec<String>) {
    ui::share(ui, text, files, notify);
}

/// Voice messages: recorded from the microphone straight into Ogg Opus (what
/// Telegram expects), played with GStreamer like every other sound
mod voice {
    use gstreamer as gst;
    use gstreamer::prelude::*;
    use std::sync::Mutex;

    struct Rec {
        pipe: gst::Pipeline,
        path: String,
        levels: std::sync::Arc<Mutex<Vec<f32>>>,
    }

    static REC: Mutex<Option<Rec>> = Mutex::new(None);
    static PLAY: Mutex<Option<gst::Element>> = Mutex::new(None);

    fn make(name: &str) -> Result<gst::Element, String> {
        gst::ElementFactory::make(name).build().map_err(|_| format!("GStreamer element {name} missing"))
    }

    pub fn rec_start() -> Result<(), String> {
        if !crate::perms::allowed("novagram", "mic") {
            return Err(crate::i18n::tr("The microphone is off for Novagram in Settings > Apps"));
        }
        if !crate::media::gst_ready() {
            return Err(crate::i18n::tr("Sound is not available"));
        }
        let _ = rec_stop();
        let dir = super::tg::data_dir().join("voice");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("rec-{}.ogg", std::process::id() as u64 * 1000 + std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64 % 1000).unwrap_or(0)));
        let path = path.to_string_lossy().to_string();
        let pipe = gst::Pipeline::new();
        let src = make("alsasrc")?;
        let conv = make("audioconvert")?;
        let res = make("audioresample")?;
        let caps = make("capsfilter")?;
        caps.set_property("caps", gst::Caps::builder("audio/x-raw").field("rate", 48000i32).field("channels", 1i32).build());
        // how loud, ten times a second: the red dot and the waveform
        let level = make("level")?;
        level.set_property("interval", 100_000_000u64);
        level.set_property("post-messages", true);
        let enc = make("opusenc")?;
        enc.set_property("bitrate", 32000i32);
        let mux = make("oggmux")?;
        let sink = make("filesink")?;
        sink.set_property("location", &path);
        pipe.add_many([&src, &conv, &res, &caps, &level, &enc, &mux, &sink]).map_err(|e| e.to_string())?;
        gst::Element::link_many([&src, &conv, &res, &caps, &level, &enc, &mux, &sink]).map_err(|e| e.to_string())?;
        let levels = std::sync::Arc::new(Mutex::new(Vec::new()));
        let bus = pipe.bus().ok_or("no bus")?;
        let lv = levels.clone();
        let _ = bus.set_sync_handler(move |_, msg| {
            if let gst::MessageView::Element(e) = msg.view() {
                if let Some(st) = e.structure().filter(|s| s.name() == "level") {
                    // rms in dB, -60 (silence) to 0
                    #[allow(deprecated)]
                    let db = st.get::<gst::glib::ValueArray>("rms").ok().and_then(|a| a.iter().next().and_then(|x| x.get::<f64>().ok())).unwrap_or(-60.0);
                    let v = ((db + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
                    if let Ok(mut l) = lv.lock() {
                        l.push(v);
                    }
                }
            }
            gst::BusSyncReply::Pass
        });
        pipe.set_state(gst::State::Playing).map_err(|_| crate::i18n::tr("The microphone could not start"))?;
        *REC.lock().unwrap_or_else(|e| e.into_inner()) = Some(Rec { pipe, path, levels });
        Ok(())
    }

    pub fn rec_level() -> f32 {
        REC.lock().ok().and_then(|r| r.as_ref().and_then(|r| r.levels.lock().ok().and_then(|l| l.last().copied()))).unwrap_or(0.0)
    }

    pub fn rec_stop() -> Option<(String, Vec<f32>)> {
        let r = REC.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        // the end of the stream closes the Ogg file properly
        r.pipe.send_event(gst::event::Eos::new());
        if let Some(bus) = r.pipe.bus() {
            let _ = bus.timed_pop_filtered(gst::ClockTime::from_seconds(3), &[gst::MessageType::Eos, gst::MessageType::Error]);
        }
        let _ = r.pipe.set_state(gst::State::Null);
        let levels = r.levels.lock().map(|l| l.clone()).unwrap_or_default();
        let ok = std::fs::metadata(&r.path).map(|m| m.len() > 200).unwrap_or(false);
        if !ok {
            let _ = std::fs::remove_file(&r.path);
            return None;
        }
        Some((r.path, levels))
    }

    pub fn play(path: &str) -> bool {
        stop();
        let Ok(pb) = make("playbin") else { return false };
        let Some(uri) = crate::media::file_uri(std::path::Path::new(path)) else { return false };
        pb.set_property("uri", &uri);
        // sound only: no window for a video stream
        if let Ok(fake) = make("fakesink") {
            pb.set_property("video-sink", &fake);
        }
        if pb.set_state(gst::State::Playing).is_err() {
            return false;
        }
        *PLAY.lock().unwrap_or_else(|e| e.into_inner()) = Some(pb);
        true
    }

    pub fn pause(on: bool) {
        if let Some(pb) = PLAY.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = pb.set_state(if on { gst::State::Paused } else { gst::State::Playing });
        }
    }

    pub fn play_pos() -> (f64, f64, bool) {
        let g = PLAY.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pb) = g.as_ref() else { return (0.0, 0.0, false) };
        if let Some(bus) = pb.bus() {
            while let Some(m) = bus.pop() {
                if matches!(m.view(), gst::MessageView::Eos(_) | gst::MessageView::Error(_)) {
                    drop(g);
                    stop();
                    return (0.0, 0.0, false);
                }
            }
        }
        let pos = pb.query_position::<gst::ClockTime>().map(|t| t.mseconds() as f64 / 1000.0).unwrap_or(0.0);
        let len = pb.query_duration::<gst::ClockTime>().map(|t| t.mseconds() as f64 / 1000.0).unwrap_or(0.0);
        (pos, len, true)
    }

    pub fn stop() {
        if let Some(pb) = PLAY.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = pb.set_state(gst::State::Null);
        }
    }
}

/// Sign out, from the app's settings
pub fn sign_out(ui: &Win) {
    slint::ComponentHandle::global::<crate::Nova>(ui).invoke_logout();
}

/// Uninstalled: the account key, the cached pictures, everything goes
pub fn forget() {
    let _ = std::fs::remove_dir_all(tg::data_dir());
}

/// Screenshots: chats and one conversation, nothing from the network
pub fn preview(ui: &Win) {
    ui::demo(ui);
}


/// Novagram's video player: the system's player (GStreamer), its pictures
/// into the Novagram window
mod video {
    use super::Win;
    use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
    use std::cell::RefCell;

    thread_local! {
        static P: RefCell<Option<crate::player::Player>> = const { RefCell::new(None) };
    }

    pub fn open(ui: &Win, path: &str) -> bool {
        close();
        let weak = std::sync::Mutex::new(ui.as_weak());
        let p = crate::player::Player::new(720, move |w, h, data| {
            let weak = weak.lock().map(|g| g.clone()).ok();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.and_then(|w| w.upgrade()) else { return };
                let n = ui.global::<crate::Nova>();
                if n.get_video_on() {
                    n.set_video_frame(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&data, w, h)));
                }
            });
        });
        let Ok(mut p) = p else { return false };
        if p.load(std::path::Path::new(path)).is_err() {
            return false;
        }
        p.set_playing(true);
        P.with(|x| *x.borrow_mut() = Some(p));
        true
    }

    pub fn toggle() {
        P.with(|x| {
            if let Some(p) = x.borrow_mut().as_mut() {
                let on = !p.is_playing();
                p.set_playing(on);
            }
        });
    }

    pub fn seek(f: f32) {
        P.with(|x| {
            if let Some(p) = x.borrow().as_ref() {
                p.seek_fraction(f);
            }
        });
    }

    pub fn close() {
        P.with(|x| {
            if let Some(mut p) = x.borrow_mut().take() {
                p.stop();
            }
        });
    }

    /// seconds played, length, playing; the end of the video stops it
    pub fn state() -> (f64, f64, bool) {
        P.with(|x| {
            let mut g = x.borrow_mut();
            let Some(p) = g.as_mut() else { return (0.0, 0.0, false) };
            if matches!(p.poll(), crate::player::Event::Eos) {
                p.set_playing(false);
                p.seek_fraction(0.0);
            }
            (p.position() as f64, p.duration() as f64, p.is_playing())
        })
    }
}
