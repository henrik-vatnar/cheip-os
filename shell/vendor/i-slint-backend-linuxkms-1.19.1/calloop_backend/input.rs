// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore keystate Keysym RDONLY RDWR gettime usec
//! This module contains the code to receive input events from libinput

use std::cell::RefCell;
#[cfg(feature = "libseat")]
use std::collections::HashMap;
#[cfg(not(feature = "libseat"))]
use std::fs::{File, OpenOptions};
use std::os::fd::OwnedFd;
#[cfg(feature = "libseat")]
use std::os::fd::{AsFd, AsRawFd, FromRawFd, IntoRawFd, RawFd};
#[cfg(not(feature = "libseat"))]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::rc::Rc;

use i_slint_core::SharedString;
use i_slint_core::animations::Instant;
use i_slint_core::api::LogicalPosition;
use i_slint_core::lengths::logical_point_from_api;
use i_slint_core::platform::{InternalEvent, PlatformError, PointerEventButton, WindowEvent};
use i_slint_core::window::{WindowAdapter, WindowInner};
use input::LibinputInterface;
use input::event::keyboard::{KeyState, KeyboardEventTrait};
use input::event::touch::{TouchEventPosition, TouchEventSlot, TouchEventTrait};
use nix::sys::time::TimeValLike;
use nix::time::{ClockId, clock_gettime};
use xkbcommon::*;

use crate::fullscreenwindowadapter::FullscreenWindowAdapter;

#[cfg(feature = "libseat")]
struct SeatWrap {
    seat: Rc<RefCell<libseat::Seat>>,
    device_for_fd: HashMap<RawFd, libseat::Device>,
}

#[cfg(feature = "libseat")]
impl SeatWrap {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(seat: &Rc<RefCell<libseat::Seat>>) -> input::Libinput {
        let seat_name = seat.borrow_mut().name().to_string();
        let mut libinput = input::Libinput::new_with_udev(Self {
            seat: seat.clone(),
            device_for_fd: Default::default(),
        });
        libinput.udev_assign_seat(&seat_name).unwrap();
        libinput
    }
}

#[cfg(feature = "libseat")]
impl LibinputInterface for SeatWrap {
    fn open_restricted(&mut self, path: &Path, flags: i32) -> Result<OwnedFd, i32> {
        self.seat
            .borrow_mut()
            .open_device(&path)
            .map(|device| {
                let flags = nix::fcntl::OFlag::from_bits_retain(flags);
                let fd = device.as_fd();
                nix::fcntl::fcntl(fd, nix::fcntl::FcntlArg::F_SETFL(flags))
                    .map_err(|e| format!("Error applying libinput provided open fd flags: {e}"))
                    .unwrap();

                let raw_fd = fd.as_raw_fd();
                self.device_for_fd.insert(raw_fd, device);
                // Safety: API requires us to own it, but in close_restricted() we'll take it back.
                unsafe { OwnedFd::from_raw_fd(raw_fd) }
            })
            .map_err(|e| e.0)
    }
    fn close_restricted(&mut self, fd: OwnedFd) {
        // Transfer ownership back to libseat
        let fd = fd.into_raw_fd();
        if let Some(device_id) = self.device_for_fd.remove(&fd) {
            let _ = self.seat.borrow_mut().close_device(device_id);
        }
    }
}

#[cfg(not(feature = "libseat"))]
struct DirectDeviceAccess {}

#[cfg(not(feature = "libseat"))]
impl DirectDeviceAccess {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> input::Libinput {
        let mut libinput = input::Libinput::new_with_udev(Self {});
        libinput.udev_assign_seat("seat0").unwrap();
        libinput
    }
}

#[cfg(not(feature = "libseat"))]
impl LibinputInterface for DirectDeviceAccess {
    fn open_restricted(&mut self, path: &Path, flags_raw: i32) -> Result<OwnedFd, i32> {
        let flags = nix::fcntl::OFlag::from_bits_retain(flags_raw);
        OpenOptions::new()
            .custom_flags(flags_raw)
            .read(
                flags.contains(nix::fcntl::OFlag::O_RDONLY)
                    | flags.contains(nix::fcntl::OFlag::O_RDWR),
            )
            .write(
                flags.contains(nix::fcntl::OFlag::O_WRONLY)
                    | flags.contains(nix::fcntl::OFlag::O_RDWR),
            )
            .open(path)
            .map(|file| file.into())
            .map_err(|err| err.raw_os_error().unwrap())
    }
    fn close_restricted(&mut self, fd: OwnedFd) {
        drop(File::from(fd));
    }
}

