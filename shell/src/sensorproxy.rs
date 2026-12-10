//! Sensors through iio-sensor-proxy (net.hadess.SensorProxy on the system
//! bus). Phones whose sensors sit behind a DSP (Qualcomm's sensor core, read
//! with libssc) have no IIO devices in sysfs: iio-sensor-proxy serves them.
//!
//! A small D-Bus client, enough for method calls: a claim (the sensor runs)
//! lasts as long as the connection that made it.

#[cfg(unix)]
mod imp {
    use std::io::{Read, Write};
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::UnixStream;
    use std::sync::Mutex;
    use std::time::Duration;

    const DEST: &str = "net.hadess.SensorProxy";
    const PATH: &str = "/net/hadess/SensorProxy";

    #[derive(Debug)]
    pub enum Val {
        Bool(bool),
        Double(f64),
        Str(String),
        Other,
    }

    pub struct Conn {
        s: UnixStream,
        serial: u32,
        /// the last call's reply did not come in time
        late: bool,
    }

    fn bus_path() -> String {
        std::env::var("DBUS_SYSTEM_BUS_ADDRESS")
            .ok()
            .and_then(|a| a.split(';').find_map(|x| x.strip_prefix("unix:path=").map(|p| p.split(',').next().unwrap_or(p).to_string())))
            .unwrap_or_else(|| "/run/dbus/system_bus_socket".into())
    }

    fn pad(b: &mut Vec<u8>, a: usize) {
        while b.len() % a != 0 {
            b.push(0);
        }
    }

    fn put_u32(b: &mut Vec<u8>, v: u32) {
        pad(b, 4);
        b.extend_from_slice(&v.to_le_bytes());
    }

    fn put_str(b: &mut Vec<u8>, s: &str) {
        put_u32(b, s.len() as u32);
        b.extend_from_slice(s.as_bytes());
        b.push(0);
    }

    fn put_sig(b: &mut Vec<u8>, s: &str) {
        b.push(s.len() as u8);
        b.extend_from_slice(s.as_bytes());
        b.push(0);
    }

