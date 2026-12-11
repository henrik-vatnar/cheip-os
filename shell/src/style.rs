//! Colori dinamici Material 3 (spec 2025, quella di Material 3 Expressive)
//! calcolati con material-color-utilities a partire dallo sfondo o da un colore base.

use crate::{AppWindow, Style, Swatch, Theme};
use material_colors::color::Rgb;
use material_colors::dynamic_color::{DynamicScheme, Platform, SpecVersion};
use material_colors::hct::Hct;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::scheme::variant::{SchemeExpressive, SchemeMonochrome, SchemeNeutral, SchemeTonalSpot, SchemeVibrant};
use material_colors::score::Score;
use slint::{Color, ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;

/// Colori base offerti oltre a quelli presi dallo sfondo
pub const BASIC: [(&str, u32); 12] = [
    // the first six keep their place: saved choices are indexes
    ("Blue", 0x4285f4),
    ("Green", 0x2e9e5b),
    ("Purple", 0x8e6cef),
    ("Pink", 0xe8508a),
    ("Orange", 0xf08a24),
    ("Lime", 0xa8d930),
    ("Cheip", 0x1f8a70),
    ("Indigo", 0x5b5fd6),
    ("Red", 0xd93b3b),
    ("Amber", 0xf2b705),
    ("Teal", 0x16a5a5),
    ("Cyan", 0x22b8e0),
];

/// AMOLED (colour style 5): black everywhere, the wallpaper included, and the
/// accent is one of the Windows Phone colours, as bright as on a Lumia
pub const AMOLED: i32 = 5;
pub const LUMIA: [(&str, u32); 15] = [
    ("Lime", 0xa4c400),
    ("Green", 0x60a917),
    ("Emerald", 0x00c853),
    ("Teal", 0x00aba9),
    ("Cyan", 0x1ba1e2),
    ("Cobalt", 0x2d7cff),
    ("Violet", 0xaa00ff),
    ("Pink", 0xf472d0),
    ("Magenta", 0xd80073),
    ("Crimson", 0xe0103c),
    ("Red", 0xe51400),
    ("Orange", 0xfa6800),
    ("Amber", 0xf0a30a),
    ("Yellow", 0xe3c800),
    ("Mauve", 0x9b7fd1),
];

fn lumia(palette: i32) -> u32 {
    LUMIA[(palette.max(0) as usize) % LUMIA.len()].1
}

thread_local! {
    /// Colori estratti da ogni sfondo, calcolati una volta
    static SEEDS: RefCell<Vec<Vec<Rgb>>> = RefCell::new(Vec::new());
    /// Sfondi chiari nella parte alta (servono icone e testo scuri)
    static LIGHT: RefCell<Vec<bool>> = RefCell::new(Vec::new());
}

/// The built-in wallpapers, full size, decoded only when chosen
const WP_FILES: [&[u8]; 11] = [
    include_bytes!("../ui/wallpapers/petal.jpg"),
    include_bytes!("../ui/wallpapers/lagoon.jpg"),
    include_bytes!("../ui/wallpapers/dune.jpg"),
    include_bytes!("../ui/wallpapers/bloom.jpg"),
    include_bytes!("../ui/wallpapers/graphite.jpg"),
    include_bytes!("../ui/wallpapers/aurora.jpg"),
    include_bytes!("../ui/wallpapers/ember.jpg"),
    include_bytes!("../ui/wallpapers/ocean.jpg"),
    include_bytes!("../ui/wallpapers/moss.jpg"),
    include_bytes!("../ui/wallpapers/dusk.jpg"),
    include_bytes!("../ui/wallpapers/midnight.jpg"),
];

thread_local! {
    /// the chosen wallpaper and its blurred copy, kept while it stays chosen
    static FULL: RefCell<(i32, slint::Image)> = RefCell::new((-1, slint::Image::default()));
    static FULL_BLUR: RefCell<(i32, slint::Image)> = RefCell::new((-1, slint::Image::default()));
}

fn full_wallpaper(wp: i32) -> slint::Image {
    let wp = wp.clamp(0, WP_FILES.len() as i32 - 1);
    if let Some(img) = FULL.with(|c| (c.borrow().0 == wp).then(|| c.borrow().1.clone())) {
        return img;
    }
    let img = image::load_from_memory_with_format(WP_FILES[wp as usize], image::ImageFormat::Jpeg)
        .map(|i| {
            let i = i.to_rgba8();
            let (w, h) = i.dimensions();
            slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(i.as_raw(), w, h))
        })
        .unwrap_or_default();
    // the old one is dropped here: one full wallpaper in memory, not eleven
    FULL.with(|c| *c.borrow_mut() = (wp, img.clone()));
    img
}