pub struct LibInputHandler<'a> {
    libinput: input::Libinput,
    token: Option<calloop::Token>,
    mouse_pos: Option<LogicalPosition>,
    /// Last known position per touch slot. We must track positions because
    /// touch-up events from libinput do not include coordinates — only the slot
    /// identifier is available, so we replay the last known position.
    /// Fixed-capacity to avoid heap allocation — touchscreens rarely report
    /// more than 5 simultaneous contacts.
    contacts: [Option<TouchContact>; 5],
    window: &'a RefCell<Option<Rc<FullscreenWindowAdapter>>>,
    keystate: Option<xkb::State>,
    libinput_event_hook: &'a Option<Box<dyn Fn(&::input::Event) -> bool>>,
    input_timestamp_offset: Option<i64>,
}

impl<'a> LibInputHandler<'a> {
    pub fn init<T>(
        window: &'a RefCell<Option<Rc<FullscreenWindowAdapter>>>,
        event_loop_handle: &calloop::LoopHandle<'a, T>,
        #[cfg(feature = "libseat")] seat: &'a Rc<RefCell<libseat::Seat>>,
        libinput_event_hook: &'a Option<Box<dyn Fn(&::input::Event) -> bool>>,
    ) -> Result<(), PlatformError> {
        #[cfg(feature = "libseat")]
        let libinput = SeatWrap::new(seat);
        #[cfg(not(feature = "libseat"))]
        let libinput = DirectDeviceAccess::new();

        let handler = Self {
            libinput,
            token: Default::default(),
            mouse_pos: None,
            contacts: Default::default(),
            window,
            keystate: Default::default(),
            libinput_event_hook,
            input_timestamp_offset: None,
        };

        event_loop_handle
            .insert_source(handler, move |_, _, _| {})
            .map_err(|e| format!("Error registering libinput event source: {e}"))?;

        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct TouchContact {
    slot: i32,
    position: LogicalPosition,
    last_sample: u64,
    interval: u64,
}

impl TouchContact {
    fn release_time(&self, reported: u64) -> u64 {
        let gap = reported.saturating_sub(self.last_sample);
        // S3708AR sometimes reports at ~20 Hz. A lift first seen on the
        // next scan happened somewhere inside that interval. Use its midpoint
        // rather than mistaking a whole scan for a stationary hold. If the
        // finger missed a scan before lifting, keep the reported hold time.
        if (32_000..=60_000).contains(&self.interval) && gap > 40_000
            && gap <= self.interval + self.interval / 4
        {
            self.last_sample + gap / 2
        } else {
            reported
        }
    }
}

fn take_contact(contacts: &mut [Option<TouchContact>], slot: i32) -> TouchContact {
    contacts.iter_mut().find(|c| c.is_some_and(|c| c.slot == slot))
        .and_then(Option::take).unwrap_or_default()
}

// Match the wheel step used by the winit backend.
const WHEEL_SCROLL_PIXELS: f64 = 60.0;
// libinput reports wheel movement in multiples of 120 per detent, the granularity that Windows'
// WHEEL_DELTA introduced and that high-resolution wheels subdivide.
const WHEEL_UNITS_PER_DETENT: f64 = 120.0;

// A scroll event carries only the axes that moved; a wheel usually has one. Reading the other
// makes libinput log a client bug for every event.
fn scroll_pixels(
    event: &impl input::event::pointer::PointerScrollEvent,
    pixels: impl Fn(input::event::pointer::Axis) -> f64,
) -> (f64, f64) {
    use input::event::pointer::Axis;
    let axis = |axis| if event.has_axis(axis) { pixels(axis) } else { 0.0 };
    (axis(Axis::Horizontal), axis(Axis::Vertical))
}

fn scroll_event(
    position: Option<LogicalPosition>,
    screen_size: i_slint_core::api::LogicalSize,
    (delta_x, delta_y): (f64, f64),
) -> Option<WindowEvent> {
    if delta_x == 0.0 && delta_y == 0.0 {
        return None;
    }
    // Use the same initial position as relative pointer motion.
    let position = position
        .unwrap_or(LogicalPosition { x: screen_size.width / 2., y: screen_size.height / 2. });
    // libinput reports positive values for down/right scrolling; Slint expects
    // content displacement, as in the winit backend's Wayland axis conversion.
    Some(WindowEvent::PointerScrolled {
        position,
        delta_x: -delta_x as f32,
        delta_y: -delta_y as f32,
    })
}

impl<'a> calloop::EventSource for LibInputHandler<'a> {
    type Event = i_slint_core::platform::WindowEvent;
    type Metadata = ();
    type Ret = ();
    type Error = std::io::Error;

    fn process_events<F>(
        &mut self,
        _readiness: calloop::Readiness,
        token: calloop::Token,
        _callback: F,
    ) -> Result<calloop::PostAction, Self::Error>
    where
        F: FnMut(Self::Event, &mut Self::Metadata) -> Self::Ret,
    {
        use input::event::pointer::PointerScrollEvent;

        if Some(token) != self.token {
            return Ok(calloop::PostAction::Continue);
        }

        self.libinput.dispatch()?;

        let Some(adapter) = self.window.borrow().clone() else {
            return Ok(calloop::PostAction::Continue);
        };
        let window = adapter.window();
        let screen_size = window.size().to_logical(window.scale_factor());
        let input_timestamp_offset = match self.input_timestamp_offset {
            Some(offset) => offset,
            None => {
                // libinput timestamps use CLOCK_MONOTONIC.
                let now_nanos = clock_gettime(ClockId::CLOCK_MONOTONIC)?.num_nanoseconds();
                let ctx = WindowInner::from_pub(window).context();
                let offset = Instant::now(ctx).as_nanos() as i64 - now_nanos;
                self.input_timestamp_offset = Some(offset);
                offset
            }
        };
        let input_timestamp = |event_micros: u64| {
            Instant::from_nanos(
                event_micros.saturating_mul(1_000).saturating_add_signed(input_timestamp_offset),
            )
        };

        for event in &mut self.libinput {
            // Cheip OS: frame pacing goes to the full rate on any input
            if matches!(event, input::Event::Touch(_) | input::Event::Pointer(_) | input::Event::Keyboard(_)) {
                crate::display::note_input();
            }
            if self.libinput_event_hook.as_ref().is_some_and(|hook| hook(&event)) {
                continue;
            };
            match event {
                input::Event::Pointer(pointer_event) => {
                    match pointer_event {
                        input::event::PointerEvent::Motion(motion_event) => {
                            let mut mouse_pos = self.mouse_pos.unwrap_or(LogicalPosition {
                                x: screen_size.width / 2.,
                                y: screen_size.height / 2.,
                            });
                            mouse_pos.x = (mouse_pos.x + motion_event.dx() as f32)
                                .clamp(0., screen_size.width);
                            mouse_pos.y = (mouse_pos.y + motion_event.dy() as f32)
                                .clamp(0., screen_size.height);
                            self.mouse_pos = Some(mouse_pos);
                            let event = WindowEvent::PointerMoved { position: mouse_pos };
                            window.dispatch_event_with_result(event).map_err(Self::Error::other)?;
                        }
                        input::event::PointerEvent::MotionAbsolute(abs_motion_event) => {
                            let mouse_pos = LogicalPosition {
                                x: abs_motion_event.absolute_x_transformed(screen_size.width as u32)
                                    as _,
                                y: abs_motion_event
                                    .absolute_y_transformed(screen_size.height as u32)
                                    as _,
                            };
                            self.mouse_pos = Some(mouse_pos);
                            let event = WindowEvent::PointerMoved { position: mouse_pos };
                            window.dispatch_event_with_result(event).map_err(Self::Error::other)?;
                        }
                        input::event::PointerEvent::Button(button_event) => {
                            // https://github.com/torvalds/linux/blob/0dd2a6fb1e34d6dcb96806bc6b111388ad324722/include/uapi/linux/input-event-codes.h#L355
                            let button = match button_event.button() {
                                0x110 => PointerEventButton::Left,
                                0x111 => PointerEventButton::Right,
                                0x112 => PointerEventButton::Middle,
                                0x116 => PointerEventButton::Back,
                                0x115 => PointerEventButton::Forward,
                                _ => PointerEventButton::Other,
                            };
                            let mouse_pos = self.mouse_pos.unwrap_or_default();
                            let event = match button_event.button_state() {
                                input::event::tablet_pad::ButtonState::Pressed => {
                                    WindowEvent::PointerPressed { position: mouse_pos, button }
                                }
                                input::event::tablet_pad::ButtonState::Released => {
                                    WindowEvent::PointerReleased { position: mouse_pos, button }
                                }
                            };
                            window.dispatch_event_with_result(event).map_err(Self::Error::other)?;
                        }
                        input::event::PointerEvent::ScrollWheel(scroll_event_source) => {
                            let delta = scroll_pixels(&scroll_event_source, |axis| {
                                scroll_event_source.scroll_value_v120(axis) / WHEEL_UNITS_PER_DETENT
                                    * WHEEL_SCROLL_PIXELS
                            });
                            if let Some(event) = scroll_event(self.mouse_pos, screen_size, delta) {
                                window
                                    .dispatch_event_with_result(event)
                                    .map_err(Self::Error::other)?;
                            }
                        }
                        input::event::PointerEvent::ScrollFinger(scroll_event_source) => {
                            let delta = scroll_pixels(&scroll_event_source, |axis| {
                                scroll_event_source.scroll_value(axis)
                            });
                            if let Some(event) = scroll_event(self.mouse_pos, screen_size, delta) {
                                window
                                    .dispatch_event_with_result(event)
                                    .map_err(Self::Error::other)?;
                            }
                        }
                        input::event::PointerEvent::ScrollContinuous(scroll_event_source) => {
                            let delta = scroll_pixels(&scroll_event_source, |axis| {
                                scroll_event_source.scroll_value(axis)
                            });
                            if let Some(event) = scroll_event(self.mouse_pos, screen_size, delta) {
                                window
                                    .dispatch_event_with_result(event)
                                    .map_err(Self::Error::other)?;
                            }
                        }
                        _ => {}
                    }
                }
                input::Event::Touch(touch_event) => match touch_event {
                    input::event::TouchEvent::Down(touch_down_event) => {
                        // Cheip OS: the touch panel stays portrait, the window turns
                        let rot = crate::display::runtime_rotation().unwrap_or_default();
                        let (pw, ph) = portrait(rot, screen_size.width, screen_size.height);
                        let (tx, ty) = rot.screen_to_window(
                            touch_down_event.x_transformed(pw as u32) as f32,
                            touch_down_event.y_transformed(ph as u32) as f32,
                            pw,
                            ph,
                        );
                        let pos = LogicalPosition::new(tx, ty);
                        let slot = touch_down_event.slot().unwrap_or(0) as i32;
                        touch_hook(0, slot, tx, ty);
                        take_contact(&mut self.contacts, slot);
                        if let Some(entry) = self.contacts.iter_mut().find(|c| c.is_none()) {
                            *entry = Some(TouchContact { slot, position: pos,
                                last_sample: touch_down_event.time_usec(), interval: 0 });
                        }
                        window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
                            id: slot,
                            position: logical_point_from_api(pos),
                            phase: i_slint_core::input::TouchPhase::Started,
                            event_time: Some(input_timestamp(touch_down_event.time_usec())),
                            history: Default::default(),
                        }));
                    }
                    input::event::TouchEvent::Up(touch_up_event) => {
                        let slot = touch_up_event.slot().unwrap_or(0) as i32;
                        let contact = take_contact(&mut self.contacts, slot);
                        let pos = contact.position;
                        let mut time = touch_up_event.time_usec();
                        if input::event::EventTrait::device(&touch_up_event).name() == "Synaptics S3708AR" {
                            time = contact.release_time(time);
                        }
                        touch_hook(2, slot, pos.x, pos.y);
                        window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
                            id: slot,
                            position: logical_point_from_api(pos),
                            phase: i_slint_core::input::TouchPhase::Ended,
                            event_time: Some(input_timestamp(time)),
                            history: Default::default(),
                        }));
                    }
                    input::event::TouchEvent::Motion(touch_motion_event) => {
                        // Cheip OS: the touch panel stays portrait, the window turns
                        let rot = crate::display::runtime_rotation().unwrap_or_default();
                        let (pw, ph) = portrait(rot, screen_size.width, screen_size.height);
                        let (tx, ty) = rot.screen_to_window(
                            touch_motion_event.x_transformed(pw as u32) as f32,
                            touch_motion_event.y_transformed(ph as u32) as f32,
                            pw,
                            ph,
                        );
                        let pos = LogicalPosition::new(tx, ty);
                        let slot = touch_motion_event.slot().unwrap_or(0) as i32;
                        touch_hook(1, slot, tx, ty);
                        if let Some(contact) = self.contacts.iter_mut().flatten().find(|c| c.slot == slot) {
                            contact.position = pos;
                            let time = touch_motion_event.time_usec();
                            contact.interval = time.saturating_sub(contact.last_sample);
                            contact.last_sample = time;
                        }
                        window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
                            id: slot,
                            position: logical_point_from_api(pos),
                            phase: i_slint_core::input::TouchPhase::Moved,
                            event_time: Some(input_timestamp(touch_motion_event.time_usec())),
                            history: Default::default(),
                        }));
                    }
                    input::event::TouchEvent::Cancel(touch_cancel_event) => {
                        let slot = touch_cancel_event.slot().unwrap_or(0) as i32;
                        let pos = take_contact(&mut self.contacts, slot).position;
                        touch_hook(2, slot, pos.x, pos.y);
                        window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
                            id: slot,
                            position: logical_point_from_api(pos),
                            phase: i_slint_core::input::TouchPhase::Cancelled,
                            event_time: Some(input_timestamp(touch_cancel_event.time_usec())),
                            history: Default::default(),
                        }));
                    }
                    _ => {}
                },
                input::Event::Keyboard(input::event::KeyboardEvent::Key(key_event)) => {
                    // On Linux key codes have a fixed offset of 8: https://docs.rs/xkbcommon/0.6.0/xkbcommon/xkb/struct.Keycode.html
                    let key_code = xkb::Keycode::new(key_event.key() + 8);
                    let state = key_event.key_state();

                    let xkb_key_state = self.keystate.get_or_insert_with(|| {
                        let xkb_context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                        let keymap =
                            xkb::Keymap::new_from_names(&xkb_context, "", "", "", "", None, 0)
                                .expect("Error compiling keymap");
                        xkb::State::new(&keymap)
                    });

                    let sym = xkb_key_state.key_get_one_sym(key_code);

                    xkb_key_state.update_key(
                        key_code,
                        match state {
                            input::event::tablet_pad::KeyState::Pressed => xkb::KeyDirection::Down,
                            input::event::tablet_pad::KeyState::Released => xkb::KeyDirection::Up,
                        },
                    );

                    let control = xkb_key_state
                        .mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE);
                    let alt = xkb_key_state
                        .mod_name_is_active(xkb::MOD_NAME_ALT, xkb::STATE_MODS_EFFECTIVE);

                    if state == KeyState::Pressed {
                        //eprintln!(
                        //"key {} state {:#?} sym {:x} control {control} alt {alt}",
                        //key_code, state, sym
                        //);

                        if (sym == xkb::Keysym::Delete || sym == xkb::Keysym::BackSpace)
                            && alt
                            && control
                        {
                            i_slint_core::api::quit_event_loop()
                                .expect("Unable to quit event loop multiple times");
                        } else if (xkb::Keysym::XF86_Switch_VT_1..=xkb::Keysym::XF86_Switch_VT_12)
                            .contains(&sym)
                        {
                            // let target_vt = (sym - xkb::KEY_XF86Switch_VT_1 + 1) as i32;
                            // TODO: eprintln!("switch vt {target_vt}");
                        }
                    }

                    if let Some(text) = map_key_sym(sym) {
                        let event = match state {
                            KeyState::Pressed => WindowEvent::KeyPressed { text },
                            KeyState::Released => WindowEvent::KeyReleased { text },
                        };
                        window.dispatch_event_with_result(event).map_err(Self::Error::other)?;
                    }
                }
                _ => {}
            }
            //println!("Got event: {:?}", event);
        }

        Ok(calloop::PostAction::Continue)
    }

    fn register(
        &mut self,
        poll: &mut calloop::Poll,
        token_factory: &mut calloop::TokenFactory,
    ) -> calloop::Result<()> {
        self.token = Some(token_factory.token());
        unsafe {
            poll.register(
                &self.libinput,
                calloop::Interest::READ,
                calloop::Mode::Level,
                self.token.unwrap(),
            )
        }
    }

    fn reregister(
        &mut self,
        poll: &mut calloop::Poll,
        token_factory: &mut calloop::TokenFactory,
    ) -> calloop::Result<()> {
        self.token = Some(token_factory.token());
        poll.reregister(
            &self.libinput,
            calloop::Interest::READ,
            calloop::Mode::Level,
            self.token.unwrap(),
        )
    }

    fn unregister(&mut self, poll: &mut calloop::Poll) -> calloop::Result<()> {
        self.token = None;
        poll.unregister(&self.libinput)
    }
}

