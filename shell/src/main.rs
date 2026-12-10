use cheip_shell::controller;
use cheip_shell::store::Store;
use cheip_shell::AppWindow;
use slint::ComponentHandle;

fn main() -> Result<(), slint::PlatformError> {
    // Sul telefono il backend arriva da SLINT_BACKEND (linuxkms-femtovg o linuxkms-software),
    // impostato dal servizio di avvio in base alla presenza della GPU.
    // The shell's code never goes out of RAM: with Android running the phone
    // swaps hard, and a swapped-out shell answered touches after seconds
    // (02/12: 108 MB resident down to 16 MB)
    #[cfg(all(feature = "native", target_os = "linux"))]
    unsafe {
        // MCL_ONFAULT = 4: lock pages as they are used, no prefault
        if libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE | 4) != 0 {
            eprintln!("cheip-shell: mlockall failed, the shell may be swapped out");
        }
        // The key of the saved passwords lives in this process once the
        // phone is unlocked: another program of the same user must not be
        // able to read our memory (ptrace, /proc/<pid>/mem) or get a dump
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        // except Mesa's shader compiler (LLVM, 20 MB): used when shaders are
        // built at the start, then never, and it stayed locked in RAM (05/12)
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(60));
            let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
            let mut freed = 0usize;
            for l in maps.lines() {
                if !l.contains("libLLVM") {
                    continue;
                }
                let Some((a, b)) = l.split_whitespace().next().and_then(|r| r.split_once('-')) else { continue };
                let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
                if libc::munlock(a as *const libc::c_void, b - a) == 0 {
                    freed += b - a;
                }
            }
            eprintln!("cheip-shell: {} MB of LLVM unlocked", freed >> 20);
        });
    }
    cheip_shell::controller::display_size_env();
    let ui = AppWindow::new()?;
    // Which renderer really runs: SLINT_BACKEND asks, the GPU adapter answers
    // in CHEIP_RENDERER (it falls back to the CPU when the GPU path fails)
    let backend = std::env::var("SLINT_BACKEND").unwrap_or_default();
    let on_cpu = backend.contains("software") || std::env::var("CHEIP_RENDERER").map(|r| r == "software").unwrap_or(false);
    eprintln!("cheip-shell: backend {backend}, renderer {}", if on_cpu { "CPU" } else { "GPU" });
    if on_cpu {
        // Software rendering: instant transitions, flat shadows
        ui.global::<cheip_shell::Theme>().set_lite(true);
    } else if backend.contains("femtovg") || backend.contains("skia") {
        // GPU: animations stay, blurred shadows go (see Theme.flat)
        ui.global::<cheip_shell::Theme>().set_flat(true);
    }
    // The whole shell stays locked in RAM, heap included. 0.6.26 unlocked the
    // heap after the start to save memory: it went to the swap (17 MB
    // resident, 05/12) and every touch and frame waited for it to come back
    let store = Store::open(Store::data_dir());
    let _state = controller::wire(&ui, store, chrono::Local::now().naive_local(), true);
    let _timers = controller::start_timers(&ui, &_state);
    // Tasti volume e accensione dal kernel
    cheip_shell::keys::listen(|k| {
        let _ = slint::invoke_from_event_loop(move || controller::on_key(k));
    });
    #[cfg(all(feature = "native", target_os = "linux"))]
    if let Ok(value) = std::env::var("CHEIP_UI_CPU_MASK") {
        match u64::from_str_radix(value.trim_start_matches("0x"), 16) {
            Ok(mask) if mask != 0 => unsafe {
                let mut cpus: libc::cpu_set_t = std::mem::zeroed();
                for cpu in 0..u64::BITS {
                    if mask & (1u64 << cpu) != 0 {
                        libc::CPU_SET(cpu as usize, &mut cpus);
                    }
                }
                // pid 0 selects this thread. Existing renderer and input workers keep their masks.
                if libc::sched_setaffinity(0, std::mem::size_of_val(&cpus), &cpus) != 0 {
                    eprintln!("cheip-shell: UI affinity: {}", std::io::Error::last_os_error());
                }
            },
            _ => eprintln!("cheip-shell: invalid CHEIP_UI_CPU_MASK: {value}"),
        }
    }
    ui.run()
}