/// Luminosita media della parte alta dell'immagine
fn is_light(img: &slint::Image) -> bool {
    let Some(buf) = img.to_rgba8() else { return false };
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    let px = buf.as_slice();
    let (mut sum, mut n) = (0f64, 0f64);
    for y in (0..h * 2 / 5).step_by(8) {
        for x in (0..w).step_by(8) {
            let p = px[y * w + x];
            sum += 0.2126 * p.r as f64 + 0.7152 * p.g as f64 + 0.0722 * p.b as f64;
            n += 1.0;
        }
    }
    n > 0.0 && sum / n > 150.0
}

/// The wallpaper blurred, for glass layers (PIN pad, sheets): sampled down to
/// 144 x 256 and blurred there, once per wallpaper change
pub fn blurred(img: &slint::Image) -> Option<slint::Image> {
    let buf = img.to_rgba8()?;
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    let (bw, bh) = (144usize, 256usize);
    if w < bw || h < bh {
        return None;
    }
    let px = buf.as_slice();
    let mut a = vec![[0f32; 3]; bw * bh];
    for by in 0..bh {
        for bx in 0..bw {
            let p = px[(by * h / bh) * w + bx * w / bw];
            a[by * bw + bx] = [p.r as f32, p.g as f32, p.b as f32];
        }
    }
    // three separable box passes (about a gaussian), radius 7 at this size
    let r = 7i32;
    for _ in 0..3 {
        for horiz in [true, false] {
            let src = a.clone();
            let (n, m) = if horiz { (bh, bw) } else { (bw, bh) };
            for line in 0..n {
                for k in 0..m {
                    let (mut acc, mut cnt) = ([0f32; 3], 0f32);
                    for d in -r..=r {
                        let kk = k as i32 + d;
                        if kk < 0 || kk >= m as i32 {
                            continue;
                        }
                        let idx = if horiz { line * bw + kk as usize } else { kk as usize * bw + line };
                        let c = src[idx];
                        acc[0] += c[0];
                        acc[1] += c[1];
                        acc[2] += c[2];
                        cnt += 1.0;
                    }
                    let idx = if horiz { line * bw + k } else { k * bw + line };
                    a[idx] = [acc[0] / cnt, acc[1] / cnt, acc[2] / cnt];
                }
            }
        }
    }
    let mut out = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(bw as u32, bh as u32);
    for (d, c) in out.make_mut_slice().iter_mut().zip(a.iter()) {
        *d = slint::Rgba8Pixel { r: c[0] as u8, g: c[1] as u8, b: c[2] as u8, a: 255 };
    }
    Some(slint::Image::from_rgba8(out))
}

pub fn wallpaper_light(ui: &AppWindow, wp: i32) -> bool {
    if let Some((_, l)) = BUILTIN.get(wp as usize) {
        return *l;
    }
    LIGHT.with(|l| {
        if l.borrow().is_empty() {
            let imgs = ui.global::<Style>().get_wallpapers();
            *l.borrow_mut() = (0..imgs.row_count()).map(|i| is_light(&imgs.row_data(i).unwrap())).collect();
        }
        l.borrow().get(wp as usize).copied().unwrap_or(false)
    })
}

