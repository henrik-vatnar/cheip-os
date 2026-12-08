//! Wayland compositor for outside apps (the browser, later Android through
//! Waydroid). The protocol side runs on its own thread; the shell draws the
//! windows: every new frame of an app is put together here (surface, its
//! subsurfaces and popups) into one RGBA picture and handed to the UI thread,
//! which shows it in the app window like a system app. Touch and keys from
//! the shell come back here and go to the app.
//!
//! Buffers are shared memory (wl_shm): the apps draw on the CPU (GTK with the
//! cairo renderer, Firefox with software WebRender). GPU buffers (dmabuf) are
//! shown as textures without a copy when the shell draws with the GPU.
//!
//! Cost per frame matters on the Lumia (one screen is 720x1224x4 = 3.5 MB):
//! - a commit copies only the rectangles the app says it damaged into a
//!   buffer kept per surface, so a blinking caret copies a few rows, not the
//!   whole page;
//! - on the GPU path the pixels stay in the app's own byte order and the shell
//!   uploads only the damaged rows into a texture it keeps (no swizzle, no
//!   new texture per frame);
//! - frame callbacks go out once the shell has drawn the frame, so the app
//!   draws at the display's pace and never faster than the shell can show.

use std::collections::HashMap;
use std::os::unix::io::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smithay::backend::allocator::{dmabuf::Dmabuf, Buffer, Format, Fourcc, Modifier};
use smithay::backend::renderer::utils::Buffer as WaylandBuffer;
use smithay::delegate_compositor;
use smithay::delegate_dmabuf;
use smithay::delegate_text_input_manager;
use smithay::wayland::text_input::{TextInputHandle, TextInputManagerState};
use smithay::delegate_data_device;
use smithay::delegate_output;
use smithay::delegate_seat;
use smithay::delegate_shm;
use smithay::delegate_xdg_shell;
use smithay::delegate_viewporter;
use smithay::wayland::viewporter::{ViewportCachedState, ViewporterState};
use smithay::input::keyboard::{FilterResult, XkbConfig};
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::{channel, generic::Generic, EventLoop, Interest, PostAction};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_output, wl_seat, wl_shm, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client, Display, Resource};
use smithay::utils::{Logical, Point, Serial, Transform, SERIAL_COUNTER};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::dmabuf::{get_dmabuf, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::compositor::{
    get_parent, with_states, with_surface_tree_downward, BufferAssignment, CompositorClientState, Damage,
    CompositorHandler, CompositorState, SubsurfaceCachedState, SurfaceAttributes, TraversalAction,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{with_buffer_contents, ShmHandler, ShmState};
use smithay::wayland::socket::ListeningSocketSource;

/// The shell imports app buffers as GPU textures (set by ToWl::Gpu)
static GPU: AtomicBool = AtomicBool::new(false);

/// Default for the standalone compositor (360×640 points at scale 2).
pub const SCALE: i32 = 2;

/// One surface of a window on the GPU path, in window points
pub struct Layer {
    /// the surface, stable while it lives (to keep its texture)
    pub key: u64,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub content: LayerContent,
}

pub enum LayerContent {
    /// same picture as in the last scene
    Keep,
    /// a new GPU buffer: make it a texture, give `token` back once replaced
    Dma { w: i32, h: i32, fourcc: u32, modifier: u64, fd: std::os::fd::OwnedFd, offset: u32, stride: u32, token: u64 },
    /// shared memory pixels kept by the compositor (premultiplied, `w` x `h`,
    /// rows of w*4 bytes, BGRA when `bgra`): the shell keeps a texture per
    /// surface and uploads only the `damage` rows (y0, y1). Sent on every
    /// scene, with no damage when nothing changed, so a shell that lost its
    /// texture (window hidden and shown) can upload it whole again
    Shm { w: i32, h: i32, bgra: bool, pixels: Arc<Mutex<Vec<u8>>>, damage: Vec<(i32, i32)> },
}

/// From the compositor to the shell
pub enum ToUi {
    /// The window as layers (surface, subsurfaces, popups): GPU buffers are
    /// shown without a copy. Firefox draws the page in a subsurface
    Scene { id: u32, layers: Vec<Layer> },
    /// A new window (an app's main window)
    Opened { id: u32, app_id: String, title: String },
    Title { id: u32, title: String },
    /// A new picture of the window: RGBA, premultiplied, w x h pixels, in
    /// the buffer type the shell's image takes (no copy on the UI side)
    Frame { id: u32, buf: slint::SharedPixelBuffer<slint::Rgba8Pixel> },
    Closed { id: u32 },
    /// The app wants text (a field got focus) or not any more
    Keyboard(bool),
    /// A new GPU frame of the window, shown without a copy: the shell makes
    /// it a texture. Give `token` back (ToWl::Release) once it is replaced
    Dma { id: u32, w: i32, h: i32, fourcc: u32, modifier: u64, fd: std::os::fd::OwnedFd, offset: u32, stride: u32, token: u64 },
}

/// From the shell to the compositor
pub enum ToWl {
    /// Touch in window points (logical): 0 down, 1 move, 2 up
    Touch { id: u32, kind: u8, slot: i32, x: f64, y: f64 },
    /// Text typed on the shell keyboard
    Text(String),
    /// A key by evdev code (backspace, enter, arrows, KEY_BACK for Android)
    Key(u32),
    /// Keys held, then a key (Alt+Left: back in a browser)
    Chord(Vec<u32>, u32),
    /// Window size in points (the space under the status bar)
    Size { w: i32, h: i32 },
    /// Ask the app to close the window
    Close { id: u32 },
    /// The shell shows this window (frames are made only for it)
    Show(Option<u32>),
    /// The shell's GPU can take app buffers as textures (true) or not
    Gpu(bool),
    /// A GPU frame is no longer on screen: its buffer goes back to the app
    Release(u64),
    /// The shell has drawn the last frame it was given: the compositor may
    /// send the next one and tell the app to draw again (frame callbacks)
    Presented,
}

pub struct Handle {
    pub tx: channel::Sender<ToWl>,
    /// The UI took the last frame: the compositor may make the next one
    pub taken: Arc<AtomicBool>,
    pub socket: String,
}

/// The surface's current GPU buffer, kept (not released) while on screen
struct SurfaceDma {
    // The committed surface and each imported texture share responsibility
    // for the buffer. Smithay releases it when the last reference goes away.
    buf: WaylandBuffer,
    dma: Dmabuf,
    fresh: bool,
    scale: i32,
}

#[derive(Default)]
struct SurfacePixels {
    w: i32,
    h: i32,
    scale: i32,
    /// new content counter, and the one last sent in a scene
    version: u64,
    sent: u64,
    /// The surface's picture, premultiplied, rows of w*4 bytes. Kept between
    /// commits so a commit copies only what it damaged; shared with the UI
    /// thread, which uploads the damaged rows into its texture from here
    pixels: Arc<Mutex<Vec<u8>>>,
    /// byte order in `pixels`: BGRA (the app's own ARGB8888 bytes, kept as
    /// they are on the GPU path) or RGBA (what the CPU path draws)
    bgra: bool,
    /// rows changed since the last scene, in buffer pixels
    damage: Vec<(i32, i32)>,
}

/// A damaged rectangle in buffer pixels
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Rows (y0, y1) touched by a list of row ranges, sorted and merged, so the
/// shell uploads every row once
fn merge_rows(mut rows: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    rows.retain(|r| r.1 > r.0);
    rows.sort_unstable();
    let mut out: Vec<(i32, i32)> = Vec::with_capacity(rows.len());
    for r in rows {
        match out.last_mut() {
            Some(l) if r.0 <= l.1 => l.1 = l.1.max(r.1),
            _ => out.push(r),
        }
    }
    out
}

/// Copy one rectangle of a client buffer into the kept picture. `swap`
/// exchanges R and B (ARGB8888 bytes are B G R A in memory), `opaque` sets
/// alpha to 255 (the X formats leave that byte undefined). A whole pixel is
/// one u32, so the compiler turns the loops into NEON on the phone; with
/// nothing to change the row is a plain memcpy
fn copy_rect(src: &[u8], stride: usize, dst: &mut [u8], w: usize, r: Rect, swap: bool, opaque: bool) {
    let amask: u32 = if opaque { 0xff00_0000 } else { 0 };
    let (x0, x1) = (r.x as usize * 4, (r.x + r.w) as usize * 4);
    for y in r.y as usize..(r.y + r.h) as usize {
        let s = &src[y * stride + x0..y * stride + x1];
        let o = &mut dst[y * w * 4 + x0..y * w * 4 + x1];
        if !swap && !opaque {
            o.copy_from_slice(s);
            continue;
        }
        for (sp, op) in s.chunks_exact(4).zip(o.chunks_exact_mut(4)) {
            let v = u32::from_le_bytes([sp[0], sp[1], sp[2], sp[3]]);
            let v = if swap { (v & 0xff00_ff00) | ((v >> 16) & 0xff) | ((v & 0xff) << 16) } else { v };
            op.copy_from_slice(&(v | amask).to_le_bytes());
        }
    }
}

/// Damage of a commit in buffer pixels, clipped to the buffer. None means
/// the whole buffer: no damage given, or surface damage we can't map to
/// buffer pixels exactly (a viewport scales it, a transform turns it)
fn buffer_damage(damage: &[Damage], scale: i32, scaled: bool, transformed: bool, w: i32, h: i32) -> Option<Vec<Rect>> {
    if damage.is_empty() || transformed {
        return None;
    }
    let mut out = Vec::with_capacity(damage.len());
    for d in damage {
        let (x, y, rw, rh) = match d {
            Damage::Buffer(r) => (r.loc.x, r.loc.y, r.size.w, r.size.h),
            Damage::Surface(_) if scaled => return None,
            Damage::Surface(r) => (r.loc.x.saturating_mul(scale), r.loc.y.saturating_mul(scale), r.size.w.saturating_mul(scale), r.size.h.saturating_mul(scale)),
        };
        let (x0, y0) = (x.clamp(0, w), y.clamp(0, h));
        let (x1, y1) = (x.saturating_add(rw).clamp(0, w), y.saturating_add(rh).clamp(0, h));
        if x1 > x0 && y1 > y0 {
            out.push(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 });
        }
    }
    // many small rectangles: one bounding box is cheaper than many short rows
    if out.len() > 32 {
        let x0 = out.iter().map(|r| r.x).min().unwrap_or(0);
        let y0 = out.iter().map(|r| r.y).min().unwrap_or(0);
        let x1 = out.iter().map(|r| r.x + r.w).max().unwrap_or(w);
        let y1 = out.iter().map(|r| r.y + r.h).max().unwrap_or(h);
        out = vec![Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }];
    }
    Some(out)
}

