//! Auto-rotate: the accelerometer (Kionix KX022 on the Lumia 735, through
//! IIO; a DSP's accelerometer through iio-sensor-proxy) says how the phone is
//! held, the backend turns the screen and the
//! interface turns into place with an animation.
//!
//! Apps, the home and the shade turn; the lock screen stays upright.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::controller::{remember, shared, ui_handle};
use crate::{AppWindow, Shell, Sys};
use slint::ComponentHandle;

/// Wanted rotation from the sensor, degrees (0, 90, 270)
static WANTED: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
static SCREEN_ON: AtomicBool = AtomicBool::new(true);

thread_local! {
    static NOW: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static TIMER: std::cell::RefCell<Option<slint::Timer>> = const { std::cell::RefCell::new(None) };
}

fn accel_dir() -> Option<std::path::PathBuf> {
    std::fs::read_dir("/sys/bus/iio/devices").ok()?.flatten().map(|e| e.path()).find(|p| p.join("in_accel_x_raw").exists())
}

fn read(dir: &std::path::Path, axis: &str) -> Option<f32> {
    std::fs::read_to_string(dir.join(format!("in_accel_{axis}_raw"))).ok()?.trim().parse().ok()
}

/// "a, b, c; d, e, f; g, h, i" from in_mount_matrix (identity when missing)
fn mount_matrix(dir: &std::path::Path) -> [[f32; 3]; 3] {
    let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let Ok(t) = std::fs::read_to_string(dir.join("in_mount_matrix")) else { return id };
    let v: Vec<f32> = t.split(|c| c == ',' || c == ';').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 9 {
        return id;
    }
    [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]]
}

/// How far the phone leans from level, in degrees (0 = upright or exactly
/// on its side), for the camera's level line. None with no accelerometer
/// file or when the phone lies flat
pub fn roll_deg() -> Option<f32> {
    static DIR: std::sync::OnceLock<Option<(std::path::PathBuf, [[f32; 3]; 3])>> = std::sync::OnceLock::new();
    let (dir, m) = DIR.get_or_init(|| accel_dir().map(|d| { let m = mount_matrix(&d); (d, m) })).as_ref()?;
    let (rx, ry, rz) = (read(dir, "x")?, read(dir, "y")?, read(dir, "z")?);
    let x = m[0][0] * rx + m[0][1] * ry + m[0][2] * rz;
    let y = m[1][0] * rx + m[1][1] * ry + m[1][2] * rz;
    let z = m[2][0] * rx + m[2][1] * ry + m[2][2] * rz;
    if (x * x + y * y).sqrt() < z.abs() * 0.5 {
        return None;
    }
    let roll = x.atan2(y).to_degrees();
    Some((roll + 45.0).rem_euclid(90.0) - 45.0)
}

/// How the phone is held, from one reading: None when flat or unsure
fn orientation(x: f32, y: f32, z: f32) -> Option<u32> {
    let (ax, ay) = (x.abs(), y.abs());
    // flat on the table: nothing to decide
    if ax.max(ay) < z.abs() * 0.55 {
        return None;
    }
    if ax > ay * 1.6 {
        // left and right were swapped on the Lumia 735: x > 0 is the top to the left
        return Some(if x > 0.0 { 270 } else { 90 });
    }
    if ay > ax * 1.6 {
        // upside down stays upright, like Android
        return Some(0);
    }
    None
}

/// The same answer three times in a row counts
fn settle(o: Option<u32>, last: &mut Option<u32>, same: &mut u32) {
    if o.is_some() && o == *last {
        *same += 1;
    } else {
        *same = 0;
    }
    *last = o;
    if let (Some(o), true) = (o, *same >= 2) {
        WANTED.store(o, Ordering::Relaxed);
    }
}