fn rgb(c: u32) -> Rgb {
    Rgb::new(((c >> 16) & 255) as u8, ((c >> 8) & 255) as u8, (c & 255) as u8)
}

fn col(c: Rgb) -> Color {
    Color::from_rgb_u8(c.red, c.green, c.blue)
}

/// Colori dominanti di un'immagine secondo l'algoritmo dei Pixel
fn seeds_of(img: &slint::Image) -> Vec<Rgb> {
    let Some(buf) = img.to_rgba8() else { return vec![rgb(0x4285f4)] };
    let (w, h) = (buf.width() as usize, buf.height() as usize);
    let px = buf.as_slice();
    let step = ((w * h) / 12000).max(1);
    let mut pixels = Vec::with_capacity(w * h / step + 1);
    let mut i = 0;
    while i < w * h {
        let p = px[i];
        pixels.push(Rgb::new(p.r, p.g, p.b));
        i += step;
    }
    let q = QuantizerCelebi::quantize(&pixels, 128);
    let mut v = Score::score(&q.color_to_count, Some(3), Some(rgb(0x4285f4)), None);
    v.truncate(3);
    v
}

fn ensure_seeds(ui: &AppWindow) {
    SEEDS.with(|s| {
        if !s.borrow().is_empty() {
            return;
        }
        let imgs = ui.global::<Style>().get_wallpapers();
        let v: Vec<Vec<Rgb>> = (0..imgs.row_count()).map(|i| seeds_of(&imgs.row_data(i).unwrap())).collect();
        *s.borrow_mut() = v;
    });
}

/// Colori e luminosita degli sfondi inclusi, calcolati in anticipo con lo
/// stesso algoritmo (test print_wallpaper_seeds): niente lavoro all'avvio.
const BUILTIN: [(&[u32], bool); 11] = [
    (&[0xd0557c, 0x7c2e60], true),
    (&[0x12695e, 0x0e3036, 0x07141c], false),
    (&[0x8c2f1f, 0xfcc78e, 0xfff9df], true),
    (&[0x7f56da, 0xf6ddff], false),
    (&[0x696d78, 0x60656b, 0x16161b], false),
    (&[0x2d457b, 0x76dec6, 0xfeecbe], false),
    (&[0xd74c22, 0xffa554, 0x391018], false),
    (&[0x2e86cd, 0x65b1dc, 0x082755], false),
    (&[0x3a6f39, 0x142820, 0xcee1a0], false),
    (&[0xfebfae, 0x854383, 0xfff1db], true),
    // Midnight: pure black (saves battery on OLED), a soft blue for colours
    (&[0x7c8fde, 0x010308], false),
];

fn wallpaper_seeds(ui: &AppWindow, wp: i32) -> Vec<Rgb> {
    if let Some((s, _)) = BUILTIN.get(wp as usize) {
        return s.iter().map(|c| rgb(*c)).collect();
    }
    ensure_seeds(ui);
    SEEDS.with(|s| s.borrow().get(wp as usize).cloned().unwrap_or_else(|| vec![rgb(0x4285f4)]))
}

/// Colore sorgente scelto: i primi sono dallo sfondo, poi i colori base
pub fn source(ui: &AppWindow, wp: i32, palette: i32) -> Rgb {
    if ui.global::<Style>().get_scheme() == AMOLED {
        return rgb(lumia(palette));
    }
    let ws = wallpaper_seeds(ui, wp);
    let p = palette.max(0) as usize;
    if p < ws.len() {
        ws[p]
    } else {
        BASIC.get(p - ws.len()).map(|(_, c)| rgb(*c)).unwrap_or(ws[0])
    }
}

