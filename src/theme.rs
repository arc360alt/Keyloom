//! Material Design 2, dark theme (the baseline dark palette: purple 200 primary, teal 200 secondary).
//! Surfaces get lighter with elevation (white overlays on #121212), text uses 87 / 60 / 38 % emphasis.

use gpui::{Hsla, Rgba, rgb, rgba};

pub const FONT: &str = "Roboto";

pub fn background() -> Rgba {
    rgb(0x121212)
}
/// Surface at 1 dp (cards).
pub fn surface1() -> Rgba {
    rgb(0x1e1e1e)
}
/// Surface at 2 dp.
pub fn surface2() -> Rgba {
    rgb(0x222222)
}
/// Surface at 4 dp (app bar).
pub fn surface4() -> Rgba {
    rgb(0x272727)
}
/// Surface at 8 dp (menus, side sheets).
pub fn surface8() -> Rgba {
    rgb(0x2e2e2e)
}
/// Surface at 24 dp (dialogs).
pub fn surface24() -> Rgba {
    rgb(0x383838)
}
pub fn primary() -> Rgba {
    rgb(0xbb86fc)
}
pub fn primary_variant() -> Rgba {
    rgb(0x3700b3)
}
pub fn secondary() -> Rgba {
    rgb(0x03dac6)
}
pub fn error() -> Rgba {
    rgb(0xcf6679)
}
pub fn warning() -> Rgba {
    rgb(0xffb74d)
}
pub fn success() -> Rgba {
    rgb(0x81c784)
}
pub fn on_primary() -> Rgba {
    rgb(0x000000)
}
pub fn text_high() -> Rgba {
    rgba(0xffffffde)
}
pub fn text_medium() -> Rgba {
    rgba(0xffffff99)
}
pub fn text_disabled() -> Rgba {
    rgba(0xffffff61)
}
pub fn divider() -> Rgba {
    rgba(0xffffff1f)
}
pub fn hover_overlay() -> Rgba {
    rgba(0xffffff0a)
}
pub fn pressed_overlay() -> Rgba {
    rgba(0xffffff1a)
}
pub fn selected_overlay() -> Rgba {
    rgba(0xbb86fc29)
}
pub fn primary_alpha(a: u8) -> Rgba {
    rgba(0xbb86fc00 | a as u32)
}
pub fn scrim() -> Rgba {
    rgba(0x00000085)
}
pub fn key_cap() -> Rgba {
    rgb(0x2b2b2b)
}
pub fn key_cap_border() -> Rgba {
    rgb(0x3a3a3a)
}
pub fn keyboard_case() -> Rgba {
    rgb(0x181818)
}

pub fn rgb_u32(c: u32) -> Rgba {
    rgb(c & 0xffffff)
}

/// Black or white text, whichever reads better on `c` (0xRRGGBB).
pub fn text_on(c: u32) -> Rgba {
    let (r, g, b) = ((c >> 16 & 0xff) as f32, (c >> 8 & 0xff) as f32, (c & 0xff) as f32);
    if 0.299 * r + 0.587 * g + 0.114 * b > 150.0 {
        rgba(0x000000de)
    } else {
        rgba(0xffffffde)
    }
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let h = (h.rem_euclid(1.0)) * 6.0;
    let i = h.floor() as i32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let to = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u32;
    to(r) << 16 | to(g) << 8 | to(b)
}

pub fn rgb_to_hsv(c: u32) -> (f32, f32, f32) {
    let r = (c >> 16 & 0xff) as f32 / 255.0;
    let g = (c >> 8 & 0xff) as f32 / 255.0;
    let b = (c & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

pub fn hsla_of(c: u32) -> Hsla {
    rgb_u32(c).into()
}

/// Material 2 palette (500 shades, plus white), used as swatches in the color picker.
pub const SWATCHES: [u32; 16] = [
    0xf44336, 0xe91e63, 0x9c27b0, 0x673ab7, 0x3f51b5, 0x2196f3, 0x03a9f4, 0x00bcd4, 0x009688, 0x4caf50,
    0x8bc34a, 0xcddc39, 0xffeb3b, 0xff9800, 0xff5722, 0xffffff,
];
