// Cheip OS: Skia (Ganesh GL) straight to the MDP pipe, same path as
// femtovg_mdp but with Skia's batching, glyph atlas and path cache, which
// keep CPU per frame far lower than femtovg on the Cortex-A7.
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use std::sync::Arc;

use i_slint_core::platform::PlatformError;
use i_slint_core::renderer::DrawOutcome;
use i_slint_renderer_skia::SkiaRendererExt;
use i_slint_renderer_skia::{SkiaRenderer, SkiaSharedContext};

use crate::display::{Presenter, RenderingRotation, mdpdisplay::MdpDisplay};

pub struct SkiaMdpRendererAdapter {
    renderer: SkiaRenderer,
    display: Arc<MdpDisplay>,
    size: i_slint_core::api::PhysicalSize,
}

fn egl_sym(name: &std::ffi::CStr) -> usize {
    use std::sync::OnceLock;
    static LIB: OnceLock<usize> = OnceLock::new();
    let lib = *LIB.get_or_init(|| unsafe {
        nix::libc::dlopen(c"libEGL.so.1".as_ptr(), nix::libc::RTLD_NOW | nix::libc::RTLD_GLOBAL) as usize
    });
    if lib == 0 {
        return 0;
    }
    unsafe { nix::libc::dlsym(lib as *mut _, name.as_ptr()) as usize }
}

struct EglFns { cur_display: usize, create: usize }

fn egl_fns() -> Option<&'static EglFns> {
    use std::sync::OnceLock;
    static F: OnceLock<Option<EglFns>> = OnceLock::new();
    F.get_or_init(|| {
        let gpa = egl_sym(c"eglGetProcAddress");
        let cur_display = egl_sym(c"eglGetCurrentDisplay");
        if gpa == 0 || cur_display == 0 {
            return None;
        }
        let gpa: extern "C" fn(*const std::ffi::c_char) -> usize = unsafe { std::mem::transmute(gpa) };
        let create = gpa(c"eglCreateSyncKHR".as_ptr());
        if create == 0 {
            return None;
        }
        Some(EglFns { cur_display, create })
    })
    .as_ref()
}

/// Fence at the end of the frame, handed to the flip thread (it waits on it
/// before pointing the pipe at the buffer). Called right before eglSwapBuffers
fn fence_frame(display: &MdpDisplay) {
    let Some(f) = egl_fns() else { return };
    let cur: extern "C" fn() -> usize = unsafe { std::mem::transmute(f.cur_display) };
    let dpy = cur();
    if dpy == 0 {
        return;
    }
    if display.egl_sync.get().is_none() {
        let gpa: extern "C" fn(*const std::ffi::c_char) -> usize =
            unsafe { std::mem::transmute(egl_sym(c"eglGetProcAddress")) };
        let wait = gpa(c"eglClientWaitSyncKHR".as_ptr());
        let destroy = gpa(c"eglDestroySyncKHR".as_ptr());
        if wait == 0 || destroy == 0 {
            return;
        }
        display.egl_sync.set(Some(crate::display::mdpdisplay::EglSyncFns {
            display: dpy,
            client_wait: wait,
            destroy,
        }));
    }
    type Create = unsafe extern "C" fn(usize, u32, *const i32) -> usize;
    let create: Create = unsafe { std::mem::transmute(f.create) };
    // EGL_SYNC_FENCE_KHR
    let sync = unsafe { create(dpy, 0x30F9, std::ptr::null()) };
    if sync != 0 {
        display.pending_sync.set(sync);
    }
}