pub fn scheme(src: Rgb, kind: i32, dark: bool) -> DynamicScheme {
    let hct = Hct::new(src);
    let v = SpecVersion::Spec2025;
    let p = Platform::Phone;
    match kind {
        1 => SchemeVibrant::with_spec(hct, dark, None, v, p).scheme,
        2 => SchemeExpressive::with_spec(hct, dark, None, v, p).scheme,
        3 => SchemeNeutral::with_spec(hct, dark, None, v, p).scheme,
        4 => SchemeMonochrome::with_spec(hct, dark, None, v, p).scheme,
        _ => SchemeTonalSpot::with_spec(hct, dark, None, v, p).scheme,
    }
}

/// Applica tema chiaro o scuro con i colori calcolati
pub fn apply(ui: &AppWindow, dark: bool, wp: i32, palette: i32, kind: i32) {
    let amoled = kind == AMOLED;
    let dark = dark || amoled;
    let src = if amoled { rgb(lumia(palette)) } else { source(ui, wp, palette) };
    let s = scheme(src, if amoled { 1 } else { kind }, dark);
    let t = ui.global::<Theme>();
    t.set_dark(dark);
    t.set_primary(col(s.primary()));
    t.set_on_primary(col(s.on_primary()));
    t.set_primary_container(col(s.primary_container()));
    t.set_on_primary_container(col(s.on_primary_container()));
    t.set_secondary(col(s.secondary()));
    t.set_on_secondary(col(s.on_secondary()));
    t.set_secondary_container(col(s.secondary_container()));
    t.set_on_secondary_container(col(s.on_secondary_container()));
    t.set_tertiary(col(s.tertiary()));
    t.set_on_tertiary(col(s.on_tertiary()));
    t.set_tertiary_container(col(s.tertiary_container()));
    t.set_on_tertiary_container(col(s.on_tertiary_container()));
    t.set_error(col(s.error()));
    t.set_on_error(col(s.on_error()));
    t.set_error_container(col(s.error_container()));
    t.set_on_error_container(col(s.on_error_container()));
    t.set_surface(col(s.surface()));
    t.set_surface_dim(col(s.surface_dim()));
    t.set_surface_bright(col(s.surface_bright()));
    t.set_container_lowest(col(s.surface_container_lowest()));
    t.set_container_low(col(s.surface_container_low()));
    t.set_container(col(s.surface_container()));
    t.set_container_high(col(s.surface_container_high()));
    t.set_container_highest(col(s.surface_container_highest()));
    t.set_on_surface(col(s.on_surface()));
    t.set_on_surface_variant(col(s.on_surface_variant()));
    t.set_outline(col(s.outline()));
    t.set_outline_variant(col(s.outline_variant()));
    t.set_inverse_surface(col(s.inverse_surface()));
    t.set_inverse_on_surface(col(s.inverse_on_surface()));
    t.set_inverse_primary(col(s.inverse_primary()));
    t.set_scrim(col(s.scrim()));
    // The colour goes on icons, buttons, switches and highlights only:
    // backgrounds, cards and panels stay neutral grey whatever the
    // wallpaper (a tinted veil over everything was tiring to look at)
    let n = SchemeMonochrome::with_spec(Hct::new(src), dark, None, SpecVersion::Spec2025, Platform::Phone).scheme;
    t.set_surface(col(n.surface()));
    t.set_surface_dim(col(n.surface_dim()));
    t.set_surface_bright(col(n.surface_bright()));
    t.set_container_lowest(col(n.surface_container_lowest()));
    t.set_container_low(col(n.surface_container_low()));
    t.set_container(col(n.surface_container()));
    t.set_container_high(col(n.surface_container_high()));
    t.set_container_highest(col(n.surface_container_highest()));
    t.set_on_surface(col(n.on_surface()));
    t.set_on_surface_variant(col(n.on_surface_variant()));
    t.set_outline(col(n.outline()));
    t.set_outline_variant(col(n.outline_variant()));
    t.set_inverse_surface(col(n.inverse_surface()));
    t.set_inverse_on_surface(col(n.inverse_on_surface()));
    if amoled {
        amoled_overrides(&t, lumia(palette));
    }
    ui.global::<Style>().set_amoled(amoled);
    swatches(ui, dark, wp, palette, kind);
    // Testo e orologio sopra lo sfondo
    let light = !amoled && wallpaper_light(ui, wp);
    let on_wp = scheme(src, if amoled { 1 } else { kind }, !light);
    let g = ui.global::<Style>();
    g.set_wp_light(light);
    let full = full_wallpaper(wp);
    if FULL_BLUR.with(|c| c.borrow().0 != wp) {
        if let Some(b) = blurred(&full) {
            FULL_BLUR.with(|c| *c.borrow_mut() = (wp, b));
        }
    }
    g.set_wp_image(full);
    g.set_wp_blur(FULL_BLUR.with(|c| c.borrow().1.clone()));
    g.set_wp_ink(if light { Color::from_rgb_u8(0x1b, 0x1b, 0x1f) } else { Color::from_rgb_u8(255, 255, 255) });
    g.set_wp_accent(if amoled { hex(lumia(palette)) } else { col(if light { on_wp.on_primary_fixed_variant() } else { on_wp.primary_fixed() }) });
    // for the Cheip apps that run as their own program
    let _ = std::fs::write(crate::theme_file::path(), theme_export::export(&t));

}

