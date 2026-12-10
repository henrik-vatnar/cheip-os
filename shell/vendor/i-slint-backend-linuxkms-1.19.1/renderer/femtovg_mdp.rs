// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

use std::{num::NonZeroU32, rc::Rc};

use i_slint_core::platform::PlatformError;
use i_slint_core::renderer::DrawOutcome;
use i_slint_renderer_femtovg::FemtoVGRendererExt;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use glutin::{
    context::{ContextApi, ContextAttributesBuilder},
    display::GetGlDisplay,
    prelude::*,
    surface::{SurfaceAttributesBuilder, WindowSurface},
};

use crate::display::{Presenter, RenderingRotation, mdpdisplay::MdpDisplay as GbmDisplay};

pub struct FemtoVGMdpRendererAdapter {
    renderer:
        i_slint_renderer_femtovg::FemtoVGRenderer<i_slint_renderer_femtovg::opengl::OpenGLBackend>,
    gbm_display: Rc<GbmDisplay>,
    size: i_slint_core::api::PhysicalSize,
}

struct GlContextWrapper {
    glutin_context: glutin::context::PossiblyCurrentContext,
    glutin_surface: glutin::surface::Surface<glutin::surface::WindowSurface>,
    gbm_display: Rc<GbmDisplay>,
    /// eglCreateSyncKHR, glFlush, glFinish: looked up once, not three
    /// eglGetProcAddress calls per frame
    procs: std::cell::Cell<Option<(usize, usize, usize)>>,
}

thread_local! {
    /// Time spent in swap_buffers of the last frame (fence + flush + eglSwapBuffers), ms
    static SWAP_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    // parts of the swap: fence + flush, then eglSwapBuffers
    static FLUSH_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    static EGL_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// CPU time used by this thread so far, ms. Compared with the wall clock it
/// tells CPU-bound work (femtovg, Slint) from waiting inside the GL driver
fn thread_cpu_ms() -> f64 {
    // zeroed: on 32-bit musl the struct has padding fields
    let mut ts: nix::libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { nix::libc::clock_gettime(nix::libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1_000_000.0
}

impl GlContextWrapper {
    fn new(gbm_display: &Rc<GbmDisplay>) -> Result<Self, PlatformError> {
        let (width, height) = (crate::display::mdpdisplay::WIDTH, crate::display::mdpdisplay::HEIGHT);
        let width: std::num::NonZeroU32 = width.try_into().map_err(|_| {
            format!("Attempting to create window surface with an invalid width: {}", width)
        })?;
        let height: std::num::NonZeroU32 = height.try_into().map_err(|_| {
            format!("Attempting to create window surface with an invalid height: {}", height)
        })?;

        let display_handle = gbm_display.display_handle().unwrap();
        let window_handle = gbm_display.window_handle().unwrap();

        let gl_display = unsafe {
            glutin::display::Display::new(
                display_handle.as_raw(),
                glutin::display::DisplayApiPreference::Egl,
            )
            .map_err(|e| format!("Error creating EGL display: {e}"))?
        };

        let config_template = gbm_display.config_template_builder().build();

        let config = unsafe {
            gl_display
                .find_configs(config_template)
                .map_err(|e| format!("Error locating EGL configs: {e}"))?
                .filter(|config| gbm_display.filter_gl_config(config))
                .reduce(|accum, config| {
                    let transparency_check = config.supports_transparency().unwrap_or(false)
                        & !accum.supports_transparency().unwrap_or(false);

                    if transparency_check || config.num_samples() < accum.num_samples() {
                        config
                    } else {
                        accum
                    }
                })
                .ok_or("Unable to find suitable GL config")?
        };

        let gles_context_attributes = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(glutin::context::Version {
                major: 2,
                minor: 0,
            })))
            .build(Some(window_handle.as_raw()));

        let fallback_context_attributes =
            ContextAttributesBuilder::new().build(Some(window_handle.as_raw()));

        let not_current_gl_context = unsafe {
            gl_display
                .create_context(&config, &gles_context_attributes)
                .or_else(|_| gl_display.create_context(&config, &fallback_context_attributes))
                .map_err(|e| format!("Error creating EGL context: {e}"))?
        };

        let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            window_handle.as_raw(),
            width,
            height,
        );

        let surface = unsafe {
            config
                .display()
                .create_window_surface(&config, &attrs)
                .map_err(|e| format!("Error creating EGL window surface: {e}"))?
        };

        let context = not_current_gl_context.make_current(&surface)
        .map_err(|glutin_error: glutin::error::Error| -> PlatformError {
            format!("FemtoVG Renderer: Failed to make newly created OpenGL context current: {glutin_error}")
            .into()
    })?;

        Ok(Self {
            glutin_context: context,
            glutin_surface: surface,
            gbm_display: gbm_display.clone(),
            procs: std::cell::Cell::new(None),
        })
    }
}

