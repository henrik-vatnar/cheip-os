//! Vector tiles (Mapbox Vector Tile, protobuf) read by hand: a tile is a list
//! of layers, a layer a list of features with tags and a geometry made of
//! move-to, line-to and close-path commands. Nothing else is needed to draw.

pub struct Layer {
    pub name: String,
    pub extent: u32,
    pub features: Vec<Feature>,
}

pub struct Feature {
    /// 1 point, 2 line, 3 polygon
    pub kind: u32,
    pub tags: Vec<(String, Value)>,
    /// the rings or lines, in tile units (0..extent)
    pub parts: Vec<Vec<(f32, f32)>>,
}

#[derive(Clone, Debug)]
pub enum Value {
    S(String),
    N(f64),
    B(bool),
}

impl Feature {
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.tags.iter().find(|(n, _)| n == k).map(|(_, v)| v)
    }
    pub fn str(&self, k: &str) -> &str {
        match self.get(k) {
            Some(Value::S(s)) => s,
            _ => "",
        }
    }
    pub fn num(&self, k: &str) -> f64 {
        match self.get(k) {
            Some(Value::N(n)) => *n,
            Some(Value::B(b)) => *b as i32 as f64,
            _ => 0.0,
        }
    }
}

struct R<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> R<'a> {
    fn done(&self) -> bool {
        self.p >= self.b.len()
    }
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        let mut s = 0;
        loop {
            let c = *self.b.get(self.p)?;
            self.p += 1;
            v |= ((c & 0x7f) as u64) << s;
            if c & 0x80 == 0 {
                return Some(v);
            }
            s += 7;
            if s > 63 {
                return None;
            }
        }
    }
    fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = self.varint()? as usize;
        let s = self.b.get(self.p..self.p + n)?;
        self.p += n;
        Some(s)
    }
    /// a field: number and wire type
    fn key(&mut self) -> Option<(u64, u64)> {
        let k = self.varint()?;
        Some((k >> 3, k & 7))
    }
    fn skip(&mut self, wt: u64) -> Option<()> {
        match wt {
            0 => {
                self.varint()?;
            }
            1 => self.p += 8,
            2 => {
                self.bytes()?;
            }
            5 => self.p += 4,
            _ => return None,
        }
        Some(())
    }
}

fn packed(b: &[u8]) -> Vec<u32> {
    let mut r = R { b, p: 0 };
    let mut v = Vec::new();
    while !r.done() {
        match r.varint() {
            Some(x) => v.push(x as u32),
            None => break,
        }
    }
    v
}

fn value(b: &[u8]) -> Value {
    let mut r = R { b, p: 0 };
    let mut out = Value::S(String::new());
    while !r.done() {
        let Some((f, wt)) = r.key() else { break };
        out = match (f, wt) {
            (1, 2) => Value::S(r.bytes().map(|s| String::from_utf8_lossy(s).to_string()).unwrap_or_default()),
            (2, 5) => {
                let v = b.get(r.p..r.p + 4).map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0.0);
                r.p += 4;
                Value::N(v as f64)
            }
            (3, 1) => {
                let v = b.get(r.p..r.p + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap_or([0; 8]))).unwrap_or(0.0);
                r.p += 8;
                Value::N(v)
            }
            (4, 0) | (5, 0) => Value::N(r.varint().unwrap_or(0) as i64 as f64),
            (6, 0) => {
                let z = r.varint().unwrap_or(0);
                Value::N(((z >> 1) as i64 ^ -((z & 1) as i64)) as f64)
            }
            (7, 0) => Value::B(r.varint().unwrap_or(0) != 0),
            (_, wt) => {
                if r.skip(wt).is_none() {
                    break;
                }
                continue;
            }
        };
    }
    out
}

fn geometry(cmds: &[u32]) -> Vec<Vec<(f32, f32)>> {
    let (mut x, mut y) = (0i32, 0i32);
    let mut parts: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut i = 0;
    let zz = |v: u32| ((v >> 1) as i32) ^ -((v & 1) as i32);
    while i < cmds.len() {
        let c = cmds[i];
        i += 1;
        let (id, n) = (c & 7, c >> 3);
        match id {
            1 | 2 => {
                for _ in 0..n {
                    let (Some(dx), Some(dy)) = (cmds.get(i), cmds.get(i + 1)) else { return parts };
                    i += 2;
                    x += zz(*dx);
                    y += zz(*dy);
                    if id == 1 {
                        parts.push(vec![(x as f32, y as f32)]);
                    } else if let Some(p) = parts.last_mut() {
                        p.push((x as f32, y as f32));
                    }
                }
            }
            7 => {
                if let Some(p) = parts.last_mut() {
                    if let Some(f) = p.first().copied() {
                        p.push(f);
                    }
                }
            }
            _ => return parts,
        }
    }
    parts
}

fn feature(b: &[u8], keys: &[String], vals: &[Value]) -> Feature {
    let mut r = R { b, p: 0 };
    let mut f = Feature { kind: 0, tags: Vec::new(), parts: Vec::new() };
    while !r.done() {
        let Some((n, wt)) = r.key() else { break };
        match (n, wt) {
            (2, 2) => {
                let t = packed(r.bytes().unwrap_or(&[]));
                for kv in t.chunks(2) {
                    if let [k, v] = kv {
                        if let (Some(k), Some(v)) = (keys.get(*k as usize), vals.get(*v as usize)) {
                            f.tags.push((k.clone(), v.clone()));
                        }
                    }
                }
            }
            (3, 0) => f.kind = r.varint().unwrap_or(0) as u32,
            (4, 2) => f.parts = geometry(&packed(r.bytes().unwrap_or(&[]))),
            (_, wt) => {
                if r.skip(wt).is_none() {
                    break;
                }
            }
        }
    }
    f
}

fn layer(b: &[u8], want: &dyn Fn(&str) -> bool) -> Option<Layer> {
    let mut r = R { b, p: 0 };
    let (mut name, mut extent) = (String::new(), 4096u32);
    let (mut keys, mut vals, mut raw) = (Vec::new(), Vec::new(), Vec::new());
    while !r.done() {
        let (n, wt) = r.key()?;
        match (n, wt) {
            (1, 2) => {
                name = String::from_utf8_lossy(r.bytes()?).to_string();
                if !want(&name) {
                    return None;
                }
            }
            (2, 2) => raw.push(r.bytes()?),
            (3, 2) => keys.push(String::from_utf8_lossy(r.bytes()?).to_string()),
            (4, 2) => vals.push(value(r.bytes()?)),
            (5, 0) => extent = r.varint()? as u32,
            (_, wt) => r.skip(wt)?,
        }
    }
    let features = raw.into_iter().map(|f| feature(f, &keys, &vals)).collect();
    Some(Layer { name, extent, features })
}

/// The layers of a tile; `want` skips the ones not drawn before reading them
pub fn read(b: &[u8], want: &dyn Fn(&str) -> bool) -> Vec<Layer> {
    let mut r = R { b, p: 0 };
    let mut out = Vec::new();
    while !r.done() {
        let Some((n, wt)) = r.key() else { break };
        if n == 3 && wt == 2 {
            if let Some(l) = r.bytes().and_then(|s| layer(s, want)) {
                out.push(l);
            }
        } else if r.skip(wt).is_none() {
            break;
        }
    }
    out
}