fn hex(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn mix(a: u32, b: u32, t: f32) -> Color {
    let ch = |s: u32| -> (f32, f32, f32) { (((s >> 16) & 255) as f32, ((s >> 8) & 255) as f32, (s & 255) as f32) };
    let (ar, ag, ab) = ch(a);
    let (br, bg, bb) = ch(b);
    let m = |x: f32, y: f32| (x + (y - x) * t).round().clamp(0.0, 255.0) as u8;
    Color::from_rgb_u8(m(ar, br), m(ag, bg), m(ab, bb))
}

/// Black surfaces, grey containers just lifted off the black, the Lumia
/// colour itself as the accent (black or white text on it, whichever reads)
fn amoled_overrides(t: &Theme, c: u32) {
    let lum = 0.2126 * ((c >> 16) & 255) as f32 + 0.7152 * ((c >> 8) & 255) as f32 + 0.0722 * (c & 255) as f32;
    let on = if lum > 140.0 { hex(0x000000) } else { hex(0xffffff) };
    t.set_primary(hex(c));
    t.set_on_primary(on);
    t.set_primary_container(mix(c, 0x000000, 0.62));
    t.set_on_primary_container(mix(c, 0xffffff, 0.55));
    t.set_secondary(mix(c, 0xffffff, 0.35));
    t.set_secondary_container(hex(0x1c1c1c));
    t.set_on_secondary_container(mix(c, 0xffffff, 0.6));
    t.set_tertiary(mix(c, 0xffffff, 0.45));
    t.set_tertiary_container(mix(c, 0x000000, 0.7));
    t.set_on_tertiary_container(mix(c, 0xffffff, 0.6));
    t.set_surface(hex(0x000000));
    t.set_surface_dim(hex(0x000000));
    t.set_surface_bright(hex(0x262626));
    t.set_container_lowest(hex(0x000000));
    t.set_container_low(hex(0x0b0b0b));
    t.set_container(hex(0x121212));
    t.set_container_high(hex(0x1a1a1a));
    t.set_container_highest(hex(0x232323));
    t.set_on_surface(hex(0xffffff));
    t.set_on_surface_variant(hex(0xb4b4b4));
    t.set_outline(hex(0x6e6e6e));
    t.set_outline_variant(hex(0x2e2e2e));
    t.set_inverse_primary(mix(c, 0x000000, 0.4));
}

/// Anteprime dei colori disponibili per la pagina Sfondo e stile
fn swatches(ui: &AppWindow, dark: bool, wp: i32, palette: i32, kind: i32) {
    if kind == AMOLED {
        let v: Vec<Swatch> = LUMIA
            .iter()
            .enumerate()
            .map(|(i, (n, c))| Swatch {
                id: i as i32,
                label: (*n).into(),
                primary: hex(*c),
                secondary: hex(0x000000),
                tertiary: mix(*c, 0xffffff, 0.45),
                selected: i as i32 == palette.max(0) % LUMIA.len() as i32,
            })
            .collect();
        ui.global::<Style>().set_swatches(ModelRc::new(VecModel::from(v)));
        return;
    }
    let ws = wallpaper_seeds(ui, wp);
    let mut v = Vec::new();
    let all: Vec<(String, Rgb)> = ws
        .iter()
        .enumerate()
        .map(|(i, c)| (format!("Wallpaper {}", i + 1), *c))
        .chain(BASIC.iter().map(|(n, c)| (n.to_string(), rgb(*c))))
        .collect();
    for (i, (label, c)) in all.into_iter().enumerate() {
        let s = scheme(c, kind, dark);
        v.push(Swatch {
            id: i as i32,
            label: label.into(),
            primary: col(s.primary()),
            secondary: col(s.secondary_container()),
            tertiary: col(s.tertiary()),
            selected: i as i32 == palette,
        });
    }
    ui.global::<Style>().set_swatches(ModelRc::new(VecModel::from(v)));
}

/// Colori delle app per il pacchetto icone "Colors"
pub fn app_tone(id: &str) -> (Color, Color) {
    let c = |x: u32| Color::from_rgb_u8((x >> 16) as u8, (x >> 8) as u8, x as u8);
    let (bg, fg) = match id {
        "phone" => (0x1e8e3e, 0xffffff),
        "messages" => (0x1a73e8, 0xffffff),
        "browser" => (0xea4335, 0xffffff),
        "camera" => (0x3c4043, 0xffffff),
        "remote" => (0x37474f, 0xffcc80),
        "files" => (0x4285f4, 0xffffff),
        "calendar" => (0x3367d6, 0xffffff),
        "notes" => (0xfbbc04, 0x3c2f00),
        "clock" => (0x202124, 0x8ab4f8),
        "settings" => (0x5f6368, 0xffffff),
        "log" => (0x263238, 0x80cbc4),
        "calculator" => (0x4a3b00, 0xffe08a),
        "novagram" => (0x16181c, 0xd9a85c),
        "maps" => (0x1f8a5b, 0xffffff),
        "code" => (0x1e2a44, 0x8fd3ff),
        _ => {
            let h = id.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
            let palette = [0x7b1fa2, 0x00897b, 0xef6c00, 0x3949ab, 0xc2185b, 0x2e7d32];
            (palette[(h % palette.len() as u32) as usize], 0xffffff)
        }
    };
    (c(bg), c(fg))
}

/// Tema scuro automatico: scuro dalle 19 alle 7
pub fn auto_dark(hour: u32) -> bool {
    !(7..19).contains(&hour)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_have_contrast() {
        for kind in 0..5 {
            for dark in [false, true] {
                let s = scheme(rgb(0xe8508a), kind, dark);
                let a = Hct::new(s.on_primary()).get_tone();
                let b = Hct::new(s.primary()).get_tone();
                assert!((a - b).abs() > 35.0, "kind {kind} dark {dark}: {a} {b}");
            }
        }
    }
}

#[cfg(all(test, feature = "screens"))]
mod gen {
    #[test]
    #[ignore]
    fn print_wallpaper_seeds() {
        for n in ["petal", "lagoon", "dune", "bloom", "graphite", "aurora", "ember", "ocean", "moss", "dusk", "midnight"] {
            let img = slint::Image::load_from_path(std::path::Path::new(&format!("ui/wallpapers/{n}.jpg"))).unwrap();
            let s: Vec<String> = super::seeds_of(&img).iter().map(|c| format!("0x{:02x}{:02x}{:02x}", c.red, c.green, c.blue)).collect();
            println!("SEED {n} [{}] light={}", s.join(", "), super::is_light(&img));
        }
    }
}

mod theme_export {
    use crate::Theme;
    crate::theme_io!(Theme);
}
