// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore gbmdisplay gbmdmabufdisplay swdisplay
use i_slint_core::api::PhysicalSize;

#[allow(unused)]
pub trait Presenter {
    // Present updated front-buffer to the screen
    fn present(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

#[cfg(any(feature = "renderer-skia-opengl", feature = "renderer-femtovg"))]
pub mod gbmdisplay;
#[cfg(all(feature = "renderer-femtovg", feature = "renderer-software"))]
pub mod mdpdisplay;
#[cfg(gbm_dmabuf)]
pub mod gbmdmabufdisplay;
#[cfg(gbm_dmabuf)]
pub mod scanout_barriers;
#[cfg(any(enable_skia, feature = "renderer-software"))]
pub mod swdisplay;

/// A gbm buffer as a framebuffer without a modifier, for a display that takes none.
#[cfg(any(feature = "renderer-skia-opengl", feature = "renderer-femtovg", gbm_dmabuf))]
struct ImplicitLayout<'a, T: 'static>(&'a gbm::BufferObject<T>);

#[cfg(any(feature = "renderer-skia-opengl", feature = "renderer-femtovg", gbm_dmabuf))]
impl<T: 'static> drm::buffer::PlanarBuffer for ImplicitLayout<'_, T> {
    fn size(&self) -> (u32, u32) {
        drm::buffer::PlanarBuffer::size(self.0)
    }
    fn format(&self) -> drm::buffer::DrmFourcc {
        drm::buffer::PlanarBuffer::format(self.0)
    }
    fn modifier(&self) -> Option<drm::buffer::DrmModifier> {
        None
    }
    fn pitches(&self) -> [u32; 4] {
        drm::buffer::PlanarBuffer::pitches(self.0)
    }
    fn handles(&self) -> [Option<drm::buffer::Handle>; 4] {
        drm::buffer::PlanarBuffer::handles(self.0)
    }
    fn offsets(&self) -> [u32; 4] {
        drm::buffer::PlanarBuffer::offsets(self.0)
    }
}

/// Adds `bo` as a framebuffer, with the modifier that gbm reported for it if the display takes modifiers,
/// see [`crate::drmoutput::DrmOutput::takes_modifiers`], and in its implicit layout otherwise.
#[cfg(any(feature = "renderer-skia-opengl", feature = "renderer-femtovg", gbm_dmabuf))]
fn add_framebuffer<T: 'static>(
    device: &crate::drmoutput::SharedFd,
    bo: &gbm::BufferObject<T>,
    takes_modifiers: bool,
) -> std::io::Result<drm::control::framebuffer::Handle> {
    use drm::control::Device;
    if takes_modifiers && bo.modifier() != gbm::Modifier::Invalid {
        device.add_planar_framebuffer(bo, drm::control::FbCmd2Flags::MODIFIERS)
    } else {
        device.add_planar_framebuffer(&ImplicitLayout(bo), drm::control::FbCmd2Flags::empty())
    }
}

/// This enum describes the way the output is supposed to be rotated to simulate
/// a screen rotation. This is implemented entirely inside the actual renderer.
#[non_exhaustive]
#[derive(Default, Copy, Clone, Eq, PartialEq, Debug)]
pub enum RenderingRotation {
    /// No rotation
    #[default]
    NoRotation,
    /// Rotate 90° to the right
    Rotate90,
    /// 180° rotation (upside-down)
    Rotate180,
    /// Rotate 90° to the left
    Rotate270,
}

impl TryFrom<&str> for RenderingRotation {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let angle: usize = value.parse().map_err(|_| {
            format!("Invalid value for rotation. Must be unsigned integral, found {value}")
        })?;
        Ok(match angle {
            0 => Self::NoRotation,
            90 => Self::Rotate90,
            180 => Self::Rotate180,
            270 => Self::Rotate270,
            _ => {
                return Err(
                    "Invalid value for rotation. Must be one of 0, 90, 180, or 270".to_string()
                );
            }
        })
    }
}

/// Cheip OS: rotation changed at runtime by the shell (auto-rotate).
/// 255 = not set, use SLINT_KMS_ROTATION
static RUNTIME_ROTATION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);

