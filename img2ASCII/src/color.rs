//! Small RGBA color type plus parsing and blending helpers.

use anyhow::{bail, Result};
use std::fmt;
use std::str::FromStr;

/// An 8-bit sRGB color with straight (non-premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn opaque(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn is_opaque(self) -> bool {
        self.a == 255
    }

    pub const fn is_transparent(self) -> bool {
        self.a == 0
    }

    /// Returns `#rrggbb`, ignoring alpha.
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Composites `self` over `dst` using source-over alpha blending.
    pub fn over(self, dst: Rgba) -> Rgba {
        let sa = self.a as f32 / 255.0;
        let da = dst.a as f32 / 255.0;
        let oa = sa + da * (1.0 - sa);
        if oa <= 1e-6 {
            return Rgba::new(0, 0, 0, 0);
        }
        let channel = |s: u8, d: u8| -> u8 {
            let value = (s as f32 * sa + d as f32 * da * (1.0 - sa)) / oa;
            value.round().clamp(0.0, 255.0) as u8
        };
        Rgba::new(
            channel(self.r, dst.r),
            channel(self.g, dst.g),
            channel(self.b, dst.b),
            (oa * 255.0).round().clamp(0.0, 255.0) as u8,
        )
    }

    /// Multiplies alpha by `coverage` (0..=1) without touching the color channels.
    pub fn with_coverage(self, coverage: f32) -> Rgba {
        let a = (self.a as f32 * coverage.clamp(0.0, 1.0))
            .round()
            .clamp(0.0, 255.0) as u8;
        Rgba::new(self.r, self.g, self.b, a)
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            write!(
                f,
                "#{:02x}{:02x}{:02x}{:02x}",
                self.r, self.g, self.b, self.a
            )
        }
    }
}

impl FromStr for Rgba {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        parse_color(value)
    }
}

/// Parses `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` and a few friendly names.
///
/// Surrounding whitespace is ignored. Bare hex digits without `#` are accepted
/// as well, which is handy in shell one-liners.
pub fn parse_color(input: &str) -> Result<Rgba> {
    let value = input.trim();
    let lower = value.to_ascii_lowercase();

    let named = match lower.as_str() {
        "transparent" | "none" => Some(Rgba::new(0, 0, 0, 0)),
        "black" => Some(Rgba::opaque(0, 0, 0)),
        "white" => Some(Rgba::opaque(255, 255, 255)),
        "red" => Some(Rgba::opaque(255, 0, 0)),
        "green" => Some(Rgba::opaque(0, 128, 0)),
        "lime" => Some(Rgba::opaque(0, 255, 0)),
        "blue" => Some(Rgba::opaque(0, 0, 255)),
        "yellow" => Some(Rgba::opaque(255, 255, 0)),
        "cyan" | "aqua" => Some(Rgba::opaque(0, 255, 255)),
        "magenta" | "fuchsia" => Some(Rgba::opaque(255, 0, 255)),
        "gray" | "grey" => Some(Rgba::opaque(128, 128, 128)),
        "orange" => Some(Rgba::opaque(255, 165, 0)),
        _ => None,
    };
    if let Some(color) = named {
        return Ok(color);
    }

    let hex = lower.strip_prefix('#').unwrap_or(&lower);
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!(
            "invalid color '{input}': expected #rgb, #rgba, #rrggbb, #rrggbbaa, \
             a color name (black, white, transparent, ...), or a hex value"
        );
    }

    let nibble = |c: u8| -> u8 {
        let c = c as char;
        c.to_digit(16).unwrap_or(0) as u8
    };
    let byte = |s: &str| -> u8 { u8::from_str_radix(s, 16).unwrap_or(0) };
    let bytes = hex.as_bytes();

    match bytes.len() {
        3 => Ok(Rgba::opaque(
            nibble(bytes[0]) * 17,
            nibble(bytes[1]) * 17,
            nibble(bytes[2]) * 17,
        )),
        4 => Ok(Rgba::new(
            nibble(bytes[0]) * 17,
            nibble(bytes[1]) * 17,
            nibble(bytes[2]) * 17,
            nibble(bytes[3]) * 17,
        )),
        6 => Ok(Rgba::opaque(
            byte(&hex[0..2]),
            byte(&hex[2..4]),
            byte(&hex[4..6]),
        )),
        8 => Ok(Rgba::new(
            byte(&hex[0..2]),
            byte(&hex[2..4]),
            byte(&hex[4..6]),
            byte(&hex[6..8]),
        )),
        _ => bail!(
            "invalid color '{input}': hex colors need 3, 4, 6 or 8 digits, got {}",
            bytes.len()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_forms() {
        assert_eq!(parse_color("#abc").unwrap(), Rgba::opaque(0xaa, 0xbb, 0xcc));
        assert_eq!(
            parse_color("#abcd").unwrap(),
            Rgba::new(0xaa, 0xbb, 0xcc, 0xdd)
        );
        assert_eq!(
            parse_color("#232627").unwrap(),
            Rgba::opaque(0x23, 0x26, 0x27)
        );
        assert_eq!(
            parse_color("11223380").unwrap(),
            Rgba::new(0x11, 0x22, 0x33, 0x80)
        );
        assert_eq!(parse_color("  #FF0000 ").unwrap(), Rgba::opaque(255, 0, 0));
    }

    #[test]
    fn parses_named_colors() {
        assert_eq!(parse_color("transparent").unwrap(), Rgba::new(0, 0, 0, 0));
        assert_eq!(parse_color("White").unwrap(), Rgba::opaque(255, 255, 255));
        assert_eq!(parse_color("none").unwrap().a, 0);
    }

    #[test]
    fn rejects_bad_colors() {
        assert!(parse_color("").is_err());
        assert!(parse_color("#12").is_err());
        assert!(parse_color("#gggggg").is_err());
        assert!(parse_color("not-a-color").is_err());
    }

    #[test]
    fn compositing_source_over_destination() {
        let fg = Rgba::new(255, 0, 0, 128);
        let bg = Rgba::opaque(0, 0, 255);
        let out = fg.over(bg);
        assert_eq!(out.a, 255);
        assert!((out.r as i32 - 128).abs() <= 1);
        assert_eq!(out.g, 0);
        assert!((out.b as i32 - 127).abs() <= 1);
    }

    #[test]
    fn opacity_is_preserved_for_transparent_destination() {
        let fg = Rgba::new(10, 20, 30, 200);
        let out = fg.over(Rgba::new(0, 0, 0, 0));
        assert_eq!(out, fg);
    }
}