unsafe impl i_slint_renderer_femtovg::opengl::OpenGLInterface for GlContextWrapper {
    fn ensure_current(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if !self.glutin_context.is_current() {
            self.glutin_context.make_current(&self.glutin_surface).map_err(
                |glutin_error| -> PlatformError {
                    format!("FemtoVG: Error making context current: {glutin_error}").into()
                },
            )?;
        }
        Ok(())
    }

    fn swap_buffers(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // The display pipe must not show a frame the GPU is still drawing.
        // A fence marks the end of this frame; the flip thread waits on it,
        // so this thread goes on building the next frame (no glFinish stall)
        let t_swap = std::time::Instant::now();
        let d = self.glutin_context.display();
        let (create, flush, finish) = match self.procs.get() {
            Some(p) => p,
            None => {
                let p = (
                    d.get_proc_address(c"eglCreateSyncKHR") as usize,
                    d.get_proc_address(c"glFlush") as usize,
                    d.get_proc_address(c"glFinish") as usize,
                );
                self.procs.set(Some(p));
                p
            }
        };
        if self.gbm_display.egl_sync.get().is_none() {
            use glutin::display::AsRawDisplay;
            let create = d.get_proc_address(c"eglCreateSyncKHR");
            let wait = d.get_proc_address(c"eglClientWaitSyncKHR");
            let destroy = d.get_proc_address(c"eglDestroySyncKHR");
            if let glutin::display::RawDisplay::Egl(dpy) = d.raw_display() {
                if !create.is_null() && !wait.is_null() && !destroy.is_null() {
                    self.gbm_display.egl_sync.set(Some(crate::display::mdpdisplay::EglSyncFns {
                        display: dpy as usize,
                        client_wait: wait as usize,
                        destroy: destroy as usize,
                    }));
                }
            }
        }
        // Depth and stencil are scratch: tell the tiler not to write them back
        // to memory at the end of the frame (only colour is shown)
        {
            thread_local! { static DISCARD: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) }; }
            let f = DISCARD.with(|c| {
                if c.get().is_none() {
                    let mut p = gles_sym(c"glDiscardFramebufferEXT");
                    if p == 0 { p = d.get_proc_address(c"glDiscardFramebufferEXT") as usize; }
                    c.set(Some(p));
                }
                c.get().unwrap_or(0)
            });
            if f != 0 {
                let discard: extern "C" fn(u32, i32, *const u32) = unsafe { std::mem::transmute(f) };
                // GL_DEPTH_EXT, GL_STENCIL_EXT on the default framebuffer
                let att = [0x1801u32, 0x1802u32];
                discard(0x8D40, 2, att.as_ptr());
            }
        }
        let mut fenced = false;
        if let (Some(e), false) = (self.gbm_display.egl_sync.get(), create == 0) {
            type Create = unsafe extern "C" fn(*const std::ffi::c_void, u32, *const i32) -> *const std::ffi::c_void;
            let create: Create = unsafe { std::mem::transmute(create) };
            // EGL_SYNC_FENCE_KHR
            let sync = unsafe { create(e.display as _, 0x30F9, std::ptr::null()) };
            if !sync.is_null() {
                self.gbm_display.pending_sync.set(sync as usize);
                fenced = true;
                // eglSwapBuffers submits the frame anyway (and with it the
                // fence): an extra glFlush here split every frame into two GPU
                // batches. CHEIP_GL_FLUSH=1 brings it back for comparison
                if flush != 0 && std::env::var_os("CHEIP_GL_FLUSH").is_some() {
                    let flush: extern "C" fn() = unsafe { std::mem::transmute(flush) };
                    flush();
                }
            }
        }
        if !fenced {
            if finish != 0 {
                let finish: extern "C" fn() = unsafe { std::mem::transmute(finish) };
                finish();
            }
        }
        FLUSH_MS.with(|s| s.set(t_swap.elapsed().as_secs_f64() * 1000.0));
        let t_egl = std::time::Instant::now();
        let r = self.glutin_surface.swap_buffers(&self.glutin_context).map_err(
            |glutin_error| -> PlatformError {
                format!("FemtoVG: Error swapping buffers: {glutin_error}").into()
            },
        );
        EGL_MS.with(|s| s.set(t_egl.elapsed().as_secs_f64() * 1000.0));
        SWAP_MS.with(|s| s.set(t_swap.elapsed().as_secs_f64() * 1000.0));
        r?;
        Ok(())
    }

    fn resize(
        &self,
        _width: NonZeroU32,
        _height: NonZeroU32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Ignore resize requests
        Ok(())
    }

    fn get_proc_address(&self, name: &std::ffi::CStr) -> *const std::ffi::c_void {
        self.glutin_context.display().get_proc_address(name)
    }
}