fn map_key_sym(sym: xkb::Keysym) -> Option<SharedString> {
    macro_rules! keysym_to_string {
        ($($char:literal # $name:ident # $($shifted:ident)? $(=> $($_muda:ident)? # $($_qt:ident)|* # $($_winit:ident $(($_pos:ident))?)|* # $($xkb:ident)|* )? ;)*) => {
            match(sym) {
                $($($(xkb::Keysym::$xkb => $char,)*)?)*
                _ => std::char::from_u32(xkbcommon::xkb::keysym_to_utf32(sym))?,
            }
        };
    }
    let char = i_slint_common::for_each_keys!(keysym_to_string);
    Some(char.into())
}

#[cfg(test)]
mod scroll_tests {
    use super::*;

    #[test]
    fn low_rate_touch_keeps_flicks_but_not_held_releases() {
        for (interval, gap) in [(45_500, 47_900), (51_200, 52_100), (43_400, 50_500)] {
            let contact = TouchContact { last_sample: 200_000, interval, ..Default::default() };
            assert!(contact.release_time(contact.last_sample + gap) - contact.last_sample < 40_000);
            assert_eq!(contact.release_time(280_000), 280_000);
        }
        let fast = TouchContact { last_sample: 200_000, interval: 8_000, ..Default::default() };
        assert_eq!(fast.release_time(248_000), 248_000);
    }

    #[test]
    fn scroll_direction_and_high_resolution_steps_match_content_displacement() {
        let screen = i_slint_core::api::LogicalSize::new(1920., 1080.);
        // A wheel detent is 120 units; the values below are what the event arms compute from it.
        let wheel = |units: f64| units / WHEEL_UNITS_PER_DETENT * WHEEL_SCROLL_PIXELS;
        for (delta, expected_x, expected_y) in [
            ((0., wheel(120.)), 0., -60.),
            ((wheel(-120.), 0.), 60., 0.),
            ((wheel(30.), wheel(-15.)), -15., 7.5),
            ((2.5, -3.25), -2.5, 3.25),
        ] {
            let Some(WindowEvent::PointerScrolled { position, delta_x, delta_y }) =
                scroll_event(None, screen, delta)
            else {
                panic!("missing scroll");
            };
            assert_eq!(position, LogicalPosition::new(960., 540.));
            assert_eq!((delta_x, delta_y), (expected_x, expected_y));
        }
        assert!(scroll_event(None, screen, (0., 0.)).is_none());
        let position = LogicalPosition::new(12., 34.);
        let Some(WindowEvent::PointerScrolled { position: actual, .. }) =
            scroll_event(Some(position), screen, (1., 1.))
        else {
            panic!("missing scroll");
        };
        assert_eq!(actual, position);
    }
}

/// The unrotated (portrait) screen size from the rotated window size
fn portrait(rot: crate::display::RenderingRotation, w: f32, h: f32) -> (f32, f32) {
    use crate::display::RenderingRotation::*;
    match rot {
        Rotate90 | Rotate270 => (h, w),
        _ => (w, h),
    }
}


/// Cheip OS: every finger, in window coordinates, before Slint sees it
/// (kind 0 down, 1 move, 2 up or cancel). Slint's TouchArea follows only the
/// first finger; the shell forwards the others to Wayland apps (pinch zoom)
static TOUCH_HOOK: std::sync::OnceLock<fn(i32, i32, f32, f32)> = std::sync::OnceLock::new();

pub fn set_touch_hook(f: fn(i32, i32, f32, f32)) {
    let _ = TOUCH_HOOK.set(f);
}

fn touch_hook(kind: i32, slot: i32, x: f32, y: f32) {
    if let Some(f) = TOUCH_HOOK.get() {
        f(kind, slot, x, y);
    }
}
