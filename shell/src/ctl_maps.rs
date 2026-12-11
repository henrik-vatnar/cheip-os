//! Maps inside the shell: the app whose files live in apps/maps (drawing
//! the map, places, the way, the guidance). Here only what ties it to the
//! system: the position from the modem, the voice, the language, the
//! network switch of Settings > Apps.
#[path = "../../apps/maps/src/mvt.rs"]
mod mvt;
#[path = "../../apps/maps/src/nav3d.rs"]
mod nav3d;
#[path = "../../apps/maps/src/net.rs"]
mod net;
#[path = "../../apps/maps/src/render.rs"]
mod render;
#[path = "../../apps/maps/src/tiles.rs"]
mod tiles;
#[path = "../../apps/maps/src/ui.rs"]
mod ui;

pub type Win = crate::AppWindow;

/// The guidance said out loud, one sentence at a time (espeak-ng, in the
/// phone's language); a new sentence cuts the old one short
fn speak(text: &str) {
    static LAST: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);
    let voice = match crate::i18n::current().as_str() {
        "it" => "it",
        "de" => "de",
        "fr" => "fr",
        "es" => "es",
        _ => "en",
    };
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut c) = g.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    for prog in ["espeak-ng", "espeak"] {
        if let Ok(c) = std::process::Command::new(prog).args(["-v", voice, "-s", "165", "--", text]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() {
            *g = Some(c);
            return;
        }
    }
}

/// Where the phone is: the GPS of the modem when it has a fix; otherwise
/// the Wi-Fi networks around, looked up in BeaconDB (the open successor of
/// Mozilla's location service), good to a few tens of metres in towns.
/// Indoors and without a SIM this is often the only answer
fn location() -> Option<(f64, f64)> {
    if let Some(p) = crate::modem::location().filter(|(a, b)| *a != 0.0 || *b != 0.0) {
        return Some(p);
    }
    static LAST: std::sync::Mutex<Option<(std::time::Instant, (f64, f64))>> = std::sync::Mutex::new(None);
    if let Some((t, p)) = *LAST.lock().unwrap_or_else(|e| e.into_inner()) {
        if t.elapsed().as_secs() < 30 {
            return Some(p);
        }
    }
    let p = wifi_location()?;
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), p));
    Some(p)
}

fn wifi_location() -> Option<(f64, f64)> {
    let out = std::process::Command::new("nmcli").args(["-t", "-f", "BSSID,SIGNAL", "device", "wifi", "list"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut aps = Vec::new();
    for line in text.lines() {
        // the BSSID has its colons escaped: AA\:BB\:...:SIGNAL
        let clean = line.replace("\\:", "-");
        let mut it = clean.rsplitn(2, ':');
        let (Some(sig), Some(mac)) = (it.next(), it.next()) else { continue };
        let Ok(sig) = sig.trim().parse::<i32>() else { continue };
        let mac = mac.replace('-', ":").to_lowercase();
        if mac.len() == 17 {
            aps.push(serde_json::json!({ "macAddress": mac, "signalStrength": sig / 2 - 100 }));
        }
    }
    // never the internet address: it put the phone in another town (10/12)
    if aps.len() < 2 {
        return None;
    }
    let body = serde_json::json!({ "wifiAccessPoints": aps, "considerIp": false, "fallbacks": { "ipf": false, "lacf": false } });
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(12)).user_agent("CheipOS-Maps/1.0 (+https://cheipstudio.org/cheip-os)").build();
    let v: serde_json::Value = agent.post("https://api.beacondb.net/v1/geolocate").send_json(body).ok()?.into_json().ok()?;
    let lat = v["location"]["lat"].as_f64()?;
    let lon = v["location"]["lng"].as_f64()?;
    // only an answer good to a few streets is a position
    if v["accuracy"].as_f64().unwrap_or(f64::MAX) > 800.0 {
        return None;
    }
    Some((lat, lon))
}

fn gps_on() -> bool {
    crate::controller::shared().and_then(|st| st.try_borrow().ok().map(|s| s.toggle_on("gps"))).unwrap_or(false)
}

pub fn wire(ui: &Win) {
    let _ = ui::HOST.set(ui::Host {
        location,
        awake: || !crate::ctl_wl::standby(),
        gps_on,
        gps_enable: |ui| {
            if !gps_on() {
                slint::ComponentHandle::global::<crate::Sys>(ui).invoke_toggle("gps".into());
            }
        },
        speak,
        lang: crate::i18n::current,
        tr: crate::i18n::tr,
        net_ok: || crate::perms::allowed("maps", "net"),
        pref: |k| crate::controller::shared().and_then(|st| st.try_borrow().ok().and_then(|s| s.store.data.prefs.get(k).cloned())),
        settings: |ui| slint::ComponentHandle::global::<crate::Shell>(ui).invoke_app_info("maps".into()),
        share: |ui, title, text| crate::ctl_share::share(ui, title, text),
    });
    ui::wire(ui);
}

/// The settings changed (Settings > Apps > Maps): the app follows them
pub fn reapply(ui: &Win) {
    ui::apply_prefs(ui);
}

/// The map kept on the phone, in MB
pub fn cache_mb() -> u64 {
    fn size(d: &std::path::Path) -> u64 {
        std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| if e.path().is_dir() { size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum()).unwrap_or(0)
    }
    size(&net::cache_dir()) / 1024 / 1024
}

/// Uninstalled: the map tiles kept on the phone go too
pub fn forget() {
    let _ = std::fs::remove_dir_all(net::cache_dir());
}

/// Screenshots: "" the map, "search", "route", "nav"
pub fn preview(ui: &Win, mode: &str) {
    ui::demo(ui, mode);
}