/// The accelerometer behind iio-sensor-proxy (a DSP's sensors): it gives the
/// orientation itself. The claim is dropped while the screen is off, so the
/// DSP stops reading
#[cfg(unix)]
fn follow_proxy() {
    use crate::sensorproxy::{rotation, Conn, Val};
    eprintln!("rotate: accelerometer through iio-sensor-proxy");
    let (mut last, mut same) = (None, 0);
    let mut conn: Option<Conn> = None;
    let mut logged = 0;
    while RUNNING.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if !SCREEN_ON.load(Ordering::Relaxed) {
            conn = None;
            continue;
        }
        if conn.is_none() {
            conn = Conn::system().and_then(|mut c| c.claim("Accelerometer").then_some(c));
            if conn.is_none() {
                std::thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }
        }
        let Some(c) = conn.as_mut() else { continue };
        let o = match c.get("AccelerometerOrientation") {
            Some(Val::Str(s)) => {
                if logged < 5 && rotation(&s) != last {
                    eprintln!("rotate: proxy says {s}");
                    logged += 1;
                }
                rotation(&s)
            }
            Some(_) => None,
            None => {
                conn = None;
                continue;
            }
        };
        settle(o, &mut last, &mut same);
    }
}

/// Sensor thread: reads 5 times a second while auto-rotate is on and the
/// screen is on
fn start_sensor() {
    // no sensor (and no threads) in the browser demo
    if cfg!(target_arch = "wasm32") {
        return;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        // the driver is a module: at boot it can show up after the shell;
        // a DSP's sensors (iio-sensor-proxy) take longer still
        let mut tries = 0;
        let dir = loop {
            if let Some(d) = accel_dir() {
                break d;
            }
            #[cfg(unix)]
            if crate::sensorproxy::Conn::system()
                .and_then(|mut c| c.get("HasAccelerometer"))
                .is_some_and(|v| matches!(v, crate::sensorproxy::Val::Bool(true)))
            {
                follow_proxy();
                return;
            }
            tries += 1;
            let limit = if crate::sensorproxy::may_come() { 120 } else { 30 };
            if tries > limit || !RUNNING.load(Ordering::SeqCst) {
                eprintln!("rotate: no accelerometer");
                RUNNING.store(false, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        };
        let m = mount_matrix(&dir);
        eprintln!("rotate: accelerometer at {}, mount {:?}", dir.display(), m);
        let (mut last, mut same) = (None, 0);
        let mut logged = 0;
        while RUNNING.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if !SCREEN_ON.load(Ordering::Relaxed) {
                continue;
            }
            let (Some(rx), Some(ry), Some(rz)) = (read(&dir, "x"), read(&dir, "y"), read(&dir, "z")) else { continue };
            // the chip sits turned on the board: the device tree's mount
            // matrix brings its axes to the phone's
            let x = m[0][0] * rx + m[0][1] * ry + m[0][2] * rz;
            let y = m[1][0] * rx + m[1][1] * ry + m[1][2] * rz;
            let z = m[2][0] * rx + m[2][1] * ry + m[2][2] * rz;
            let o = orientation(x, y, z);
            if logged < 5 && o.is_some() && o != last {
                eprintln!("rotate: x {x} y {y} z {z} -> {o:?}");
                logged += 1;
            }
            settle(o, &mut last, &mut same);
        }
    });
}

fn stop_sensor() {
    RUNNING.store(false, Ordering::SeqCst);
    WANTED.store(0, Ordering::Relaxed);
}