fn thread_cpu_ms() -> f64 {
    let mut ts: nix::libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { nix::libc::clock_gettime(nix::libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1_000_000.0
}

impl SkiaMdpRendererAdapter {
    /// Skia on the MDP pipe; if it can't start, FemtoVG on the MDP pipe as
    /// before (which itself falls back to software)
    #[allow(clippy::new_ret_no_self)]
    pub fn new(
        device_opener: &crate::DeviceOpener,
        requested_graphics_api: Option<&i_slint_core::graphics::RequestedGraphicsAPI>,
    ) -> Result<Box<dyn crate::fullscreenwindowadapter::FullscreenRenderer>, PlatformError> {
        if std::env::var_os("CHEIP_FORCE_SW").is_some() || std::env::var_os("CHEIP_FEMTOVG").is_some() {
            return crate::renderer::femtovg_mdp::FemtoVGMdpRendererAdapter::new(device_opener, requested_graphics_api);
        }
        match Self::try_new() {
            Ok(r) => {
                unsafe { std::env::set_var("CHEIP_RENDERER", "gpu") };
                let _ = std::fs::write(cheip_run("cheip-renderer.txt"), "skia\n");
                Ok(r)
            }
            Err(e) => {
                eprintln!("Skia on the MDP pipe not available ({e}), trying FemtoVG");
                let _ = std::fs::write(cheip_run("cheip-renderer.txt"), format!("femtovg (skia failed: {e})\n"));
                crate::renderer::femtovg_mdp::FemtoVGMdpRendererAdapter::new(device_opener, requested_graphics_api)
            }
        }
    }

    #[allow(clippy::arc_with_non_send_sync)]
    fn try_new() -> Result<Box<dyn crate::fullscreenwindowadapter::FullscreenRenderer>, PlatformError> {
        let display = Arc::new(MdpDisplay::new()?);
        let size = i_slint_core::api::PhysicalSize::new(
            crate::display::mdpdisplay::WIDTH,
            crate::display::mdpdisplay::HEIGHT,
        );
        let surface = i_slint_renderer_skia::opengl_surface::OpenGLSurface::new_with_config(
            display.clone(),
            display.clone(),
            size,
            None,
            display.config_template_builder(),
            Some(&|c| display.filter_gl_config(c)),
        )?;
        let renderer = SkiaRenderer::new_with_surface(&SkiaSharedContext::default(), Box::new(surface));
        let d = display.clone();
        renderer.set_pre_present_callback(Some(Box::new(move || fence_frame(&d))));
        eprintln!("Using Skia OpenGL renderer straight to the MDP pipe");
        Ok(Box::new(Self { renderer, display, size }))
    }
}

impl crate::fullscreenwindowadapter::FullscreenRenderer for SkiaMdpRendererAdapter {
    fn as_core_renderer(&self) -> &dyn i_slint_core::renderer::Renderer {
        &self.renderer
    }

    fn render_and_present(&self, rotation: RenderingRotation) -> Result<DrawOutcome, PlatformError> {
        let t0 = std::time::Instant::now();
        let c0 = thread_cpu_ms();
        let outcome = self.renderer.render_transformed(
            rotation.degrees(),
            rotation.translation_after_rotation(self.size),
            self.size,
        )?;
        let t1 = std::time::Instant::now();
        let c1 = thread_cpu_ms();
        if matches!(outcome, DrawOutcome::Success) {
            self.display.present()?;
        }
        // Same stats line as femtovg_mdp, in /run/cheip-frames.txt
        #[derive(Clone, Copy, Default)]
        struct Acc { n: u32, r: f64, c: f64, p: f64, worst: f64, gap: f64, gw: f64, last: Option<std::time::Instant> }
        thread_local! { static ACC: std::cell::Cell<Acc> = std::cell::Cell::new(Acc::default()); }
        let r = (t1 - t0).as_secs_f64() * 1000.0;
        let p = t1.elapsed().as_secs_f64() * 1000.0;
        ACC.with(|a| {
            let mut v = a.get();
            if let Some(last) = v.last {
                let g = (t0 - last).as_secs_f64() * 1000.0;
                if g < 250.0 {
                    v.gap += g;
                }
            }
            v.last = Some(t0);
            v.n += 1;
            v.r += r;
            v.c += c1 - c0;
            v.p += p;
            v.gw += crate::display::mdpdisplay::GPU_WAIT_US.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1000.0;
            v.worst = v.worst.max(r + p);
            if v.n >= 120 {
                let n = v.n as f64;
                let line = format!(
                    "skia frames: render {:.1} ms, present {:.1} ms, worst {:.1} ms; cpu {:.1} ms, blocked {:.1} ms, gpu wait {:.1} ms, interval {:.1} ms\n",
                    v.r / n, v.p / n, v.worst, v.c / n, (v.r - v.c).max(0.0) / n, v.gw / n, v.gap / (n - 1.0)
                );
                let _ = std::fs::write(cheip_run("cheip-frames.txt"), &line);
                v = Acc { last: v.last, ..Acc::default() };
            }
            a.set(v);
        });
        Ok(outcome)
    }

    fn size(&self) -> i_slint_core::api::PhysicalSize {
        self.size
    }
}


/// Where the frame stats go: the session's runtime folder (the shell runs as
/// a user, /run itself is root's), /tmp when there is none
pub(crate) fn cheip_run(name: &str) -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| std::path::PathBuf::from("/tmp")).join(name)
}