struct Win {
    id: u32,
    top: ToplevelSurface,
    title: String,
    dirty: bool,
    /// windows under a dialog: the dialog takes the place of the app's
    /// window (shown and touched) until it closes, then the one under it
    /// comes back (Flare's error dialog took every touch, unseen)
    under: Vec<ToplevelSurface>,
}

struct State {
    compositor: CompositorState,
    xdg: XdgShellState,
    shm: ShmState,
    seat_state: SeatState<State>,
    data_device: DataDeviceState,
    _outputs: OutputManagerState,
    dmabuf: DmabufState,
    _dmabuf_global: Option<DmabufGlobal>,
    output: Output,
    seat: Seat<State>,
    wins: Vec<Win>,
    popups: Vec<(PopupSurface, u32)>,
    next_id: u32,
    shown: Option<u32>,
    size: (i32, i32),
    ui: Box<dyn Fn(ToUi) + Send>,
    taken: Arc<AtomicBool>,
    start: Instant,
    touch_focus: HashMap<i32, (WlSurface, Point<f64, Logical>)>,
    /// textures from app buffers in the shell (zero copy)
    gpu: bool,
    held: HashMap<u64, WaylandBuffer>,
    next_token: u64,
    _text_input: TextInputManagerState,
    _viewporter: ViewporterState,
    /// text-input: instances told about the focus, keyboard asked for
    ti_seen: usize,
    ti_focus: Option<WlSurface>,
    kb_wanted: bool,
    /// the frame last handed to the shell: window, when, and whether the
    /// shell got anything to draw (frame callbacks wait for it)
    awaiting: Option<(u32, Instant, bool)>,
    /// surfaces and places of the last scene, to see when it changed
    last_layout: Vec<(u64, f32, f32, f32, f32)>,
}

