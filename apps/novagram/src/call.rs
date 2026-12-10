//! Telegram calls: the keys (Diffie-Hellman over Telegram's prime), the
//! numbers Telegram wants at each step, and the call engine (cheip-calls,
//! Telegram's tgcalls) that carries the voice, run as a process of its own.
use num_bigint::BigUint;
use sha2::Digest;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

use grammers_client::tl;

/// Where the engine is: next to the shell in the system, or in the app's
/// folder while testing
pub fn engine_path() -> Option<PathBuf> {
    let mut list: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("CHEIP_CALLS") {
        list.push(p.into());
    }
    list.push("/usr/libexec/cheip-calls".into());
    list.push("/usr/bin/cheip-calls".into());
    list.push(super::tg::data_dir().join("cheip-calls"));
    list.into_iter().find(|p| p.exists())
}

pub struct Engine {
    child: Child,
    stdin: ChildStdin,
}

impl Engine {
    /// Starts the engine; every line it writes comes back through `line`.
    /// The first one says which versions of the protocol it speaks
    pub fn start(line: impl Fn(String) + Send + 'static) -> Option<Engine> {
        let path = engine_path()?;
        let mut child = Command::new(path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let stdin = child.stdin.take()?;
        let out = child.stdout.take()?;
        std::thread::spawn(move || {
            for l in std::io::BufReader::new(out).lines() {
                match l {
                    Ok(l) => line(l),
                    Err(_) => break,
                }
            }
            line("{\"ev\":\"stopped\"}".into());
        });
        Some(Engine { child, stdin })
    }

    pub fn send(&mut self, v: serde_json::Value) {
        let _ = writeln!(self.stdin, "{v}");
        let _ = self.stdin.flush();
    }

    pub fn stop(mut self) {
        self.send(serde_json::json!({ "cmd": "stop" }));
        // a moment to close the network cleanly, then gone
        let mut child = self.child;
        std::thread::spawn(move || {
            for _ in 0..30 {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// What the engine speaks: (versions newest first, highest layer)
pub fn engine_versions() -> Option<(Vec<String>, i32)> {
    let path = engine_path()?;
    let mut child = Command::new(path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let out = child.stdout.take()?;
    let mut first = String::new();
    let _ = std::io::BufReader::new(out).read_line(&mut first);
    if let Some(mut i) = child.stdin.take() {
        let _ = writeln!(i, "{{\"cmd\":\"stop\"}}");
    }
    let _ = child.kill();
    let _ = child.wait();
    let v: serde_json::Value = serde_json::from_str(first.trim()).ok()?;
    let mut list: Vec<String> = v.get("list")?.as_array()?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
    // the newest first, by number (as text "9.0.0" would come before "13.0.0")
    let num = |s: &String| s.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    list.sort_by(|a, b| num(b).cmp(&num(a)));
    let layer = v.get("max_layer").and_then(|x| x.as_i64()).unwrap_or(92) as i32;
    if list.is_empty() {
        return None;
    }
    Some((list, layer))
}

pub fn protocol(versions: &[String], max_layer: i32) -> tl::enums::PhoneCallProtocol {
    tl::types::PhoneCallProtocol { udp_p2p: true, udp_reflector: true, min_layer: 65, max_layer, library_versions: versions.to_vec() }.into()
}

pub fn random256() -> Vec<u8> {
    let mut b = vec![0u8; 256];
    let _ = getrandom::getrandom(&mut b);
    b
}

/// Telegram's group for the keys, checked enough to be safe: a 2048-bit
/// prime and a small generator
pub struct Dh {
    pub g: BigUint,
    pub p: BigUint,
}

impl Dh {
    pub fn from(g: i32, p: &[u8]) -> Option<Dh> {
        if p.len() != 256 || !(2..=7).contains(&g) || p[0] & 0x80 == 0 {
            return None;
        }
        Some(Dh { g: BigUint::from(g as u32), p: BigUint::from_bytes_be(p) })
    }

    /// The secret, mixed with Telegram's random so neither side picks it alone
    pub fn secret(&self, server_random: &[u8]) -> BigUint {
        let mut a = random256();
        for (i, x) in server_random.iter().enumerate().take(256) {
            a[i] ^= x;
        }
        BigUint::from_bytes_be(&a)
    }

    pub fn public(&self, secret: &BigUint) -> Vec<u8> {
        pad(self.g.modpow(secret, &self.p))
    }

    /// The other side's number must not be weak (1, p-1 or near the edges)
    pub fn valid(&self, other: &[u8]) -> bool {
        let x = BigUint::from_bytes_be(other);
        let one = BigUint::from(1u32);
        let edge = one.clone() << (2048 - 64);
        x > one && x < &self.p - &one && x >= edge && x <= &self.p - &edge
    }

    pub fn key(&self, other: &[u8], secret: &BigUint) -> Vec<u8> {
        pad(BigUint::from_bytes_be(other).modpow(secret, &self.p))
    }
}

fn pad(x: BigUint) -> Vec<u8> {
    let b = x.to_bytes_be();
    let mut out = vec![0u8; 256usize.saturating_sub(b.len())];
    out.extend_from_slice(&b);
    out
}

pub fn sha256(b: &[u8]) -> Vec<u8> {
    sha2::Sha256::digest(b).to_vec()
}

/// The key's short name both sides compare: the last 8 bytes of its SHA-1
pub fn fingerprint(key: &[u8]) -> i64 {
    let h = sha1::Sha1::digest(key);
    let mut b = [0u8; 8];
    b.copy_from_slice(&h[12..20]);
    i64::from_le_bytes(b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The servers Telegram gives for the call, as the engine wants them
pub fn connections(list: &[tl::enums::PhoneConnection]) -> serde_json::Value {
    let v: Vec<serde_json::Value> = list
        .iter()
        .map(|c| match c {
            tl::enums::PhoneConnection::Connection(c) => serde_json::json!({
                "kind": "reflector", "id": c.id, "ip": c.ip, "ipv6": c.ipv6, "port": c.port, "peer_tag": hex(&c.peer_tag), "tcp": c.tcp,
            }),
            tl::enums::PhoneConnection::Webrtc(c) => serde_json::json!({
                "kind": "webrtc", "id": c.id, "ip": c.ip, "ipv6": c.ipv6, "port": c.port, "turn": c.turn, "stun": c.stun, "username": c.username, "password": c.password,
            }),
        })
        .collect();
    serde_json::Value::Array(v)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for ch in b.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= ch.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn unb64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let Some(v) = B64.iter().position(|x| *x == c) else { continue };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_round_trip() {
        for n in 0..20 {
            let v: Vec<u8> = (0..n).map(|i| (i * 37 + 5) as u8).collect();
            assert_eq!(super::unb64(&super::b64(&v)), v);
        }
        assert_eq!(super::b64(b"Man"), "TWFu");
        assert_eq!(super::b64(b"Ma"), "TWE=");
    }
}