    /// Reads values out of a little-endian message part; offsets count from
    /// its start, which sits on an 8-byte boundary of the message
    struct Rd<'a> {
        b: &'a [u8],
        o: usize,
    }

    impl Rd<'_> {
        fn align(&mut self, a: usize) {
            self.o = self.o.div_ceil(a) * a;
        }
        fn u8(&mut self) -> Option<u8> {
            let v = *self.b.get(self.o)?;
            self.o += 1;
            Some(v)
        }
        fn u32(&mut self) -> Option<u32> {
            self.align(4);
            let v = u32::from_le_bytes(self.b.get(self.o..self.o + 4)?.try_into().ok()?);
            self.o += 4;
            Some(v)
        }
        fn str(&mut self) -> Option<String> {
            let n = self.u32()? as usize;
            let v = String::from_utf8_lossy(self.b.get(self.o..self.o + n)?).into_owned();
            self.o += n + 1;
            Some(v)
        }
        fn sig(&mut self) -> Option<String> {
            let n = self.u8()? as usize;
            let v = String::from_utf8_lossy(self.b.get(self.o..self.o + n)?).into_owned();
            self.o += n + 1;
            Some(v)
        }
        fn f64(&mut self) -> Option<f64> {
            self.align(8);
            let v = f64::from_le_bytes(self.b.get(self.o..self.o + 8)?.try_into().ok()?);
            self.o += 8;
            Some(v)
        }
        /// One value of a basic type; None for the rest
        fn basic(&mut self, t: char) -> Option<Val> {
            Some(match t {
                'b' => Val::Bool(self.u32()? != 0),
                'd' => Val::Double(self.f64()?),
                's' | 'o' => Val::Str(self.str()?),
                'g' => Val::Str(self.sig()?),
                'u' | 'i' => Val::Double(self.u32()? as f64),
                _ => return None,
            })
        }
    }

    impl Conn {
        /// A connection to the system bus, authenticated as this process's user
        pub fn system() -> Option<Conn> {
            let mut s = UnixStream::connect(bus_path()).ok()?;
            s.set_read_timeout(Some(Duration::from_millis(1500))).ok()?;
            s.set_write_timeout(Some(Duration::from_millis(1500))).ok()?;
            let uid = std::fs::metadata("/proc/self").ok()?.uid().to_string();
            let hex: String = uid.bytes().map(|c| format!("{c:02x}")).collect();
            s.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).ok()?;
            let mut line = Vec::new();
            let mut c = [0u8; 1];
            while !line.ends_with(b"\r\n") && line.len() < 256 {
                s.read_exact(&mut c).ok()?;
                line.push(c[0]);
            }
            if !line.starts_with(b"OK ") {
                return None;
            }
            s.write_all(b"BEGIN\r\n").ok()?;
            let mut conn = Conn { s, serial: 0, late: false };
            conn.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello", &[])?;
            Some(conn)
        }

        /// A method call with string arguments: the reply's body and signature
        /// (None on an error reply or a broken connection)
        pub fn call(&mut self, dest: &str, path: &str, iface: &str, member: &str, args: &[&str]) -> Option<(Vec<u8>, String)> {
            self.serial += 1;
            self.late = false;
            let mut body = Vec::new();
            for a in args {
                put_str(&mut body, a);
            }
            let mut m = vec![b'l', 1, 0, 1];
            put_u32(&mut m, body.len() as u32);
            put_u32(&mut m, self.serial);
            put_u32(&mut m, 0); // header fields length, filled in below
            let field = |m: &mut Vec<u8>, code: u8, t: &str, v: &str| {
                pad(m, 8);
                m.push(code);
                put_sig(m, t);
                if t == "g" {
                    put_sig(m, v);
                } else {
                    put_str(m, v);
                }
            };
            field(&mut m, 1, "o", path);
            field(&mut m, 2, "s", iface);
            field(&mut m, 3, "s", member);
            field(&mut m, 6, "s", dest);
            let sig = "s".repeat(args.len());
            if !args.is_empty() {
                field(&mut m, 8, "g", &sig);
            }
            let n = (m.len() - 16) as u32;
            m[12..16].copy_from_slice(&n.to_le_bytes());
            pad(&mut m, 8);
            m.extend_from_slice(&body);
            self.s.write_all(&m).ok()?;
            // signals sent to us (NameAcquired) and replies that came too
            // late for earlier calls come first: skip them
            for _ in 0..32 {
                let mut h = [0u8; 16];
                if let Err(e) = self.s.read_exact(&mut h) {
                    self.late = matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
                    return None;
                }
                if h[0] != b'l' {
                    return None;
                }
                let blen = u32::from_le_bytes(h[4..8].try_into().ok()?) as usize;
                let flen = u32::from_le_bytes(h[12..16].try_into().ok()?) as usize;
                if blen > 1 << 20 || flen > 1 << 16 {
                    return None;
                }
                let hlen = (16 + flen).div_ceil(8) * 8;
                let mut rest = vec![0u8; hlen - 16 + blen];
                self.s.read_exact(&mut rest).ok()?;
                let mut all = h.to_vec();
                all.extend_from_slice(&rest);
                let (mut reply, mut sig) = (None, String::new());
                let mut r = Rd { b: &all[..16 + flen], o: 16 };
                while r.o < 16 + flen {
                    r.align(8);
                    let Some(code) = r.u8() else { break };
                    let Some(t) = r.sig() else { break };
                    let Some(v) = r.basic(t.chars().next().unwrap_or('?')) else { break };
                    match (code, v) {
                        (5, Val::Double(s)) => reply = Some(s as u32),
                        (8, Val::Str(s)) => sig = s,
                        _ => {}
                    }
                }
                if reply == Some(self.serial) {
                    // 2 = method return, 3 = error
                    return (h[1] == 2).then(|| (all[hlen..].to_vec(), sig));
                }
            }
            None
        }

        fn proxy(&mut self, member: &str, args: &[&str]) -> Option<(Vec<u8>, String)> {
            self.call(DEST, PATH, if member == "Get" { "org.freedesktop.DBus.Properties" } else { DEST }, member, args)
        }

        /// One property of the sensor proxy
        pub fn get(&mut self, prop: &str) -> Option<Val> {
            let (body, sig) = self.proxy("Get", &[DEST, prop])?;
            if sig != "v" {
                return None;
            }
            let mut r = Rd { b: &body, o: 0 };
            let t = r.sig()?;
            Some(r.basic(t.chars().next()?).unwrap_or(Val::Other))
        }

        /// The proxy's unique bus name: a new one means it restarted, and the
        /// claims made with the old one are gone
        pub fn owner(&mut self) -> Option<String> {
            let (body, sig) = self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner", &[DEST])?;
            if sig != "s" {
                return None;
            }
            Rd { b: &body, o: 0 }.str()
        }

        /// Start a sensor for as long as this connection lives:
        /// "Accelerometer", "Light" or "Proximity". The proxy answers once
        /// the sensor's first reading is in, which for a sensor that reports
        /// on change (light, proximity) can take until something changes: a
        /// claim with no answer yet holds all the same.
        pub fn claim(&mut self, what: &str) -> bool {
            let ok = self.proxy(&format!("Claim{what}"), &[]).is_some() || self.late;
            if !ok {
                eprintln!("sensorproxy: Claim{what} refused");
            }
            ok
        }
    }

    /// iio-sensor-proxy is installed and a DSP that may carry sensors exists:
    /// at boot the proxy can show up well after the shell
    pub fn may_come() -> bool {
        std::path::Path::new("/usr/libexec/iio-sensor-proxy").exists()
            && ["/dev/fastrpc-sdsp", "/dev/fastrpc-adsp", "/dev/fastrpc-adsp-secure"].iter().any(|d| std::path::Path::new(d).exists())
    }

    /// "HasAccelerometer", "HasAmbientLight", "HasProximity": what the proxy
    /// says, or whether it may still come when it is not running yet
    pub fn has(prop: &str) -> bool {
        match Conn::system().and_then(|mut c| c.get(prop)) {
            Some(Val::Bool(b)) => b,
            _ => may_come(),
        }
    }

    /// The connection holding the light claim, and the proxy it was made with
    static LIGHT: Mutex<Option<(Conn, String)>> = Mutex::new(None);

    /// The light level in lux, holding a claim on the light sensor between
    /// calls. None when there is no reading: the sensor reports on change,
    /// so 0 right after the claim may only mean nothing came yet
    pub fn light_lux() -> Option<f32> {
        let mut g = LIGHT.lock().ok()?;
        // a proxy that restarted forgot the claim: make it again
        if let Some((c, by)) = g.as_mut() {
            if c.owner().as_deref() != Some(by.as_str()) {
                *g = None;
            }
        }
        if g.is_none() {
            let mut c = Conn::system()?;
            let by = c.owner()?;
            if !c.claim("Light") {
                return None;
            }
            *g = Some((c, by));
        }
        match g.as_mut()?.0.get("LightLevel") {
            Some(Val::Double(v)) if v > 0.0 => Some(v as f32),
            Some(Val::Double(_)) => None,
            _ => {
                // the proxy went away: claim again next time
                *g = None;
                None
            }
        }
    }

    /// Let the light sensor rest
    pub fn light_release() {
        if let Ok(mut g) = LIGHT.lock() {
            *g = None;
        }
    }

    /// Screen rotation (0, 90, 270, clockwise like the display's) from the
    /// proxy's orientation; upside down stays upright, like Android. Right
    /// side up is the phone turned counter-clockwise: the picture turns
    /// clockwise to stay upright.
    pub fn rotation(o: &str) -> Option<u32> {
        match o {
            "normal" | "bottom-up" => Some(0),
            "right-up" => Some(90),
            "left-up" => Some(270),
            _ => None,
        }
    }
}

#[cfg(unix)]
pub use imp::*;

#[cfg(not(unix))]
mod imp {
    pub fn may_come() -> bool {
        false
    }
    pub fn has(_: &str) -> bool {
        false
    }
    pub fn light_lux() -> Option<f32> {
        None
    }
    pub fn light_release() {}
}

#[cfg(not(unix))]
pub use imp::*;