#[derive(Default)]
struct ClientState {
    compositor_state: CompositorClientState,
    /// the browser (Cheip Web), known from the socket's peer when it connects
    browser: bool,
}
impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _: &wl_buffer::WlBuffer) {}
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }
    fn commit(&mut self, surface: &WlSurface) {
        // Copy the new buffer out of the client's memory at once and give it
        // back: the app can draw the next frame into it meanwhile
        with_states(surface, |states| {
            // a viewport scales the surface: its surface damage can't be
            // mapped to buffer pixels one to one
            let scaled = {
                let mut vp = states.cached_state.get::<ViewportCachedState>();
                let v = vp.current();
                v.src.is_some() || v.dst.is_some()
            };
            let mut guard = states.cached_state.get::<SurfaceAttributes>();
            let attrs = guard.current();
            let scale = attrs.buffer_scale.max(1);
            let transformed = attrs.buffer_transform != wl_output::Transform::Normal;
            // damage piles up from commit to commit until it is taken: taken
            // here every time (it grew without end before)
            let damage: Vec<Damage> = attrs.damage.drain(..).collect();
            let assignment = attrs.buffer.take();
            if let Some(BufferAssignment::NewBuffer(buf)) = assignment {
                let px = states.data_map.get_or_insert_threadsafe(|| Mutex::new(SurfacePixels::default()));
                let mut px = px.lock().unwrap();
                if let Ok(dma) = get_dmabuf(&buf) {
                    if GPU.load(Ordering::Relaxed) {
                        // zero copy: the shell samples the buffer itself
                        let slot = states.data_map.get_or_insert_threadsafe(|| Mutex::new(None::<SurfaceDma>));
                        let mut slot = slot.lock().unwrap();
                        let committed = slot.as_ref().filter(|old| old.buf == buf)
                            .map(|old| old.buf.clone())
                            .unwrap_or_else(|| WaylandBuffer::with_implicit(buf.clone()));
                        *slot = Some(SurfaceDma { buf: committed, dma: dma.clone(), fresh: true, scale });
                        px.w = 0;
                        return;
                    }
                    copy_dmabuf(dma, &mut px, scale);
                }
                if let Some(slot) = states.data_map.get::<Mutex<Option<SurfaceDma>>>() {
                    slot.lock().unwrap().take();
                }
                let gpu = GPU.load(Ordering::Relaxed);
                let _ = with_buffer_contents(&buf, |ptr, len, d| {
                    let (w, h, stride, off) = (d.width, d.height, d.stride, d.offset);
                    if w <= 0 || h <= 0 || stride < w * 4 || (off + stride * h) as usize > len {
                        return;
                    }
                    // ARGB/XRGB8888 are B G R A in memory, ABGR/XBGR8888 are
                    // R G B A: the GPU path keeps the app's order (the texture
                    // upload takes either), the CPU path needs RGBA
                    let src_bgra = matches!(d.format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888);
                    let opaque = matches!(d.format, wl_shm::Format::Xrgb8888 | wl_shm::Format::Xbgr8888);
                    let keep_bgra = gpu && src_bgra;
                    let src = unsafe { std::slice::from_raw_parts(ptr.add(off as usize), (stride * h) as usize) };
                    let full_rect = Rect { x: 0, y: 0, w, h };
                    // the whole buffer when the kept picture can't take a part:
                    // new size, other byte order, never filled
                    let same = px.w == w && px.h == h && px.bgra == keep_bgra && px.version > 0;
                    let rects = if same { buffer_damage(&damage, scale, scaled, transformed, w, h) } else { None };
                    let rects = rects.unwrap_or_else(|| vec![full_rect]);
                    {
                        let mut pixels = px.pixels.lock().unwrap();
                        let need = (w * h * 4) as usize;
                        if pixels.len() != need {
                            // a new size: a new buffer (the UI may still upload
                            // from the old one, it holds its own Arc)
                            drop(pixels);
                            px.pixels = Arc::new(Mutex::new(vec![0u8; need]));
                            pixels = px.pixels.lock().unwrap();
                        }
                        for r in &rects {
                            copy_rect(src, stride as usize, &mut pixels, w as usize, *r, src_bgra != keep_bgra, opaque);
                        }
                    }
                    if !same {
                        px.damage.clear();
                    }
                    px.damage.extend(rects.iter().map(|r| (r.y, r.y + r.h)));
                    // rows from many commits: merged now and then, so a scene
                    // never carries a long list
                    if px.damage.len() > 64 {
                        let d = std::mem::take(&mut px.damage);
                        px.damage = merge_rows(d);
                    }
                    px.w = w;
                    px.h = h;
                    px.bgra = keep_bgra;
                    px.scale = scale;
                    px.version += 1;
                });
                buf.release();
            } else if let Some(BufferAssignment::Removed) = assignment {
                if let Some(slot) = states.data_map.get::<Mutex<Option<SurfaceDma>>>() {
                    slot.lock().unwrap().take();
                }
                if let Some(px) = states.data_map.get::<Mutex<SurfacePixels>>() {
                    let mut px = px.lock().unwrap();
                    px.w = 0;
                    px.h = 0;
                }
            }
        });
        // Mark the window this surface belongs to
        let mut root = surface.clone();
        while let Some(p) = get_parent(&root) {
            root = p;
        }
        let popup_parent = self.popups.iter().find(|(p, _)| p.wl_surface() == &root).map(|(_, id)| *id);
        for w in self.wins.iter_mut() {
            if w.top.wl_surface() == &root || popup_parent == Some(w.id) {
                w.dirty = true;
                self.output.enter(&root);
            }
        }
        // Title changes come with commits
        let mut changed = Vec::new();
        for w in self.wins.iter_mut() {
            let t = with_states(w.top.wl_surface(), |s| {
                s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok().and_then(|d| d.title.clone()))
            })
            .unwrap_or_default();
            if t != w.title {
                w.title = t.clone();
                changed.push((w.id, t));
            }
        }
        for (id, title) in changed {
            (self.ui)(ToUi::Title { id, title });
        }
    }
}

/// An xdg popup which requested the seat (e.g. a menu rather than GTK's
/// insertion handle). Stored on the surface so it vanishes with the popup.
struct GrabbingPopup;

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        // Phone windows: always the whole app area, no decorations
        let (w, h) = self.size;
        surface.with_pending_state(|s| {
            s.states.set(xdg_toplevel::State::Activated);
            s.states.set(xdg_toplevel::State::Maximized);
            s.size = Some((w, h).into());
        });
        surface.send_configure();
        // a dialog of a window we have: it stands in for that window
        if let Some(parent) = surface.parent() {
            if let Some(w) = self.wins.iter_mut().find(|w| w.top.wl_surface() == &parent) {
                self.output.enter(surface.wl_surface());
                let old = std::mem::replace(&mut w.top, surface);
                w.under.push(old);
                w.dirty = true;
                let s = w.top.wl_surface().clone();
                if let Some(k) = self.seat.get_keyboard() {
                    k.set_focus(self, Some(s), SERIAL_COUNTER.next_serial());
                }
                return;
            }
        }
        self.next_id += 1;
        let id = self.next_id;
        let app_id = with_states(surface.wl_surface(), |s| {
            s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok().and_then(|d| d.app_id.clone()))
        })
        .unwrap_or_default();
        self.output.enter(surface.wl_surface());
        if let Some(k) = self.seat.get_keyboard() {
            k.set_focus(self, Some(surface.wl_surface().clone()), SERIAL_COUNTER.next_serial());
        }
        self.wins.push(Win { id, top: surface, title: String::new(), dirty: true, under: Vec::new() });
        (self.ui)(ToUi::Opened { id, app_id, title: String::new() });
    }
    // Cheip Web with "Faster pages" on: drawn at scale 1, shown twice as big.
    // A quarter of the pixels for the 1.2 GHz CPU to paint, a softer picture
    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        let app_id = with_states(surface.wl_surface(), |s| {
            s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().ok().and_then(|d| d.app_id.clone()))
        })
        .unwrap_or_default();
        if app_id == "org.cheipos.web" && web_lowres() {
            with_states(surface.wl_surface(), |s| {
                smithay::wayland::compositor::send_surface_state(surface.wl_surface(), s, 1, Transform::Normal);
            });
        }
    }
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        // a dialog closed: the window under it is back
        for w in self.wins.iter_mut() {
            if let Some(j) = w.under.iter().position(|u| u == &surface) {
                w.under.remove(j);
                return;
            }
            if w.top == surface {
                if let Some(prev) = w.under.pop() {
                    w.top = prev;
                    w.dirty = true;
                    let s = w.top.wl_surface().clone();
                    if let Some(k) = self.seat.get_keyboard() {
                        k.set_focus(self, Some(s), SERIAL_COUNTER.next_serial());
                    }
                    return;
                }
            }
        }
        if let Some(i) = self.wins.iter().position(|w| w.top == surface) {
            let id = self.wins.remove(i).id;
            (self.ui)(ToUi::Closed { id });
        }
    }
    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        // menus and dropdowns kept inside the screen: flipped or slid back
        // when they would open past an edge (they went off screen on 04/12)
        let g = self.popup_geometry(&surface, &positioner);
        surface.with_pending_state(|s| s.geometry = g);
        let _ = surface.send_configure();
        // the popup belongs to the window its parent surface is part of
        let mut parent = surface.get_parent_surface();
        let mut id = None;
        while let Some(p) = parent {
            if let Some(w) = self.wins.iter().find(|w| w.top.wl_surface() == &p) {
                id = Some(w.id);
                break;
            }
            if let Some((pp, pid)) = self.popups.iter().find(|(pp, _)| pp.wl_surface() == &p) {
                let _ = pp;
                id = Some(*pid);
                break;
            }
            parent = get_parent(&p);
        }
        if let Some(id) = id {
            self.popups.push((surface, id));
        }
    }
    fn popup_destroyed(&mut self, surface: PopupSurface) {
        if let Some(i) = self.popups.iter().position(|(p, _)| *p == surface) {
            let (_, id) = self.popups.remove(i);
            if let Some(w) = self.wins.iter_mut().find(|w| w.id == id) {
                w.dirty = true;
            }
        }
    }
    fn grab(&mut self, surface: PopupSurface, _: wl_seat::WlSeat, _: Serial) {
        with_states(surface.wl_surface(), |s| s.data_map.insert_if_missing(|| GrabbingPopup));
    }
    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        let g = self.popup_geometry(&surface, &positioner);
        surface.with_pending_state(|s| s.geometry = g);
        surface.send_repositioned(token);
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }
}

