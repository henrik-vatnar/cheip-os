//! The vault: what must not be readable from the storage (the mail
//! password today) is kept encrypted, and the key that opens it is itself
//! locked with the screen lock.
//!
//! - A random 256-bit key encrypts every item (ChaCha20-Poly1305).
//! - That key is stored wrapped by a key made from the PIN or pattern
//!   (PBKDF2-HMAC-SHA256 with a random salt), so the file alone gives
//!   nothing without the code, and a right code is known by the wrap
//!   opening (no separate hash of the PIN is kept any more).
//! - It opens at the first unlock after the phone starts and stays open in
//!   the shell's memory until it restarts, as the user storage of a phone
//!   does.
//! - With no screen lock there is no secret to build on: the key is wrapped
//!   with a code made from this installation's id. That keeps the passwords
//!   out of plain text and of other apps' easy reach, nothing more, and
//!   Settings says so.
//!
//! A short PIN can be tried out in full by someone who copies the storage:
//! the slow key derivation only buys time. A longer PIN buys more.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::rand::{SecureRandom, SystemRandom};

/// Rounds of the key derivation: about a tenth of a second on a Cortex-A7
const ITERS: u32 = 20_000;

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
struct File {
    v: u32,
    salt: String,
    iters: u32,
    /// wrapped with the screen lock (false: with the installation's id)
    pin: bool,
    wrap: String,
    #[serde(default)]
    items: BTreeMap<String, String>,
}

static KEY: Mutex<Option<[u8; 32]>> = Mutex::new(None);

fn path() -> PathBuf {
    crate::store::Store::data_dir().join("vault.json")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).ok()?;
    Some(b)
}

fn kek(code: &str, salt: &[u8], iters: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    let n = std::num::NonZeroU32::new(iters.max(1)).unwrap_or(std::num::NonZeroU32::MIN);
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, n, salt, code.as_bytes(), &mut out);
    out
}

/// nonce (12 bytes) followed by the sealed bytes
fn seal(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).ok()?);
    let nonce: [u8; 12] = random()?;
    let mut buf = plain.to_vec();
    k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf).ok()?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&buf);
    Some(out)
}

fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 12 + 16 {
        return None;
    }
    let k = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).ok()?);
    let nonce: [u8; 12] = data[..12].try_into().ok()?;
    let mut buf = data[12..].to_vec();
    let n = k.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf).ok()?.len();
    buf.truncate(n);
    Some(buf)
}

/// The code used when there is no screen lock: this installation's id
fn device_code() -> String {
    let id = ["/etc/machine-id", "/var/lib/dbus/machine-id"].iter().find_map(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    format!("cheip-os-device:{}", id.trim())
}

fn load() -> Option<File> {
    serde_json::from_str(&std::fs::read_to_string(path()).ok()?).ok()
}

fn save(f: &File) -> bool {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp");
    let ok = {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut o| o.write_all(serde_json::to_string(f).unwrap_or_default().as_bytes()))
            .is_ok()
    };
    ok && std::fs::rename(tmp, p).is_ok()
}

/// A vault file wrapped with `code` around `key`
fn wrapped(key: &[u8; 32], code: &str, pin: bool, items: BTreeMap<String, String>) -> Option<File> {
    let salt: [u8; 16] = random()?;
    let w = seal(&kek(code, &salt, ITERS), key)?;
    Some(File { v: 1, salt: hex(&salt), iters: ITERS, pin, wrap: hex(&w), items })
}

fn unwrap(f: &File, code: &str) -> Option<[u8; 32]> {
    let salt = unhex(&f.salt)?;
    let k = open(&kek(code, &salt, f.iters), &unhex(&f.wrap)?)?;
    k.try_into().ok()
}

/// The vault needs the screen lock to open (false: no file yet, or no lock)
pub fn has_pin() -> bool {
    load().is_some_and(|f| f.pin)
}

pub fn unlocked() -> bool {
    KEY.lock().map(|k| k.is_some()).unwrap_or(false)
}