/// GL entry points from libGLESv2, looked up once (the context is current on
/// this thread from the first frame on; before that Mesa's no-op stubs answer)
fn gles_sym(name: &std::ffi::CStr) -> usize {
    use std::sync::OnceLock;
    static LIB: OnceLock<usize> = OnceLock::new();
    let lib = *LIB.get_or_init(|| unsafe {
        nix::libc::dlopen(c"libGLESv2.so.2".as_ptr(), nix::libc::RTLD_NOW | nix::libc::RTLD_GLOBAL) as usize
    });
    if lib == 0 {
        return 0;
    }
    unsafe { nix::libc::dlsym(lib as *mut _, name.as_ptr()) as usize }
}

struct ClearFns { disable: usize, mask_c: usize, mask_d: usize, mask_s: usize, cc: usize, cd: usize, cs: usize, clear: usize, bind: usize }

fn gl_full_clear() {
    thread_local! { static F: std::cell::Cell<Option<&'static ClearFns>> = const { std::cell::Cell::new(None) }; }
    let f = F.with(|c| {
        if c.get().is_none() {
            let v = ClearFns {
                disable: gles_sym(c"glDisable"), mask_c: gles_sym(c"glColorMask"), mask_d: gles_sym(c"glDepthMask"),
                mask_s: gles_sym(c"glStencilMask"), cc: gles_sym(c"glClearColor"), cd: gles_sym(c"glClearDepthf"),
                cs: gles_sym(c"glClearStencil"), clear: gles_sym(c"glClear"), bind: gles_sym(c"glBindFramebuffer"),
            };
            c.set(Some(Box::leak(Box::new(v))));
        }
        c.get().unwrap()
    });
    if f.clear == 0 || f.disable == 0 || f.bind == 0 {
        return;
    }
    unsafe {
        let disable: extern "C" fn(u32) = std::mem::transmute(f.disable);
        let bind: extern "C" fn(u32, u32) = std::mem::transmute(f.bind);
        let clear: extern "C" fn(u32) = std::mem::transmute(f.clear);
        bind(0x8D40, 0); // GL_FRAMEBUFFER, the window surface
        disable(0x0C11); // GL_SCISSOR_TEST
        if f.mask_c != 0 { let m: extern "C" fn(u8, u8, u8, u8) = std::mem::transmute(f.mask_c); m(1, 1, 1, 1); }
        if f.mask_d != 0 { let m: extern "C" fn(u8) = std::mem::transmute(f.mask_d); m(1); }
        if f.mask_s != 0 { let m: extern "C" fn(u32) = std::mem::transmute(f.mask_s); m(0xff); }
        if f.cc != 0 { let m: extern "C" fn(f32, f32, f32, f32) = std::mem::transmute(f.cc); m(0.0, 0.0, 0.0, 1.0); }
        if f.cd != 0 { let m: extern "C" fn(f32) = std::mem::transmute(f.cd); m(1.0); }
        if f.cs != 0 { let m: extern "C" fn(i32) = std::mem::transmute(f.cs); m(0); }
        // COLOR | DEPTH | STENCIL
        clear(0x4000 | 0x0100 | 0x0400);
    }
}

impl FemtoVGMdpRendererAdapter {
    /// GPU rendering straight to the MDP pipe; on any problem, the software
    /// renderer on simpledrm as before
    #[allow(clippy::new_ret_no_self)]
    pub fn new(
        device_opener: &crate::DeviceOpener,
        requested_graphics_api: Option<&i_slint_core::graphics::RequestedGraphicsAPI>,
    ) -> Result<Box<dyn crate::fullscreenwindowadapter::FullscreenRenderer>, PlatformError> {
        // The session asks for software after a GPU session crashed
        if std::env::var_os("CHEIP_FORCE_SW").is_some() {
            if let Err(e) = crate::display::mdpdisplay::restore_simpledrm() {
                eprintln!("MDP restore: {e}");
            }
            // Tell the shell it is on the CPU after all: lite mode (instant
            // transitions, small redraws) instead of GPU-sized animations
            unsafe { std::env::set_var("CHEIP_RENDERER", "software") };
            return crate::renderer::sw::SoftwareRendererAdapter::new(device_opener, requested_graphics_api);
        }
        match Self::try_new() {
            Ok(r) => {
                unsafe { std::env::set_var("CHEIP_RENDERER", "gpu") };
                Ok(r)
            }
            Err(e) => {
                eprintln!("GPU to screen not available ({e}), using the software renderer");
                unsafe { std::env::set_var("CHEIP_RENDERER", "software") };
                let _ = crate::display::mdpdisplay::restore_simpledrm();
                crate::renderer::sw::SoftwareRendererAdapter::new(device_opener, requested_graphics_api)
            }
        }
    }

    fn try_new() -> Result<Box<dyn crate::fullscreenwindowadapter::FullscreenRenderer>, PlatformError> {
        let egl_display = Rc::new(GbmDisplay::new()?);
        let size = i_slint_core::api::PhysicalSize::new(
            crate::display::mdpdisplay::WIDTH,
            crate::display::mdpdisplay::HEIGHT,
        );
        let renderer = Box::new(Self {
            renderer: i_slint_renderer_femtovg::FemtoVGRenderer::new(GlContextWrapper::new(
                &egl_display,
            )?)?,
            gbm_display: egl_display,
            size,
        });
        eprintln!("Using FemtoVG OpenGL renderer straight to the MDP pipe");
        Ok(renderer)
    }
}

impl crate::fullscreenwindowadapter::FullscreenRenderer for FemtoVGMdpRendererAdapter {
    fn as_core_renderer(&self) -> &dyn i_slint_core::renderer::Renderer {
        &self.renderer
    }

    fn render_and_present(
        &self,
        rotation: RenderingRotation,
    ) -> Result<DrawOutcome, PlatformError> {
        let t0 = std::time::Instant::now();
        let c0 = thread_cpu_ms();
        SWAP_MS.with(|s| s.set(0.0));
        // Whole-target clear of colour, depth and stencil before Slint draws.
        // femtovg only clears with the scissor on and never touches depth, so
        // on Adreno (a tiler) every frame began by reloading the old frame
        // into tile memory: GALLIUM_HUD showed one "restore" per batch
        gl_full_clear();
        let outcome = self.renderer.render_transformed(
            rotation.degrees(),
            rotation.translation_after_rotation(self.size),
            self.size,
        )?;
        let t1 = std::time::Instant::now();
        let c1 = thread_cpu_ms();
        if matches!(outcome, DrawOutcome::Success) {
            self.gbm_display.present()?;
        }
        // Frame cost on the UI thread, every 120 frames:
        //  render = render_transformed wall time (Slint tree walk + bindings,
        //           femtovg tessellation, GL submit, swap)
        //  cpu    = CPU time of this thread inside render; render - cpu is time
        //           blocked in the kernel / GL driver (GPU or BO waits)
        //  swap   = fence + glFlush + eglSwapBuffers, part of render
        //  present= queue to the flip thread
        //  gap    = wall time between frame starts (1000 / gap = real fps)
        #[derive(Clone, Copy, Default)]
        struct Acc { n: u32, r: f64, c: f64, s: f64, p: f64, worst: f64, gap: f64, fl: f64, eg: f64, gw: f64, last: Option<std::time::Instant> }
        thread_local! { static ACC: std::cell::Cell<Acc> = std::cell::Cell::new(Acc::default()); }
        let r = (t1 - t0).as_secs_f64() * 1000.0;
        let c = c1 - c0;
        let sw = SWAP_MS.with(|s| s.get());
        let p = t1.elapsed().as_secs_f64() * 1000.0;
        ACC.with(|a| {
            let mut v = a.get();
            if let Some(last) = v.last {
                let g = (t0 - last).as_secs_f64() * 1000.0;
                // Idle pauses are not frame time
                if g < 250.0 {
                    v.gap += g;
                }
            }
            v.last = Some(t0);
            v.n += 1;
            v.r += r;
            v.c += c;
            v.s += sw;
            v.p += p;
            v.fl += FLUSH_MS.with(|s| s.get());
            v.eg += EGL_MS.with(|s| s.get());
            v.gw += crate::display::mdpdisplay::GPU_WAIT_US.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1000.0;
            v.worst = v.worst.max(r + p);
            if v.n >= 120 {
                let n = v.n as f64;
                let line = format!(
                    "frames: render {:.1} ms, present {:.1} ms, worst {:.1} ms; cpu {:.1} ms, blocked {:.1} ms, swap {:.1} ms (flush {:.1}, eglswap {:.1}), gpu wait {:.1} ms, interval {:.1} ms\n",
                    v.r / n, v.p / n, v.worst, v.c / n, (v.r - v.c).max(0.0) / n, v.s / n, v.fl / n, v.eg / n, v.gw / n, v.gap / (n - 1.0)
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