impl SelectionHandler for State {
    type SelectionUserData = ();
    // An app copied something (Ctrl+C or its own menu): its text goes into
    // the keyboard's clipboard too, the last five copies
    fn new_selection(
        &mut self,
        ty: smithay::wayland::selection::SelectionTarget,
        source: Option<smithay::wayland::selection::SelectionSource>,
        seat: Seat<Self>,
    ) {
        if !matches!(ty, smithay::wayland::selection::SelectionTarget::Clipboard) {
            return;
        }
        let Some(src) = source else { return };
        let mimes = src.mime_types();
        let Some(mime) = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"]
            .iter()
            .find(|m| mimes.iter().any(|x| x == *m))
            .map(|m| m.to_string())
        else {
            return;
        };
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return;
        }
        use std::os::fd::FromRawFd;
        let (rd, wr) = unsafe { (std::fs::File::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        if smithay::wayland::selection::data_device::request_data_device_client_selection(&seat, mime, wr).is_err() {
            return;
        }
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            // a copy is text, not a file: 64 KB at most
            let _ = rd.take(65536).read_to_end(&mut buf);
            let t = String::from_utf8_lossy(&buf).to_string();
            if !t.trim().is_empty() {
                let _ = slint::invoke_from_event_loop(move || crate::controller::clip_copied(&t));
            }
        });
    }
}
impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}
impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {
    fn send(&mut self, _: String, _: OwnedFd, _: Seat<Self>) {}
}
impl OutputHandler for State {}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }
    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        // only single plane linear buffers: those the CPU can read
        if dmabuf.num_planes() == 1 && (dmabuf.format().modifier == Modifier::Linear || GPU.load(Ordering::Relaxed)) {
            let _ = notifier.successful::<State>();
        } else {
            notifier.failed();
        }
    }
}

/// GPU buffers in linear layout (the only ones offered): map and copy
fn copy_dmabuf(d: &Dmabuf, px: &mut SurfacePixels, scale: i32) {
    use std::os::fd::AsRawFd;
    let size = d.size();
    let (w, h) = (size.w, size.h);
    let fmt = d.format().code;
    let Some(fd) = d.handles().next() else { return };
    let off = d.offsets().next().unwrap_or(0) as usize;
    let stride = d.strides().next().unwrap_or(0) as usize;
    if w <= 0 || h <= 0 || stride < w as usize * 4 {
        return;
    }
    let len = off + stride * h as usize;
    // DMA_BUF_IOCTL_SYNC: start/end of a CPU read
    #[repr(C)]
    struct Sync { flags: u64 }
    const SYNC: u64 = 0x40086200; // _IOW('b', 0, u64)
    let raw = fd.as_raw_fd();
    unsafe {
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, raw, 0);
        if p == libc::MAP_FAILED {
            return;
        }
        let s = Sync { flags: 1 | 0 }; // READ | START
        libc::ioctl(raw, SYNC as _, &s);
        let src = std::slice::from_raw_parts((p as *const u8).add(off), stride * h as usize);
        let opaque = matches!(fmt, Fourcc::Xrgb8888 | Fourcc::Xbgr8888);
        let bgr = matches!(fmt, Fourcc::Argb8888 | Fourcc::Xrgb8888);
        // the CPU path: RGBA, the whole buffer (one read of uncached memory)
        let need = (w * h * 4) as usize;
        if px.pixels.lock().unwrap().len() != need {
            px.pixels = Arc::new(Mutex::new(vec![0u8; need]));
        }
        copy_rect(src, stride, &mut px.pixels.lock().unwrap(), w as usize, Rect { x: 0, y: 0, w, h }, bgr, opaque);
        let e = Sync { flags: 1 | 4 }; // READ | END
        libc::ioctl(raw, SYNC as _, &e);
        libc::munmap(p, len);
    }
    px.w = w;
    px.h = h;
    px.scale = scale;
    px.bgra = false;
    px.damage = vec![(0, h)];
    px.version += 1;
}

delegate_compositor!(State);
delegate_xdg_shell!(State);
delegate_shm!(State);
delegate_seat!(State);
delegate_data_device!(State);
delegate_output!(State);
delegate_dmabuf!(State);
delegate_text_input_manager!(State);
// Firefox draws the page in a subsurface whose buffer is in screen pixels
// and sets its size in points with wp_viewport. Without the protocol the
// page came out twice as big and covered the toolbar (Firefox on 0.4.96)
delegate_viewporter!(State);

/// Window geometry offset (client side shadows): where the window starts in its surface
fn geometry_offset(top: &ToplevelSurface) -> Point<i32, Logical> {
    with_states(top.wl_surface(), |s| {
        s.cached_state
            .get::<smithay::wayland::shell::xdg::SurfaceCachedState>()
            .current()
            .geometry
            .map(|g| g.loc)
            .unwrap_or_default()
    })
}

/// The browser's "Faster pages" option (a file Cheip Web's settings write)
fn web_lowres() -> bool {
    let base = std::env::var("XDG_DATA_HOME").ok().map(std::path::PathBuf::from)
        .or_else(|| std::env::var("HOME").ok().map(|h| std::path::Path::new(&h).join(".local/share")));
    base.map(|b| b.join("cheip-web").join("lowres")).map(|f| std::fs::read_to_string(f).map(|v| v.trim() == "1").unwrap_or(false)).unwrap_or(false)
}

/// Size of a surface on screen, in points: the wp_viewport destination when
/// the client set one, otherwise the buffer divided by its scale
fn surface_points(states: &smithay::wayland::compositor::SurfaceData, w: i32, h: i32, scale: i32) -> (f32, f32) {
    if let Some(d) = states.cached_state.get::<ViewportCachedState>().current().dst {
        return (d.w as f32, d.h as f32);
    }
    let sc = scale.max(1) as f32;
    (w as f32 / sc, h as f32 / sc)
}

/// CHEIP_WL_DEBUG: every surface of a window, where and how big
fn debug_tree(surface: &WlSurface, off: Point<i32, Logical>) {
    let mut lines = Vec::new();
    with_surface_tree_downward(
        surface,
        Point::<i32, Logical>::from((-off.x, -off.y)),
        |_, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
            }
            TraversalAction::DoChildren(loc)
        },
        |_, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
            }
            let (w, h, sc) = states
                .data_map
                .get::<Mutex<SurfacePixels>>()
                .map(|p| {
                    let p = p.lock().unwrap();
                    (p.w, p.h, p.scale)
                })
                .unwrap_or((0, 0, 0));
            let (pw, ph) = surface_points(states, w, h, sc);
            lines.push(format!("{:?} at {},{} buffer {}x{} scale {} -> {}x{} pt", states.role, loc.x, loc.y, w, h, sc, pw, ph));
        },
        |_, _, _| true,
    );
    eprintln!("wl tree (offset {},{}): {}", off.x, off.y, lines.join(" | "));
}