/// At start: a vault with no screen lock opens by itself (and is made if
/// there is none); one behind a PIN waits for the first unlock
pub fn start() {
    match load() {
        Some(f) if !f.pin => {
            if let Some(k) = unwrap(&f, &device_code()) {
                *KEY.lock().unwrap_or_else(|e| e.into_inner()) = Some(k);
            } else {
                eprintln!("vault: does not open with this installation's id (moved from another phone?)");
            }
        }
        Some(_) => {}
        None => {
            let Some(k) = random::<32>() else { return };
            if let Some(f) = wrapped(&k, &device_code(), false, BTreeMap::new()) {
                if save(&f) {
                    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = Some(k);
                }
            }
        }
    }
}

/// Is this the PIN or pattern? Opens the vault when it is
pub fn check_pin(code: &str) -> bool {
    let Some(f) = load() else { return false };
    if !f.pin {
        return false;
    }
    match unwrap(&f, code) {
        Some(k) => {
            *KEY.lock().unwrap_or_else(|e| e.into_inner()) = Some(k);
            true
        }
        None => false,
    }
}

/// A new screen lock (None: no lock any more). The vault must be open:
/// its key is wrapped again, the items stay as they are
pub fn set_pin(code: Option<&str>) -> bool {
    let Some(k) = *KEY.lock().unwrap_or_else(|e| e.into_inner()) else { return false };
    let items = load().map(|f| f.items).unwrap_or_default();
    let f = match code {
        Some(c) => wrapped(&k, c, true, items),
        None => wrapped(&k, &device_code(), false, items),
    };
    f.is_some_and(|f| save(&f))
}

/// One kept secret (None: not there, or the vault is still locked)
pub fn get(name: &str) -> Option<String> {
    let k = (*KEY.lock().unwrap_or_else(|e| e.into_inner()))?;
    let f = load()?;
    String::from_utf8(open(&k, &unhex(f.items.get(name)?)?)?).ok()
}

/// Keep a secret, or forget it (None). False when the vault is locked
pub fn set(name: &str, value: Option<&str>) -> bool {
    let Some(k) = *KEY.lock().unwrap_or_else(|e| e.into_inner()) else { return false };
    let Some(mut f) = load() else { return false };
    match value {
        Some(v) => {
            let Some(s) = seal(&k, v.as_bytes()) else { return false };
            f.items.insert(name.into(), hex(&s));
        }
        None => {
            f.items.remove(name);
        }
    }
    save(&f)
}

/// Bytes sealed with the vault's key, for files other parts keep themselves
/// (the Telegram session). None while the vault is locked
pub fn seal_bytes(plain: &[u8]) -> Option<Vec<u8>> {
    let k = (*KEY.lock().unwrap_or_else(|e| e.into_inner()))?;
    seal(&k, plain)
}

pub fn open_bytes(sealed: &[u8]) -> Option<Vec<u8>> {
    let k = (*KEY.lock().unwrap_or_else(|e| e.into_inner()))?;
    open(&k, sealed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open() {
        let k: [u8; 32] = random().unwrap();
        let s = seal(&k, b"app password").unwrap();
        assert_ne!(&s[12..], b"app password");
        assert_eq!(open(&k, &s).unwrap(), b"app password");
        let mut other = k;
        other[0] ^= 1;
        assert!(open(&other, &s).is_none());
        let mut bent = s.clone();
        let n = bent.len() - 1;
        bent[n] ^= 1;
        assert!(open(&k, &bent).is_none());
    }

    #[test]
    fn pin_wraps_the_key() {
        let k: [u8; 32] = random().unwrap();
        let f = wrapped(&k, "4821", true, BTreeMap::new()).unwrap();
        assert_eq!(unwrap(&f, "4821"), Some(k));
        assert_eq!(unwrap(&f, "4822"), None);
        // the code is nowhere in the file (a long code: four digits can turn
        // up by chance inside the random bytes written as text)
        let long = "pin-code-never-stored-48213579";
        let h = wrapped(&k, long, true, BTreeMap::new()).unwrap();
        assert!(!serde_json::to_string(&h).unwrap().contains(long));
        // a new lock: the same key under another code
        let g = wrapped(&k, "pattern-0124", true, f.items.clone()).unwrap();
        assert_eq!(unwrap(&g, "pattern-0124"), Some(k));
        assert_eq!(unwrap(&g, "4821"), None);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(unhex(&hex(&[0, 1, 254, 255])).unwrap(), vec![0, 1, 254, 255]);
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
    }
}
