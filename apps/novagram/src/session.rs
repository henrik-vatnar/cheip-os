//! The Telegram session (keys of the servers, the peers met, where the
//! updates are) kept in one small JSON file, private to the user. The
//! library's own storage is SQLite: a C library the phone does not need
//! for a few kilobytes.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use grammers_session::types::{ChannelState, DcOption, PeerId, PeerInfo, UpdateState, UpdatesState};
use grammers_session::{BoxFuture, Session, SessionData};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Disk {
    home_dc: i32,
    dc_options: Vec<DcOption>,
    peers: Vec<PeerInfo>,
    updates: UpdatesState,
}

pub struct FileSession {
    data: Mutex<SessionData>,
    path: PathBuf,
    dirty: AtomicBool,
    /// the file is there but could not be read (sealed, and the key is not
    /// here yet): it is never written over
    unread: AtomicBool,
}

/// How the file is sealed on storage, given by whoever hosts the client
/// (Cheip OS: with the key of its vault, behind the screen lock). `seal`
/// gives None when it cannot seal right now; the file is then left alone.
/// With no codec (the standalone program) the file is plain JSON, private
/// to the user
pub struct Codec {
    pub seal: fn(&[u8]) -> Option<Vec<u8>>,
    pub open: fn(&[u8]) -> Option<Vec<u8>>,
}

pub static CODEC: std::sync::OnceLock<Codec> = std::sync::OnceLock::new();

/// What a sealed file starts with
const SEALED: &[u8] = b"CHEIPV1\n";

#[derive(Debug)]
pub struct Poisoned;
impl std::fmt::Display for Poisoned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "session lock is poisoned")
    }
}
impl std::error::Error for Poisoned {}

impl FileSession {
    /// The session in `path`, or a new one
    pub fn open(path: PathBuf) -> FileSession {
        let mut data = SessionData::default();
        let raw = std::fs::read(&path).ok();
        // sealed by the host: opened with its key; a plain one (from before,
        // or the standalone program) is read as it is and sealed at the
        // next save
        let plain = match &raw {
            Some(b) if b.starts_with(SEALED) => CODEC.get().and_then(|c| (c.open)(&b[SEALED.len()..])),
            other => other.clone(),
        };
        let parsed = plain.and_then(|b| serde_json::from_slice::<Disk>(&b).ok());
        let unread = raw.is_some() && parsed.is_none();
        if let Some(d) = parsed {
            data.home_dc = d.home_dc;
            for o in d.dc_options {
                data.dc_options.insert(o.id, o);
            }
            data.peer_infos = d.peers.into_iter().map(|p| (p.id(), p)).collect::<HashMap<PeerId, PeerInfo>>();
            data.updates_state = d.updates;
        }
        FileSession { data: Mutex::new(data), path, dirty: AtomicBool::new(false), unread: AtomicBool::new(unread) }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, SessionData>, Poisoned> {
        self.data.lock().map_err(|_| Poisoned)
    }

    fn touch(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Writes the file when something changed (called every few seconds and
    /// at the moments that matter: after the login, on the way out)
    pub fn save(&self) {
        if self.unread.load(Ordering::Relaxed) {
            // The file could not be read when we started. If the host can
            // seal now, the key was there and the file itself is beyond
            // reading (damaged, from another phone): a new sign-in may
            // replace it. With no key yet it is left alone
            if CODEC.get().is_some_and(|c| (c.seal)(b"x").is_some()) && self.dirty.load(Ordering::Relaxed) {
                self.unread.store(false, Ordering::Relaxed);
            } else {
                return;
            }
        }
        if !self.dirty.swap(false, Ordering::Relaxed) {
            return;
        }
        let Ok(d) = self.lock() else { return };
        let disk = Disk {
            home_dc: d.home_dc,
            dc_options: d.dc_options.values().cloned().collect(),
            peers: d.peer_infos.values().cloned().collect(),
            updates: d.updates_state.clone(),
        };
        drop(d);
        let Ok(bytes) = serde_json::to_vec(&disk) else { return };
        let bytes = match CODEC.get() {
            Some(c) => match (c.seal)(&bytes) {
                Some(sealed) => [SEALED, &sealed[..]].concat(),
                // cannot seal now: try again at the next save, nothing in plain
                None => {
                    self.dirty.store(true, Ordering::Relaxed);
                    return;
                }
            },
            None => bytes,
        };
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // the keys in here are the account: only the user reads the file
        let tmp = self.path.with_extension("tmp");
        let ok = {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(&bytes)).is_ok()
        };
        if ok {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    /// Signed out: nothing of the account stays on the device
    pub fn forget(&self) {
        if let Ok(mut d) = self.lock() {
            *d = SessionData::default();
        }
        let _ = std::fs::remove_file(&self.path);
        self.unread.store(false, Ordering::Relaxed);
        self.dirty.store(false, Ordering::Relaxed);
    }
}

impl Session for FileSession {
    type Error = Poisoned;

    fn home_dc_id(&self) -> Result<i32, Poisoned> {
        Ok(self.lock()?.home_dc)
    }

    fn set_home_dc_id(&self, dc_id: i32) -> BoxFuture<'_, Result<(), Poisoned>> {
        Box::pin(async move {
            self.lock()?.home_dc = dc_id;
            self.touch();
            Ok(())
        })
    }

    fn dc_option(&self, dc_id: i32) -> Result<Option<DcOption>, Poisoned> {
        Ok(self.lock()?.dc_options.get(&dc_id).cloned())
    }

    fn set_dc_option(&self, dc_option: &DcOption) -> BoxFuture<'_, Result<(), Poisoned>> {
        let o = dc_option.clone();
        Box::pin(async move {
            self.lock()?.dc_options.insert(o.id, o);
            self.touch();
            Ok(())
        })
    }

    fn peer(&self, peer: PeerId) -> BoxFuture<'_, Result<Option<PeerInfo>, Poisoned>> {
        Box::pin(async move { Ok(self.lock()?.peer_infos.get(&peer).cloned()) })
    }

    fn cache_peer(&self, peer: PeerInfo) -> BoxFuture<'_, Result<(), Poisoned>> {
        Box::pin(async move {
            self.lock()?.peer_infos.entry(peer.id()).or_insert_with(|| peer.clone()).extend_info(&peer);
            self.touch();
            Ok(())
        })
    }

    fn updates_state(&self) -> BoxFuture<'_, Result<UpdatesState, Poisoned>> {
        Box::pin(async move { Ok(self.lock()?.updates_state.clone()) })
    }

    fn set_update_state(&self, update: UpdateState) -> BoxFuture<'_, Result<(), Poisoned>> {
        Box::pin(async move {
            let mut d = self.lock()?;
            match update {
                UpdateState::All(s) => d.updates_state = s,
                UpdateState::Primary { pts, date, seq } => {
                    d.updates_state.pts = pts;
                    d.updates_state.date = date;
                    d.updates_state.seq = seq;
                }
                UpdateState::Secondary { qts } => d.updates_state.qts = qts,
                UpdateState::Channel { id, pts } => {
                    d.updates_state.channels.retain(|c| c.id != id);
                    d.updates_state.channels.push(ChannelState { id, pts });
                }
            }
            drop(d);
            self.touch();
            Ok(())
        })
    }
}