/// Draw a surface tree into `out` (RGBA, ow x oh pixels) at `at` (points)
fn paint_tree(surface: &WlSurface, at: Point<i32, Logical>, out: &mut [u8], ow: i32, oh: i32, scale: i32) {
    with_surface_tree_downward(
        surface,
        at,
        |_, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                let mut g = states.cached_state.get::<SubsurfaceCachedState>();
                loc += g.current().location;
            }
            TraversalAction::DoChildren(loc)
        },
        |_, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                let mut g = states.cached_state.get::<SubsurfaceCachedState>();
                loc += g.current().location;
            }
            let Some(px) = states.data_map.get::<Mutex<SurfacePixels>>() else { return };
            let px = px.lock().unwrap();
            if px.w == 0 {
                return;
            }
            let pixels = px.pixels.lock().unwrap();
            if pixels.len() < (px.w * px.h * 4) as usize {
                return;
            }
            // a picture kept for the GPU path is BGRA: swap while drawing
            // (only until the next commit after the GPU path was turned off)
            let (ri, bi) = if px.bgra { (2, 0) } else { (0, 2) };
            let over = |d: &mut [u8], s: &[u8]| {
                let a = s[3] as u32;
                if a == 255 && !px.bgra {
                    d.copy_from_slice(s);
                } else if a == 255 {
                    d.copy_from_slice(&[s[ri], s[1], s[bi], 255]);
                } else if a > 0 {
                    // premultiplied "over"
                    let sc = [s[ri], s[1], s[bi], s[3]];
                    for c in 0..4 {
                        d[c] = (sc[c] as u32 + d[c] as u32 * (255 - a) / 255) as u8;
                    }
                }
            };
            // Buffer pixels to screen pixels: the screen is `scale` pixels per
            // point; the size in points comes from the viewport or the scale
            let (pw, ph) = surface_points(states, px.w, px.h, px.scale);
            let (dx, dy) = (loc.x * scale, loc.y * scale);
            let dw = (pw * scale as f32) as i32;
            let dh = (ph * scale as f32) as i32;
            let (kx, ky) = (dw.max(1) as f32 / px.w as f32, dh.max(1) as f32 / px.h as f32);
            // One buffer pixel per screen pixel (a browser at scale 2, or with
            // a viewport): whole rows at once, no per-pixel scaling maths
            if dw == px.w && dh == px.h {
                let x0 = (-dx).max(0);
                let x1 = (ow - dx).min(dw);
                if x1 <= x0 {
                    return;
                }
                for y in 0..dh {
                    let oy = dy + y;
                    if oy < 0 || oy >= oh {
                        continue;
                    }
                    let src = &pixels[((y * px.w + x0) * 4) as usize..((y * px.w + x1) * 4) as usize];
                    let dst = &mut out[((oy * ow + dx + x0) * 4) as usize..((oy * ow + dx + x1) * 4) as usize];
                    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                        over(d, s);
                    }
                }
                return;
            }
            for y in 0..dh {
                let oy = dy + y;
                if oy < 0 || oy >= oh {
                    continue;
                }
                let sy = ((y as f32 / ky) as i32).min(px.h - 1);
                for x in 0..dw {
                    let ox = dx + x;
                    if ox < 0 || ox >= ow {
                        continue;
                    }
                    let sx = ((x as f32 / kx) as i32).min(px.w - 1);
                    let si = ((sy * px.w + sx) * 4) as usize;
                    let oi = ((oy * ow + ox) * 4) as usize;
                    over(&mut out[oi..oi + 4], &pixels[si..si + 4]);
                }
            }
        },
        |_, _, _| true,
    );
}

impl State {
    /// Frame callbacks for the frame last handed to the shell, once the shell
    /// has drawn it (ToWl::Presented): the app then draws its next frame
    /// while the display shows this one, never faster than the shell can show
    /// them. A frame the shell never draws (screen off, window hidden) frees
    /// the app after 100 ms; a commit that changed nothing on screen after one
    /// display refresh
    fn frame_done(&mut self) {
        let Some((id, at, sent)) = self.awaiting else { return };
        if sent {
            if !self.taken.load(Ordering::Acquire) && at.elapsed() < Duration::from_millis(100) {
                return;
            }
        } else if at.elapsed() < Duration::from_millis(16) {
            return;
        }
        self.taken.store(true, Ordering::Release);
        self.awaiting = None;
        let t = self.start.elapsed().as_millis() as u32;
        send_frames(w_surface(&self.wins, id).as_ref(), t);
        for (p, pid) in &self.popups {
            if *pid == id {
                send_frames(Some(p.wl_surface()), t);
            }
        }
    }

    fn compose(&mut self) {
        self.frame_done();
        let Some(id) = self.shown else { return };
        if self.awaiting.is_some() || !self.taken.load(Ordering::Acquire) {
            return;
        }
        let Some(w) = self.wins.iter_mut().find(|w| w.id == id && w.dirty) else { return };
        w.dirty = false;
        if self.gpu {
            let sent = self.compose_scene(id);
            self.awaiting = Some((id, Instant::now(), sent));
            return;
        }
        let scale = self.output.current_scale().integer_scale();
        let (ow, oh) = (self.size.0 * scale, self.size.1 * scale);
        // drawn straight into the buffer the shell's image takes: no copy on
        // the UI side
        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(ow as u32, oh as u32);
        let off = geometry_offset(&w.top);
        if std::env::var_os("CHEIP_WL_DEBUG").is_some() {
            debug_tree(w.top.wl_surface(), off);
        }
        let out = buf.make_mut_bytes();
        paint_tree(w.top.wl_surface(), Point::from((-off.x, -off.y)), out, ow, oh, scale);
        for (p, pid) in &self.popups {
            if *pid != id {
                continue;
            }
            let g = p.with_pending_state(|s| s.geometry);
            paint_tree(p.wl_surface(), Point::from((g.loc.x - off.x, g.loc.y - off.y)), out, ow, oh, scale);
        }
        self.taken.store(false, Ordering::Release);
        (self.ui)(ToUi::Frame { id, buf });
        self.awaiting = Some((id, Instant::now(), true));
    }

    /// GPU path: every surface of the window as its own layer. Returns false
    /// when nothing on screen changed (nothing sent to the shell)
    fn compose_scene(&mut self, id: u32) -> bool {
        let Some(w) = self.wins.iter().find(|w| w.id == id) else { return false };
        let off = geometry_offset(&w.top);
        let mut roots: Vec<(WlSurface, Point<i32, Logical>)> = vec![(w.top.wl_surface().clone(), Point::from((-off.x, -off.y)))];
        for (p, pid) in &self.popups {
            if *pid == id {
                let g = p.with_pending_state(|s| s.geometry);
                roots.push((p.wl_surface().clone(), Point::from((g.loc.x - off.x, g.loc.y - off.y))));
            }
        }
        // surfaces in drawing order with their place
        let mut list: Vec<(WlSurface, Point<i32, Logical>)> = Vec::new();
        for (root, at) in &roots {
            with_surface_tree_downward(
                root,
                *at,
                |_, states, loc| {
                    let mut loc = *loc;
                    if states.role == Some("subsurface") {
                        loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
                    }
                    TraversalAction::DoChildren(loc)
                },
                |surf, states, loc| {
                    let mut loc = *loc;
                    if states.role == Some("subsurface") {
                        loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
                    }
                    list.push((surf.clone(), loc));
                },
                |_, _, _| true,
            );
        }
        let mut layers = Vec::new();
        let mut layout = Vec::with_capacity(list.len());
        let mut changed = false;
        for (surf, loc) in &list {
            let key = surf.id().protocol_id() as u64;
            let layer = with_states(surf, |st| {
                if let Some(slot) = st.data_map.get::<Mutex<Option<SurfaceDma>>>() {
                    let mut slot = slot.lock().unwrap();
                    if let Some(d) = slot.as_mut() {
                        let size = d.dma.size();
                        // The UI drops its imported textures on hide. A
                        // static client need not commit again on reopen.
                        let content = if d.fresh || !self.last_layout.iter().any(|l| l.0 == key) {
                            let fd = d.dma.handles().next().and_then(|f| f.try_clone_to_owned().ok())?;
                            d.fresh = false;
                            let fmt = d.dma.format();
                            Some((
                                LayerContent::Dma {
                                    w: size.w,
                                    h: size.h,
                                    fourcc: fmt.code as u32,
                                    modifier: u64::from(fmt.modifier),
                                    fd,
                                    offset: d.dma.offsets().next().unwrap_or(0),
                                    stride: d.dma.strides().next().unwrap_or(0),
                                    token: 0,
                                },
                                Some(d.buf.clone()),
                            ))
                        } else {
                            Some((LayerContent::Keep, None))
                        }?;
                        let (pw, ph) = surface_points(st, size.w, size.h, d.scale);
                        return Some((pw, ph, content));
                    }
                }
                let px = st.data_map.get::<Mutex<SurfacePixels>>()?;
                let mut px = px.lock().unwrap();
                if px.w == 0 {
                    return None;
                }
                // the kept picture itself (no copy): the shell uploads the
                // rows changed since the last scene into its texture
                let damage = if px.version != px.sent {
                    px.sent = px.version;
                    merge_rows(std::mem::take(&mut px.damage))
                } else {
                    Vec::new()
                };
                let content = LayerContent::Shm { w: px.w, h: px.h, bgra: px.bgra, pixels: px.pixels.clone(), damage };
                let (pw, ph) = surface_points(st, px.w, px.h, px.scale);
                Some((pw, ph, (content, None)))
            });
            let Some((lw, lh, (mut content, buf))) = layer else { continue };
            match &mut content {
                LayerContent::Dma { token, .. } => {
                    changed = true;
                    if let Some(buf) = buf {
                        self.next_token += 1;
                        *token = self.next_token;
                        self.held.insert(self.next_token, buf);
                    }
                }
                LayerContent::Shm { damage, .. } if !damage.is_empty() => changed = true,
                _ => {}
            }
            let layer = Layer { key, x: loc.x as f32, y: loc.y as f32, w: lw, h: lh, content };
            layout.push((layer.key, layer.x, layer.y, layer.w, layer.h));
            layers.push(layer);
        }
        // surfaces added, gone or moved also change the picture
        if layout != self.last_layout {
            changed = true;
            self.last_layout = layout;
        }
        if !changed {
            return false;
        }
        self.taken.store(false, Ordering::Release);
        (self.ui)(ToUi::Scene { id, layers });
        true
    }

