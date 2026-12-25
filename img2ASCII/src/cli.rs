//! Command-line interface definition and argument validation.

use crate::color::parse_color;
use crate::convert::DEFAULT_RAMP;
use anyhow::{bail, Result};
use clap::Parser;
use std::path::PathBuf;

const AFTER_HELP: &str = "\
Examples:
  img2ascii wallpaper.jpg
      Render wallpaper_ascii.png at 1920 px wide with the built-in font.

  img2ascii photo.png -o art.png --width 2560 --saturation 1.2
      Larger canvas with slightly punchier sampled colors.

  img2ascii portrait.jpg -o portrait.svg --font-size 16
      Crisp vector version; cell geometry scales with --font-size.

  img2ascii photo.png -o photo.txt --width 120
      Plain text, 120 character columns wide.

  img2ascii photo.png --stdout
      Print colored ASCII to the terminal (plain text when piped).

  img2ascii logo.png -o mono.png --foreground white --background '#111111' --invert
      Single-color, inverted silhouette.";

/// Convert pictures into colored character mosaics and other ASCII art.
#[derive(Parser, Debug, Clone)]
#[command(
    name = "img2ascii",
    version,
    about = "Convert images into colored ASCII art (PNG/JPEG/WebP/SVG/TXT/ANSI)",
    after_help = AFTER_HELP
)]
pub struct Cli {
    /// Input image (PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, TGA, QOI, ...)
    #[arg(value_name = "INPUT")]
    pub input: PathBuf,

    /// Output file; the extension selects the format. Use '-' for stdout.
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// Write to stdout instead of a file: ANSI on a terminal, plain text when piped
    #[arg(long, conflicts_with = "output")]
    pub stdout: bool,

    /// Output width: pixels for image/SVG output, columns for text/ANSI
    #[arg(short, long, value_name = "N", conflicts_with = "cols")]
    pub width: Option<u32>,

    /// Output height in pixels for image/SVG output (with --width: fit inside a box)
    #[arg(long, value_name = "N", conflicts_with = "cols")]
    pub height: Option<u32>,

    /// Number of character columns; overrides --width and --height
    #[arg(short = 'c', long, value_name = "N", conflicts_with_all = ["width", "height"])]
    pub cols: Option<u32>,

    /// Blank border around raster/SVG artwork, in pixels
    #[arg(short, long, value_name = "PX", default_value_t = 1)]
    pub margin: u32,

    /// Canvas color (#rgb, #rrggbb, #rrggbbaa, or a name such as transparent)
    #[arg(long, value_name = "COLOR", default_value = "#232627")]
    pub background: String,

    /// Use one fixed color for all glyphs instead of sampling the image
    #[arg(long, value_name = "COLOR")]
    pub foreground: Option<String>,

    /// Character ramp from densest to sparsest; include a trailing space for blanks
    #[arg(long, value_name = "RAMP", default_value = DEFAULT_RAMP, allow_hyphen_values = true)]
    pub charset: String,

    /// Color saturation multiplier for sampled glyphs (1 = original, 0 = gray)
    #[arg(long, value_name = "FACTOR", default_value_t = 1.0)]
    pub saturation: f64,

    /// Luminance contrast around mid-gray (1 = unchanged)
    #[arg(long, value_name = "FACTOR", default_value_t = 1.0)]
    pub contrast: f64,

    /// Additive luminance offset (-1.0 to 1.0)
    #[arg(
        long,
        value_name = "OFFSET",
        default_value_t = 0.0,
        allow_negative_numbers = true
    )]
    pub brightness: f64,

    /// Luminance gamma; values above 1 brighten midtones
    #[arg(long, value_name = "FACTOR", default_value_t = 1.0)]
    pub gamma: f64,

    /// Invert lightness so dark pixels become dense characters
    #[arg(long)]
    pub invert: bool,

    /// Use Floyd-Steinberg dithering between character levels
    #[arg(long)]
    pub dither: bool,

    /// TTF/OTF font used for raster output [default: embedded JetBrains Mono]
    #[arg(long, value_name = "PATH")]
    pub font: Option<PathBuf>,

    /// Face index for font collections (.ttc)
    #[arg(long, value_name = "INDEX", default_value_t = 0)]
    pub font_index: u32,

    /// Font size in pixels for raster/SVG output
    #[arg(long, value_name = "PX", default_value_t = 12.0)]
    pub font_size: f32,

    /// Glyph cell width in pixels [default: font-size * 7/12, rounded]
    #[arg(long, value_name = "PX")]
    pub cell_width: Option<u32>,

    /// Line height in pixels [default: font-size * 14/12, rounded]
    #[arg(long, value_name = "PX")]
    pub line_height: Option<u32>,

    /// JPEG quality (1-100)
    #[arg(short, long, value_name = "QUALITY", default_value_t = 92)]
    pub quality: u8,

    /// Suppress the confirmation message printed after writing a file
    #[arg(long)]
    pub quiet: bool,
}

impl Cli {
    /// Checks ranges and syntax early so errors are friendly instead of panics.
    pub fn validate(&self) -> Result<()> {
        if self.charset.is_empty() {
            bail!("--charset must contain at least one character");
        }
        for ch in self.charset.chars() {
            if ch == '\n' || ch == '\r' || ch == '\t' || (ch.is_control() && ch != ' ') {
                bail!("--charset cannot contain control characters such as tabs or newlines");
            }
            if ch.is_whitespace() && ch != ' ' {
                bail!("--charset only accepts the regular space as whitespace, found {ch:?}");
            }
        }
        parse_color(&self.background)?;
        if let Some(fg) = &self.foreground {
            parse_color(fg)?;
        }

        if let Some(width) = self.width {
            if width == 0 {
                bail!("--width must be at least 1");
            }
            if width > 65_535 {
                bail!("--width is too large (maximum 65535)");
            }
        }
        if let Some(height) = self.height {
            if height == 0 {
                bail!("--height must be at least 1");
            }
            if height > 65_535 {
                bail!("--height is too large (maximum 65535)");
            }
        }
        if let Some(cols) = self.cols {
            if cols == 0 {
                bail!("--cols must be at least 1");
            }
            if cols > 4_000 {
                bail!("--cols is too large (maximum 4000)");
            }
        }
        if self.margin > 512 {
            bail!("--margin is too large (maximum 512)");
        }
        if !(4.0..=512.0).contains(&self.font_size) {
            bail!("--font-size must be between 4 and 512");
        }
        if let Some(cw) = self.cell_width {
            if !(1..=512).contains(&cw) {
                bail!("--cell-width must be between 1 and 512");
            }
        }
        if let Some(lh) = self.line_height {
            if !(1..=512).contains(&lh) {
                bail!("--line-height must be between 1 and 512");
            }
        }
        if !(0.0..=4.0).contains(&self.contrast) {
            bail!("--contrast must be between 0 and 4");
        }
        if !(-1.0..=1.0).contains(&self.brightness) {
            bail!("--brightness must be between -1 and 1");
        }
        if !(0.1..=5.0).contains(&self.gamma) {
            bail!("--gamma must be between 0.1 and 5");
        }
        if !(0.0..=4.0).contains(&self.saturation) {
            bail!("--saturation must be between 0 and 4");
        }
        if !(1..=100).contains(&self.quality) {
            bail!("--quality must be between 1 and 100");
        }
        Ok(())
    }
}