/// Set the screen rotation in degrees (0, 90, 180, 270); the window gets a
/// Resized event before the next frame
pub fn set_runtime_rotation(degrees: u32) {
    let v = match degrees % 360 {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => 0,
    };
    RUNTIME_ROTATION.store(v, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn runtime_rotation() -> Option<RenderingRotation> {
    match RUNTIME_ROTATION.load(std::sync::atomic::Ordering::Relaxed) {
        0 => Some(RenderingRotation::NoRotation),
        1 => Some(RenderingRotation::Rotate90),
        2 => Some(RenderingRotation::Rotate180),
        3 => Some(RenderingRotation::Rotate270),
        _ => None,
    }
}

impl RenderingRotation {
    /// Touch point on the unrotated screen (logical units, screen w x h) to
    /// the rotated window
    pub fn screen_to_window(&self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
        // A finger on the very edge of the glass reads 0, and w - 0 is one
        // past the last row of the window: the press landed outside and
        // nothing took it (the gesture bar of a turned phone). Kept inside
        let (tx, ty, tw, th) = match self {
            RenderingRotation::NoRotation => (x, y, w, h),
            RenderingRotation::Rotate90 => (y, w - x, h, w),
            RenderingRotation::Rotate180 => (w - x, h - y, w, h),
            RenderingRotation::Rotate270 => (h - y, x, h, w),
        };
        (tx.clamp(0.0, (tw - 0.5).max(0.0)), ty.clamp(0.0, (th - 0.5).max(0.0)))
    }

    pub fn screen_size_to_rotated_window_size(&self, screen_size: PhysicalSize) -> PhysicalSize {
        match self {
            RenderingRotation::NoRotation | RenderingRotation::Rotate180 => screen_size,
            RenderingRotation::Rotate90 | RenderingRotation::Rotate270 => {
                PhysicalSize::new(screen_size.height, screen_size.width)
            }
        }
    }

    pub fn degrees(&self) -> f32 {
        match self {
            RenderingRotation::NoRotation => 0.,
            RenderingRotation::Rotate90 => 90.,
            RenderingRotation::Rotate180 => 180.,
            RenderingRotation::Rotate270 => 270.,
        }
    }

    #[allow(unused)]
    pub fn translation_after_rotation(&self, screen_size: PhysicalSize) -> (f32, f32) {
        match self {
            RenderingRotation::NoRotation => (0., 0.),
            RenderingRotation::Rotate90 => (0., -(screen_size.width as f32)),
            RenderingRotation::Rotate180 => {
                (-(screen_size.width as f32), -(screen_size.height as f32))
            }
            RenderingRotation::Rotate270 => (-(screen_size.height as f32), 0.),
        }
    }
}

#[cfg(any(enable_skia, feature = "renderer-software"))]
pub(crate) mod noop_presenter {
    use std::sync::Arc;

    // Used when the underlying renderer/display takes care of the presentation to the display
    // and (hopefully) implements vsync.
    pub(crate) struct NoopPresenter {}

    impl NoopPresenter {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(Self {})
        }
    }

    impl crate::display::Presenter for NoopPresenter {
        fn present(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }
}

// ---- Cheip OS: frame pacing ----------------------------------------------
//
// The shell picks a frame rate (Settings > Display): a fixed cap (30, 60,
// 90, 120, never above the panel) or Dynamic (0): the panel's own rate while
// the finger is on the screen and for a moment after the last touch, 30 fps
// when the screen is idle. Frames are only skipped or deferred, never sped
// up: page flips stay aligned to the vsync as before.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Frame rate chosen by the shell: 0 = dynamic, otherwise a cap in fps
static FPS_SETTING: AtomicU32 = AtomicU32::new(60);
/// Refresh rate of the current display mode (Hz); 0 = not known yet
static PANEL_HZ: AtomicU32 = AtomicU32::new(0);
/// Last input event (touch, button, key), ms since [`EPOCH`] plus one; 0 = never
static LAST_INPUT_MS: AtomicU64 = AtomicU64::new(0);
/// The shell asked for the full rate until this time (ms since [`EPOCH`] plus one)
static HOLD_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Dynamic: the rate when nothing is touched
pub const DYNAMIC_IDLE_FPS: u32 = 30;
/// Dynamic: full rate this long after the last touch
const DYNAMIC_TOUCH_MS: u64 = 1500;
/// Dynamic: an animation that started with a touch (app open or close, a
/// flick) and keeps running keeps the full rate up to this long
const DYNAMIC_CHAIN_MS: u64 = 4000;

fn now_ms() -> u64 {
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1
}

/// Frame rate from the shell: 0 = dynamic, otherwise a cap in fps
pub fn set_frame_rate(fps: u32) {
    FPS_SETTING.store(fps, Ordering::Relaxed);
}

/// The frame rate set with [`set_frame_rate`] (0 = dynamic)
pub fn frame_rate() -> u32 {
    FPS_SETTING.load(Ordering::Relaxed)
}

/// Refresh rate of the screen in Hz (the current display mode); 60 until
/// the display is open. CHEIP_PANEL_HZ overrides it
pub fn panel_refresh_hz() -> u32 {
    static ENV: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let env = *ENV.get_or_init(|| {
        std::env::var("CHEIP_PANEL_HZ").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
    });
    if env > 0 {
        return env;
    }
    match PANEL_HZ.load(Ordering::Relaxed) {
        0 => 60,
        hz => hz,
    }
}

/// The display code reports the refresh rate of the mode it drives
#[allow(unused)]
pub(crate) fn set_panel_refresh_hz(hz: u32) {
    if hz > 0 && hz < 1000 {
        PANEL_HZ.store(hz, Ordering::Relaxed);
    }
}

/// The panel rate when no display mode tells it (the Lumia's MDP pipe,
/// a 60 Hz video mode panel)
#[allow(unused)]
pub(crate) fn default_panel_refresh_hz(hz: u32) {
    let _ = PANEL_HZ.compare_exchange(0, hz, Ordering::Relaxed, Ordering::Relaxed);
}

/// An input event arrived: Dynamic goes to the full rate, and the next
/// frame is never deferred
pub fn note_input() {
    LAST_INPUT_MS.store(now_ms(), Ordering::Relaxed);
}

/// Full rate for the next `ms` milliseconds (an app opening without a touch)
pub fn hold_full_rate(ms: u64) {
    HOLD_UNTIL_MS.fetch_max(now_ms() + ms, Ordering::Relaxed);
}

/// Per window: when the last frame was drawn and what Dynamic needs to know
#[derive(Default)]
pub(crate) struct FramePacer {
    last_frame: std::cell::Cell<Option<std::time::Instant>>,
    seen_input: std::cell::Cell<u64>,
    /// animations kept running since the last touch
    chain: std::cell::Cell<bool>,
    logged: std::cell::Cell<u64>,
    pub(crate) timer_armed: std::cell::Cell<bool>,
}

impl FramePacer {
    /// How long the next frame must wait to keep to the chosen rate; None:
    /// draw now
    pub(crate) fn defer(&self) -> Option<std::time::Duration> {
        let panel = panel_refresh_hz().max(1);
        let setting = FPS_SETTING.load(Ordering::Relaxed);
        let key = ((setting as u64) << 32) | panel as u64;
        if self.logged.replace(key) != key {
            if setting == 0 {
                eprintln!("fps: dynamic {}/{}", DYNAMIC_IDLE_FPS.min(panel), panel);
            } else {
                eprintln!("fps: fixed {} (panel {panel} Hz)", setting.min(panel));
            }
        }
        let input = LAST_INPUT_MS.load(Ordering::Relaxed);
        if input != self.seen_input.replace(input) {
            // the first frame after a touch never waits
            self.chain.set(true);
            return None;
        }
        let target = if setting == 0 {
            let now = now_ms();
            let since = if input == 0 { u64::MAX } else { now.saturating_sub(input) };
            let full = since < DYNAMIC_TOUCH_MS
                || now < HOLD_UNTIL_MS.load(Ordering::Relaxed)
                || (self.chain.get() && since < DYNAMIC_CHAIN_MS);
            if full { panel } else { DYNAMIC_IDLE_FPS }
        } else {
            setting.min(panel)
        };
        if target >= panel || target == 0 {
            return None;
        }
        let last = self.last_frame.get()?;
        // half a refresh of slack: at 30 fps on 60 Hz every second vsync,
        // never every third
        let interval = 1_000_000 / target as u64;
        let min = std::time::Duration::from_micros(interval.saturating_sub(500_000 / panel as u64));
        let elapsed = last.elapsed();
        (elapsed < min).then(|| min - elapsed)
    }

    /// A frame was drawn; `animating`: animations still run after it
    pub(crate) fn frame_drawn(&self, animating: bool) {
        self.last_frame.set(Some(std::time::Instant::now()));
        if !animating {
            self.chain.set(false);
        }
    }
}