    /// The surface under a point of window `id` (points), and where it starts
    /// Where a popup goes: as asked, but constrained to the visible window
    /// (the app's area on screen), in the parent surface's coordinates
    fn popup_geometry(&self, surface: &PopupSurface, positioner: &PositionerState) -> smithay::utils::Rectangle<i32, Logical> {
        use smithay::utils::Rectangle;
        let Some(parent) = surface.get_parent_surface() else { return positioner.get_geometry() };
        // the parent is the window itself, or another popup of it
        let (top, ploc) = if let Some(w) = self.wins.iter().find(|w| w.top.wl_surface() == &parent) {
            (Some(w), Point::from((0, 0)))
        } else if let Some((pp, pid)) = self.popups.iter().find(|(pp, _)| pp.wl_surface() == &parent) {
            let pg = pp.with_pending_state(|s| s.geometry);
            (self.wins.iter().find(|w| w.id == *pid), pg.loc)
        } else {
            (None, Point::from((0, 0)))
        };
        let Some(w) = top else { return positioner.get_geometry() };
        let off = geometry_offset(&w.top);
        let target = Rectangle::new((off.x - ploc.x, off.y - ploc.y).into(), (self.size.0, self.size.1).into());
        positioner.get_unconstrained_geometry(target)
    }

    fn surface_at(&self, id: u32, x: f64, y: f64) -> Option<(WlSurface, Point<f64, Logical>)> {
        let w = self.wins.iter().find(|w| w.id == id)?;
        let off = geometry_offset(&w.top);
        // popups first (they are on top)
        for (p, pid) in self.popups.iter().rev() {
            if *pid != id {
                continue;
            }
            let g = p.with_pending_state(|s| s.geometry);
            let (px, py) = ((g.loc.x - off.x) as f64, (g.loc.y - off.y) as f64);
            if x >= px && y >= py && x < px + g.size.w as f64 && y < py + g.size.h as f64 {
                return Some((p.wl_surface().clone(), Point::from((px, py))));
            }
        }
        Some((w.top.wl_surface().clone(), Point::from((-off.x as f64, -off.y as f64))))
    }

