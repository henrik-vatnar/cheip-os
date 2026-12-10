//! Tiles in the background: two threads fetch and draw the tiles the screen
//! needs, the newest asked first; tiles no longer on screen are dropped from
//! the queue before any work is done on them.
use super::net;
use super::render::{self, Label};
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub z: u32,
    pub x: u32,
    pub y: u32,
    pub dark: bool,
}

pub struct Done {
    pub key: Key,
    /// None: the tile could not be fetched (offline), tried again later
    pub pixels: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    pub labels: Vec<Label>,
}

struct Queue {
    todo: VecDeque<Key>,
    /// what the screen shows now: anything else waiting is thrown away
    wanted: HashSet<Key>,
    busy: HashSet<Key>,
}

#[derive(Clone)]
pub struct Tiles {
    q: Arc<(Mutex<Queue>, Condvar)>,
}

impl Tiles {
    pub fn start(done: impl Fn(Done) + Send + Sync + 'static) -> Self {
        let q = Arc::new((Mutex::new(Queue { todo: VecDeque::new(), wanted: HashSet::new(), busy: HashSet::new() }), Condvar::new()));
        let done = Arc::new(done);
        let source: Arc<Mutex<Option<(String, u32)>>> = Arc::new(Mutex::new(None));
        for _ in 0..2 {
            let (q, done, source) = (q.clone(), done.clone(), source.clone());
            std::thread::spawn(move || loop {
                let key = {
                    let (m, cv) = &*q;
                    let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                    'pick: loop {
                        // the last asked is the one the finger is on now
                        while let Some(k) = g.todo.pop_back() {
                            if g.wanted.contains(&k) && !g.busy.contains(&k) {
                                g.busy.insert(k);
                                break 'pick k;
                            }
                        }
                        g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let src = {
                    let mut s = source.lock().unwrap_or_else(|e| e.into_inner());
                    if s.is_none() {
                        *s = net::tile_source();
                    }
                    s.clone()
                };
                let mut out = Done { key, pixels: None, labels: Vec::new() };
                if let Some((url, max)) = src {
                    let sz = key.z.min(max);
                    let sh = key.z - sz;
                    if let Some(data) = net::tile(&url, sz, key.x >> sh, key.y >> sh) {
                        if let Some((rgba, labels)) = render::draw(&data, key.z, key.x, key.y, sz, key.dark) {
                            out.pixels = Some(slint::SharedPixelBuffer::clone_from_slice(&rgba, render::PX, render::PX));
                            out.labels = labels;
                        }
                    }
                }
                {
                    let mut g = q.0.lock().unwrap_or_else(|e| e.into_inner());
                    g.busy.remove(&key);
                }
                done(out);
            });
        }
        // the disk is kept under 150 MB, once a while after starting
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(60));
            net::trim_cache(150 * 1024 * 1024);
        });
        Tiles { q }
    }

    /// The tiles the screen shows now, the most important last
    pub fn want(&self, keys: &[Key]) {
        let (m, cv) = &*self.q;
        let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
        g.wanted = keys.iter().copied().collect();
        g.todo.retain(|k| keys.contains(k));
        for k in keys {
            if !g.todo.contains(k) && !g.busy.contains(k) {
                g.todo.push_back(*k);
            }
        }
        cv.notify_all();
    }
}