/// Turn the screen to `deg` with the animation
fn turn(ui: &AppWindow, deg: u32) {
    let from = NOW.with(|n| n.replace(deg));
    if from == deg {
        return;
    }
    let mut delta = deg as i32 - from as i32;
    if delta > 180 {
        delta -= 360;
    }
    if delta < -180 {
        delta += 360;
    }
    #[cfg(feature = "device")]
    i_slint_backend_linuxkms::set_runtime_rotation(deg);
    let sh = ui.global::<Shell>();
    sh.set_landscape(deg == 90 || deg == 270);
    // the new layout starts turned back to where the old one was, smaller
    // so it fits, then turns into place
    let anim = !ui.global::<crate::Theme>().get_lite();
    if anim {
        // while it turns the interface is drawn once into a layer and only
        // that picture is turned: smooth on a slow GPU
        sh.set_rotating(true);
        sh.set_rot_snap(true);
        sh.set_rot_from(-delta as f32);
        sh.set_rot_scale(if delta.abs() == 90 { 360.0 / 640.0 } else { 1.0 });
        let w = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(24), move || {
            if let Some(ui) = w.upgrade() {
                let sh = ui.global::<Shell>();
                sh.set_rot_snap(false);
                sh.set_rot_from(0.0);
                sh.set_rot_scale(1.0);
            }
        });
        let w = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(420), move || {
            if let Some(ui) = w.upgrade() {
                ui.global::<Shell>().set_rotating(false);
            }
        });
    }
    ui.window().request_redraw();
    eprintln!("rotate: screen at {deg}°");
}

/// Everything turns with auto-rotate on: apps, home, shade and the lock
/// screen (tablets live on their side). Detox stays upright
fn allowed(ui: &AppWindow) -> bool {
    let sh = ui.global::<Shell>();
    !sh.get_screen_off() && !ui.global::<crate::DetoxG>().get_active()
        && matches!(sh.get_screen(), crate::ScreenId::Home | crate::ScreenId::Lock | crate::ScreenId::Switcher)
}

/// Turned by hand (the viewers' rotate button): wins over the sensor until
/// the app closes. u32::MAX = not set
static MANUAL: AtomicU32 = AtomicU32::new(u32::MAX);

/// Called often on the UI thread: follow the sensor when allowed
fn tick() {
    let Some(ui) = ui_handle() else { return };
    let on = ui.global::<Sys>().get_auto_rotate();
    SCREEN_ON.store(!ui.global::<Shell>().get_screen_off(), Ordering::Relaxed);
    let ok = allowed(&ui);
    let manual = MANUAL.load(Ordering::Relaxed);
    if manual != u32::MAX && !ok {
        // the app closed: upright again, the hand turn is over
        MANUAL.store(u32::MAX, Ordering::Relaxed);
        if !on {
            TIMER.with(|t| *t.borrow_mut() = None);
        }
    }
    let want = if !ok { 0 } else if manual != u32::MAX { manual } else if on { WANTED.load(Ordering::Relaxed) } else { 0 };
    turn(&ui, want);
}

/// Degrees the interface is turned now (0, 90, 270)
pub fn current() -> u32 {
    NOW.with(|n| n.get())
}

/// The rotate button: portrait to landscape and back, whatever the sensor says
pub fn rotate_by_hand(ui: &AppWindow) {
    let now = NOW.with(|n| n.get());
    let next = if now == 0 { 90 } else { 0 };
    MANUAL.store(next, Ordering::Relaxed);
    turn(ui, next);
    // the tick that ends it when the app closes, also with auto-rotate off
    TIMER.with(|t| {
        let mut t = t.borrow_mut();
        if t.is_none() {
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(150), tick);
            *t = Some(timer);
        }
    });
}

/// Switch auto-rotate on or off (quick settings tile, Display settings)
pub fn set(ui: &AppWindow, on: bool) {
    ui.global::<Sys>().set_auto_rotate(on);
    remember("autorotate", if on { "1" } else { "0" }.into());
    apply(ui, on);
    if let Some(st) = shared() {
        if let Ok(s) = st.try_borrow() {
            crate::controller::push_toggles(ui, &s);
        }
    }
}

/// At start and on change: the sensor runs only while auto-rotate is on
pub fn apply(ui: &AppWindow, on: bool) {
    if on {
        start_sensor();
    } else {
        stop_sensor();
    }
    TIMER.with(|t| {
        let mut t = t.borrow_mut();
        if on {
            let timer = slint::Timer::default();
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(150), tick);
            *t = Some(timer);
        } else {
            *t = None;
        }
    });
    if !on {
        turn(ui, 0);
    }
}