    fn handle(&mut self, msg: ToWl) {
        let t = self.start.elapsed().as_millis() as u32;
        match msg {
            ToWl::Touch { id, kind, slot, x, y } => {
                let Some(touch) = self.seat.get_touch() else { return };
                let loc: Point<f64, Logical> = (x, y).into();
                match kind {
                    0 => {
                        let focus = self.surface_at(id, x, y);
                        if let Some(f) = &focus {
                            self.touch_focus.insert(slot, f.clone());
                            if let Some(k) = self.seat.get_keyboard() {
                                let mut root = f.0.clone();
                                while let Some(p) = get_parent(&root) {
                                    root = p;
                                }
                                if k.current_focus().as_ref() != Some(&root) {
                                    k.set_focus(self, Some(root), SERIAL_COUNTER.next_serial());
                                }
                            }
                        }
                        touch.down(self, focus, &DownEvent { slot: Some(slot as u32).into(), location: loc, serial: SERIAL_COUNTER.next_serial(), time: t });
                    }
                    1 => {
                        let focus = self.touch_focus.get(&slot).cloned();
                        touch.motion(self, focus, &MotionEvent { slot: Some(slot as u32).into(), location: loc, time: t });
                    }
                    _ => {
                        touch.up(self, &UpEvent { slot: Some(slot as u32).into(), serial: SERIAL_COUNTER.next_serial(), time: t });
                        self.touch_focus.remove(&slot);
                    }
                }
                touch.frame(self);
            }
            ToWl::Text(s) if self.text_active() => {
                if let Some(ti) = self.seat.user_data().get::<TextInputHandle>() {
                    ti.with_active_text_input(|t, _| t.commit_string(Some(s.clone())));
                    ti.done(false);
                }
            }
            // Backspace is always a real key press: web page fields (WebKit)
            // ignored delete_surrounding_text, and a hardware keyboard sends
            // the key with an input method active too
            ToWl::Text(s) => {
                for c in s.chars() {
                    if let Some((code, shift)) = keycode(c) {
                        self.key(code, shift, t);
                    }
                }
            }
            ToWl::Key(code) => self.key(code, false, t),
            ToWl::Chord(mods, code) => {
                let Some(k) = self.seat.get_keyboard() else { return };
                use smithay::backend::input::KeyState;
                for m in &mods {
                    k.input::<(), _>(self, (m + 8).into(), KeyState::Pressed, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
                }
                self.key(code, false, t);
                for m in mods.iter().rev() {
                    k.input::<(), _>(self, (m + 8).into(), KeyState::Released, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
                }
            }
            ToWl::Size { w, h } => {
                self.size = (w, h);
                for win in &self.wins {
                    win.top.with_pending_state(|s| s.size = Some((w, h).into()));
                    win.top.send_pending_configure();
                }
            }
            ToWl::Close { id } => {
                if let Some(w) = self.wins.iter().find(|w| w.id == id) {
                    w.top.send_close();
                }
            }
            ToWl::Gpu(on) => {
                self.gpu = on;
                GPU.store(on, Ordering::Relaxed);
                self.last_layout.clear();
            }
            ToWl::Presented => {
                self.taken.store(true, Ordering::Release);
            }
            ToWl::Release(token) => {
                self.held.remove(&token);
            }
            ToWl::Show(id) => {
                self.shown = id;
                // the shell dropped its textures when it hid the window: the
                // next scene goes out even if the app changed nothing
                self.last_layout.clear();
                if let Some(w) = id.and_then(|id| self.wins.iter_mut().find(|w| w.id == id)) {
                    w.dirty = true;
                }
            }
        }
    }

    fn text_active(&self) -> bool {
        let mut any = false;
        if let Some(ti) = self.seat.user_data().get::<TextInputHandle>() {
            ti.with_active_text_input(|_, _| any = true);
        }
        any
    }

    /// text-input-v3 without an input method program: the shell's keyboard is
    /// the input method. Tell the app's text fields they have focus, and tell
    /// the shell when one of them wants text
    fn text_input_tick(&mut self) {
        let Some(ti) = self.seat.user_data().get::<TextInputHandle>().cloned() else { return };
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let mut n = 0;
        ti.with_focused_text_input(|_, _| n += 1);
        if (focus != self.ti_focus || n != self.ti_seen) && std::env::var_os("CHEIP_WL_DEBUG").is_some() {
            eprintln!("text input: focus {:?} -> {:?}, instances {} -> {n}", self.ti_focus.as_ref().map(|s| s.id()), focus.as_ref().map(|s| s.id()), self.ti_seen);
        }
        if focus != self.ti_focus || n != self.ti_seen {
            if focus != self.ti_focus {
                ti.leave();
                ti.set_focus(focus.clone());
            }
            ti.enter();
            self.ti_focus = focus;
            self.ti_seen = n;
        }
        // Menus can keep an underlying text field active. GTK also creates
        // an ungrabbed popup for the caret when a document is tapped; that
        // handle must coexist with the keyboard.
        let want = self.text_active() && !self.popups.iter().any(|(popup, id)| {
            Some(*id) == self.shown && with_states(popup.wl_surface(), |s| s.data_map.get::<GrabbingPopup>().is_some())
        });
        if want != self.kb_wanted && std::env::var_os("CHEIP_WL_DEBUG").is_some() {
            eprintln!("text input: active {want}, focused instances {n}");
        }
        if want != self.kb_wanted {
            self.kb_wanted = want;
            (self.ui)(ToUi::Keyboard(want));
        }
    }

    fn key(&mut self, code: u32, shift: bool, t: u32) {
        let Some(k) = self.seat.get_keyboard() else { return };
        use smithay::backend::input::KeyState;
        const SHIFT: u32 = 42;
        if shift {
            k.input::<(), _>(self, (SHIFT + 8).into(), KeyState::Pressed, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
        }
        k.input::<(), _>(self, (code + 8).into(), KeyState::Pressed, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
        k.input::<(), _>(self, (code + 8).into(), KeyState::Released, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
        if shift {
            k.input::<(), _>(self, (SHIFT + 8).into(), KeyState::Released, SERIAL_COUNTER.next_serial(), t, |_, _, _| FilterResult::Forward);
        }
    }
}

fn w_surface(wins: &[Win], id: u32) -> Option<WlSurface> {
    wins.iter().find(|w| w.id == id).map(|w| w.top.wl_surface().clone())
}

fn send_frames(surface: Option<&WlSurface>, time: u32) {
    let Some(surface) = surface else { return };
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| {
            for cb in states.cached_state.get::<SurfaceAttributes>().current().frame_callbacks.drain(..) {
                cb.done(time);
            }
        },
        |_, _, _| true,
    );
}

/// US layout evdev key code for a character, and whether it needs shift
pub fn keycode(c: char) -> Option<(u32, bool)> {
    const ROW1: &str = "1234567890";
    const QWERTY: &str = "qwertyuiop";
    const ASDF: &str = "asdfghjkl";
    const ZXCV: &str = "zxcvbnm";
    let lower = c.to_ascii_lowercase();
    let shift = c.is_ascii_uppercase();
    if let Some(i) = ROW1.find(c) {
        return Some((2 + i as u32, false));
    }
    if let Some(i) = QWERTY.find(lower) {
        return Some((16 + i as u32, shift));
    }
    if let Some(i) = ASDF.find(lower) {
        return Some((30 + i as u32, shift));
    }
    if let Some(i) = ZXCV.find(lower) {
        return Some((44 + i as u32, shift));
    }
    Some(match c {
        ' ' => (57, false),
        '\n' => (28, false),
        '\t' => (15, false),
        '-' => (12, false),
        '_' => (12, true),
        '=' => (13, false),
        '+' => (13, true),
        '[' => (26, false),
        '{' => (26, true),
        ']' => (27, false),
        '}' => (27, true),
        ';' => (39, false),
        ':' => (39, true),
        '\'' => (40, false),
        '"' => (40, true),
        '`' => (41, false),
        '~' => (41, true),
        '\\' => (43, false),
        '|' => (43, true),
        ',' => (51, false),
        '<' => (51, true),
        '.' => (52, false),
        '>' => (52, true),
        '/' => (53, false),
        '?' => (53, true),
        '!' => (2, true),
        '@' => (3, true),
        '#' => (4, true),
        '$' => (5, true),
        '%' => (6, true),
        '^' => (7, true),
        '&' => (8, true),
        '*' => (9, true),
        '(' => (10, true),
        ')' => (11, true),
        _ => return None,
    })
}

/// The GPU's render node, as a device number for linux-dmabuf v4
fn render_node() -> Option<libc::dev_t> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata("/dev/dri/renderD128").ok()?;
    Some(m.rdev() as libc::dev_t)
}

/// The browser (Cheip Web: python3 running cheip-web), decided when it
/// connects. Global filters run while the display is locked: asking the
/// display for the client's credentials from one (get_credentials) waited
/// on that same lock for ever. Every app (the browser, Linux apps, Android)
/// hung at its first connection, with the wheel turning (0.6.18 to 0.6.20)
fn client_is_browser(c: &Client) -> bool {
    c.get_data::<ClientState>().map(|s| s.browser).unwrap_or(false)
}

/// The process at the other end of a Wayland connection is Cheip Web
fn peer_is_browser(stream: &std::os::unix::net::UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut libc::c_void, &mut len) };
    if r != 0 || cred.pid <= 0 {
        return false;
    }
    std::fs::read(format!("/proc/{}/cmdline", cred.pid)).map(|c| String::from_utf8_lossy(&c).contains("cheip-web")).unwrap_or(false)
}

/// linux-dmabuf for the apps. Mesa's EGL on Wayland finds the GPU through
/// wl_drm or through linux-dmabuf v4 feedback (main device); we have
/// neither on v3, so GL apps fell back to software GL drawing into wl_shm.
/// The browser with "Faster scrolling (GPU)" on gets v4 with the render
/// node, so GTK and WebKit draw with the GPU into buffers the shell shows
/// without a copy. Every other app (Linux apps, Waydroid, Firefox) keeps v3
/// exactly as before: the Adreno has 64 MB of graphics memory in all, and a
/// GL app nobody tuned for that could starve the shell's own drawing.
/// CHEIP_WL_DMABUF_V4=0 turns v4 off for the browser too. Devices with
/// enough graphics memory can select `all` to let GTK use their render node.
fn dmabuf_globals(dh: &smithay::reexports::wayland_server::DisplayHandle, dmabuf: &mut DmabufState, formats: Vec<Format>) -> DmabufGlobal {
    let policy = std::env::var("CHEIP_WL_DMABUF_V4").unwrap_or_default();
    let feedback = if policy != "0" {
        render_node().and_then(|dev| smithay::wayland::dmabuf::DmabufFeedbackBuilder::new(dev, formats.clone()).build().ok())
    } else {
        None
    };
    let Some(feedback) = feedback else {
        return dmabuf.create_global::<State>(dh, formats);
    };
    if policy == "all" {
        return dmabuf.create_global_with_default_feedback::<State>(dh, &feedback);
    }
    let v4 = dmabuf.create_global_with_filter_and_default_feedback::<State, _>(dh, &feedback, |c| client_is_browser(c));
    // (the handle is only an id: the global stays as long as the display)
    let _ = dmabuf.create_global_with_filter::<State, _>(dh, formats, |c| !client_is_browser(c));
    v4
}

/// Start the compositor thread. `ui` is called on that thread with every
/// event for the shell (it should hand it over to the UI thread)
pub fn start(ui: impl Fn(ToUi) + Send + 'static) -> Option<Handle> {
    start_with_output((720, 1280), SCALE, ui)
}

pub(crate) fn start_with_output(pixels: (i32, i32), scale: i32, ui: impl Fn(ToUi) + Send + 'static) -> Option<Handle> {
    let (tx, rx) = channel::channel::<ToWl>();
    let taken = Arc::new(AtomicBool::new(true));
    let taken2 = taken.clone();
    let (stx, srx) = std::sync::mpsc::channel::<Option<String>>();
    std::thread::Builder::new()
        .name("wayland".into())
        .spawn(move || {
            let mut event_loop: EventLoop<State> = match EventLoop::try_new() {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("wayland: event loop: {e}");
                    let _ = stx.send(None);
                    return;
                }
            };
            let display: Display<State> = match Display::new() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("wayland: display: {e}");
                    let _ = stx.send(None);
                    return;
                }
            };
            let dh = display.handle();
            let mut seat_state = SeatState::new();
            let mut seat = seat_state.new_wl_seat(&dh, "cheip");
            let _ = seat.add_keyboard(XkbConfig::default(), 400, 40);
            let _ = seat.add_touch();
            let output = Output::new(
                "cheip".into(),
                PhysicalProperties { size: (62, 110).into(), subpixel: Subpixel::Unknown, make: "Cheip".into(), model: "Phone".into() },
            );
            let mode = Mode { size: pixels.into(), refresh: 60_000 };
            output.change_current_state(Some(mode), Some(Transform::Normal), Some(Scale::Integer(scale)), Some((0, 0).into()));
            output.set_preferred(mode);
            let _ = output.create_global::<State>(&dh);
            let mut dmabuf = DmabufState::new();
            let formats: Vec<Format> = [Fourcc::Argb8888, Fourcc::Xrgb8888, Fourcc::Abgr8888, Fourcc::Xbgr8888]
                .into_iter()
                .map(|code| Format { code, modifier: Modifier::Linear })
                .collect();
            let dmabuf_global = Some(dmabuf_globals(&dh, &mut dmabuf, formats));
            let mut state = State {
                dmabuf,
                _dmabuf_global: dmabuf_global,
                compositor: CompositorState::new::<State>(&dh),
                xdg: XdgShellState::new::<State>(&dh),
                // ARGB8888 and XRGB8888 are always there; the RGBA-ordered
                // ones too, so an app that draws RGBA (Android, some GL
                // software paths) hands its bytes over as they are: the CPU
                // path needs no swap for them, the GPU path takes either
                shm: ShmState::new::<State>(&dh, vec![wl_shm::Format::Abgr8888, wl_shm::Format::Xbgr8888]),
                data_device: DataDeviceState::new::<State>(&dh),
                _outputs: OutputManagerState::new_with_xdg_output::<State>(&dh),
                seat_state,
                output,
                seat,
                wins: Vec::new(),
                popups: Vec::new(),
                next_id: 0,
                shown: None,
                size: ((pixels.0 / scale).max(1), (pixels.1 / scale - 28).max(1)),
                ui: Box::new(ui),
                taken: taken2,
                start: Instant::now(),
                touch_focus: HashMap::new(),
                gpu: false,
                held: HashMap::new(),
                next_token: 0,
                _text_input: TextInputManagerState::new::<State>(&dh),
                _viewporter: ViewporterState::new::<State>(&dh),
                ti_seen: 0,
                ti_focus: None,
                kb_wanted: false,
                awaiting: None,
                last_layout: Vec::new(),
            };
            let source = match ListeningSocketSource::new_auto() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("wayland: socket: {e}");
                    let _ = stx.send(None);
                    return;
                }
            };
            let _ = stx.send(Some(source.socket_name().to_string_lossy().into_owned()));
            let lh = event_loop.handle();
            let mut dh2 = dh.clone();
            let _ = lh.insert_source(source, move |stream, _, _| {
                let browser = peer_is_browser(&stream);
                let _ = dh2.insert_client(stream, Arc::new(ClientState { browser, ..Default::default() }));
            });
            let _ = lh.insert_source(Generic::new(display, Interest::READ, smithay::reexports::calloop::Mode::Level), |_, d, state| {
                unsafe {
                    let _ = d.get_mut().dispatch_clients(state);
                }
                Ok(PostAction::Continue)
            });
            let _ = lh.insert_source(rx, |ev, _, state| {
                if let channel::Event::Msg(m) = ev {
                    state.handle(m);
                }
            });
            let mut dh3 = dh.clone();
            loop {
                // Sleep until something happens when no app is on screen: a 16 ms
                // tick forever kept the CPU awake all night with the screen off
                let tick = if state.shown.is_some() { Some(Duration::from_millis(16)) } else { None };
                if event_loop.dispatch(tick, &mut state).is_err() {
                    break;
                }
                state.text_input_tick();
                // (ToWl::Presented wakes the loop at once: the next frame goes
                // out right after the shell drew the last one, not at the next
                // 16 ms tick)
                state.compose();
                let _ = dh3.flush_clients();
            }
        })
        .ok()?;
    let socket = srx.recv().ok().flatten()?;
    Some(Handle { tx, taken, socket })
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::utils::Rectangle;

    #[test]
    fn rows_merge_sorted_and_overlapping() {
        assert_eq!(merge_rows(vec![(10, 20), (0, 5), (15, 30), (30, 31), (40, 40)]), vec![(0, 5), (10, 31)]);
        assert!(merge_rows(Vec::new()).is_empty());
    }

    #[test]
    fn damage_in_buffer_pixels() {
        let d = vec![Damage::Surface(Rectangle::new((5, 10).into(), (20, 4).into()))];
        // surface damage at scale 2 doubles
        assert_eq!(buffer_damage(&d, 2, false, false, 720, 1224), Some(vec![Rect { x: 10, y: 20, w: 40, h: 8 }]));
        // a viewport or a transform: the whole buffer
        assert_eq!(buffer_damage(&d, 2, true, false, 720, 1224), None);
        assert_eq!(buffer_damage(&d, 2, false, true, 720, 1224), None);
        // no damage given: the whole buffer
        assert_eq!(buffer_damage(&[], 1, false, false, 720, 1224), None);
        // buffer damage is clipped, the huge "everything" rectangle too
        let d = vec![Damage::Buffer(Rectangle::new((-5, 1200).into(), (i32::MAX, i32::MAX).into()))];
        assert_eq!(buffer_damage(&d, 2, true, false, 720, 1224), Some(vec![Rect { x: 0, y: 1200, w: 720, h: 24 }]));
    }

    #[test]
    fn copy_swaps_and_fills_alpha() {
        // 2x2 client buffer with a stride of 3 pixels, ARGB8888 (B G R A)
        let mut src = vec![0u8; 3 * 4 * 2];
        src[0..4].copy_from_slice(&[1, 2, 3, 4]);
        src[12 + 4..12 + 8].copy_from_slice(&[5, 6, 7, 0]);
        let mut dst = vec![9u8; 2 * 2 * 4];
        copy_rect(&src, 12, &mut dst, 2, Rect { x: 0, y: 0, w: 2, h: 2 }, true, false);
        assert_eq!(&dst[0..4], &[3, 2, 1, 4]);
        assert_eq!(&dst[12..16], &[7, 6, 5, 0]);
        // XRGB kept in BGRA order: no swap, alpha 255
        copy_rect(&src, 12, &mut dst, 2, Rect { x: 1, y: 1, w: 1, h: 1 }, false, true);
        assert_eq!(&dst[12..16], &[5, 6, 7, 255]);
        // only the rectangle is touched
        let mut dst = vec![9u8; 2 * 2 * 4];
        copy_rect(&src, 12, &mut dst, 2, Rect { x: 0, y: 0, w: 1, h: 1 }, false, false);
        assert_eq!(&dst[0..4], &[1, 2, 3, 4]);
        assert_eq!(&dst[4..16], &[9u8; 12]);
    }
}
