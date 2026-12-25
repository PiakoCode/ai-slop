//! Image sampling and conversion into a grid of colored characters.

use crate::color::Rgba;
use image::imageops::FilterType;
use image::{Rgba as Pixel, RgbaImage};
use std::fmt::Write as _;

/// Default character ramp, ordered from densest (brightest) to sparsest (darkest).
pub const DEFAULT_RAMP: &str = "@%#*+=-:. ";

/// Tunable knobs for turning pixels into characters.
#[derive(Clone, Debug)]
pub struct AsciiOptions {
    /// Characters from densest to sparsest. A space is drawn as a blank cell.
    pub charset: Vec<char>,
    pub invert: bool,
    pub dither: bool,
    pub contrast: f64,
    pub brightness: f64,
    pub gamma: f64,
    pub saturation: f64,
    /// When set, every glyph uses this color instead of the sampled image color.
    pub foreground: Option<Rgba>,
}

impl Default for AsciiOptions {
    fn default() -> Self {
        Self {
            charset: DEFAULT_RAMP.chars().collect(),
            invert: false,
            dither: false,
            contrast: 1.0,
            brightness: 0.0,
            gamma: 1.0,
            saturation: 1.0,
            foreground: None,
        }
    }
}

/// One character cell of the final artwork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsciiCell {
    pub ch: char,
    pub fg: Rgba,
}

/// A rectangular grid of colored characters, in row-major order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsciiArt {
    cols: usize,
    rows: usize,
    cells: Vec<AsciiCell>,
}

impl AsciiArt {
    pub fn new(cols: usize, rows: usize, cells: Vec<AsciiCell>) -> Self {
        assert_eq!(
            cols * rows,
            cells.len(),
            "cell count must equal cols * rows"
        );
        Self { cols, rows, cells }
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cells(&self) -> &[AsciiCell] {
        &self.cells
    }

    pub fn cell(&self, col: usize, row: usize) -> &AsciiCell {
        &self.cells[row * self.cols + col]
    }

    pub fn row(&self, row: usize) -> &[AsciiCell] {
        &self.cells[row * self.cols..(row + 1) * self.cols]
    }

    /// Reduces the art to rows of characters with trailing blanks removed.
    /// Every row ends with a newline.
    pub fn to_plain_text(&self) -> String {
        let mut out = String::with_capacity(self.cells.len() + self.rows);
        let mut line = String::with_capacity(self.cols);
        for row in 0..self.rows {
            line.clear();
            line.extend(self.row(row).iter().map(|cell| cell.ch));
            out.push_str(line.trim_end_matches(' '));
            out.push('\n');
        }
        out
    }

    /// Renders 24-bit truecolor ANSI text. Blank runs are left as spaces and
    /// trailing blanks are omitted. Every non-empty row is reset at its end.
    pub fn to_ansi(&self) -> String {
        let mut out = String::with_capacity(self.cells.len() * 12 + self.rows);
        for row in 0..self.rows {
            let cells = self.row(row);
            let end = cells
                .iter()
                .rposition(|cell| cell.ch != ' ')
                .map_or(0, |index| index + 1);
            let mut current: Option<(u8, u8, u8)> = None;
            let mut colored = false;

            for cell in &cells[..end] {
                if cell.ch == ' ' {
                    out.push(' ');
                    continue;
                }
                // ANSI has no alpha; fade translucent glyphs toward black.
                let alpha = cell.fg.a as u16;
                let r = (cell.fg.r as u16 * alpha / 255) as u8;
                let g = (cell.fg.g as u16 * alpha / 255) as u8;
                let b = (cell.fg.b as u16 * alpha / 255) as u8;
                if current != Some((r, g, b)) {
                    let _ = write!(out, "\x1b[38;2;{r};{g};{b}m");
                    current = Some((r, g, b));
                    colored = true;
                }
                out.push(cell.ch);
            }
            if colored {
                out.push_str("\x1b[0m");
            }
            out.push('\n');
        }
        out
    }
}

/// Resamples the source to a `cols` x `rows` grid of straight-alpha RGBA cells.
///
/// Resampling is done on premultiplied colors so transparent edges do not pick
/// up dark or bright halos. Coverage is kept in the alpha channel: fully
/// transparent cells stay blank, while translucent cells fade their glyph when
/// composited onto the canvas background. Lanczos3 keeps small highlights crisp.
pub fn sample_image(src: &RgbaImage, cols: u32, rows: u32) -> RgbaImage {
    assert!(cols > 0 && rows > 0, "sampling grid must not be empty");
    let mut premultiplied = RgbaImage::new(src.width(), src.height());

    for (dst, src_px) in premultiplied.pixels_mut().zip(src.pixels()) {
        let alpha = src_px[3] as u32;
        if alpha == 255 {
            *dst = *src_px;
        } else {
            let mul = |channel: u8| ((channel as u32 * alpha + 127) / 255) as u8;
            *dst = Pixel([mul(src_px[0]), mul(src_px[1]), mul(src_px[2]), src_px[3]]);
        }
    }

    let resampled = if src.width() == cols && src.height() == rows {
        premultiplied
    } else {
        image::imageops::resize(&premultiplied, cols, rows, FilterType::Lanczos3)
    };

    let mut out = RgbaImage::new(cols, rows);
    for (dst, pixel) in out.pixels_mut().zip(resampled.pixels()) {
        let alpha = pixel[3] as u32;
        if alpha == 0 {
            *dst = Pixel([0, 0, 0, 0]);
            continue;
        }
        // Un-premultiply back to straight color. Clamping absorbs Lanczos
        // ringing, which can briefly push a channel past its alpha.
        let unmultiply = |channel: u8| -> u8 {
            let value = (channel as u32 * 255 + alpha / 2) / alpha;
            value.min(255) as u8
        };
        *dst = Pixel([
            unmultiply(pixel[0]),
            unmultiply(pixel[1]),
            unmultiply(pixel[2]),
            pixel[3],
        ]);
    }
    out
}

/// Converts a sampled grid (typically the output of [`sample_image`]) into
/// characters and colors.
pub fn image_to_ascii(sampled: &RgbaImage, options: &AsciiOptions) -> AsciiArt {
    let n = options.charset.len();
    assert!(n > 0, "charset must not be empty");

    let cols = sampled.width() as usize;
    let rows = sampled.height() as usize;
    let mut cells = vec![
        AsciiCell {
            ch: ' ',
            fg: Rgba::new(0, 0, 0, 0),
        };
        cols * rows
    ];

    // Per-cell perceived brightness after the tone adjustments.
    let mut levels = Vec::with_capacity(cols * rows);
    for pixel in sampled.pixels() {
        let alpha = pixel[3] as f64 / 255.0;
        if pixel[3] <= 4 {
            levels.push(0.0);
            continue;
        }
        let luma = luma_srgb(pixel[0], pixel[1], pixel[2]) * alpha;
        levels.push(adjust_level(luma, options));
    }

    let quantized_level = |index: usize| -> f64 { 1.0 - (index as f64 + 0.5) / n as f64 };

    // Floyd-Steinberg error diffusion, carried across rows if enabled.
    let mut current_err = vec![0.0_f64; cols + 2];
    let mut next_err = vec![0.0_f64; cols + 2];

    for row in 0..rows {
        if options.dither {
            next_err.fill(0.0);
        }
        for col in 0..cols {
            let index = row * cols + col;
            let pixel = sampled.get_pixel(col as u32, row as u32);

            // Fully transparent cells are always blank, even with a custom ramp
            // that has no space in it.
            if pixel[3] <= 4 {
                cells[index] = AsciiCell {
                    ch: ' ',
                    fg: Rgba::new(0, 0, 0, 0),
                };
                continue;
            }

            let char_index = if options.dither {
                let total = levels[index] + current_err[col + 1];
                let clamped = total.clamp(0.0, 1.0);
                let char_index = choose_char_index(clamped, n);
                let error = clamped - quantized_level(char_index);
                // Right neighbour in the same row.
                current_err[col + 2] += error * 7.0 / 16.0;
                // Three neighbours in the next row.
                next_err[col] += error * 3.0 / 16.0;
                next_err[col + 1] += error * 5.0 / 16.0;
                next_err[col + 2] += error * 1.0 / 16.0;
                char_index
            } else {
                choose_char_index(levels[index], n)
            };
            cells[index] = make_cell(pixel, char_index, options);
        }
        if options.dither {
            std::mem::swap(&mut current_err, &mut next_err);
        }
    }

    AsciiArt::new(cols, rows, cells)
}

fn make_cell(pixel: &Pixel<u8>, char_index: usize, options: &AsciiOptions) -> AsciiCell {
    let ch = options.charset[char_index];
    if ch == ' ' {
        return AsciiCell {
            ch,
            fg: Rgba::new(0, 0, 0, 0),
        };
    }

    let alpha = pixel[3];
    let fg = match options.foreground {
        Some(fixed) => {
            let a = (fixed.a as u16 * alpha as u16 + 127) / 255;
            Rgba::new(fixed.r, fixed.g, fixed.b, a as u8)
        }
        None => {
            let (r, g, b) = apply_saturation(pixel[0], pixel[1], pixel[2], options.saturation);
            Rgba::new(r, g, b, alpha)
        }
    };
    AsciiCell { ch, fg }
}

/// Character index for a brightness level in `0..=1`. Level 1 selects the
/// densest character, level 0 the sparsest one.
fn choose_char_index(level: f64, count: usize) -> usize {
    let reversed = ((1.0 - level.clamp(0.0, 1.0)) * count as f64 + 1e-9).floor();
    (reversed.max(0.0) as usize).min(count - 1)
}

/// Rec. 709 luma on gamma-encoded sRGB values.
fn luma_srgb(r: u8, g: u8, b: u8) -> f64 {
    (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0
}

fn adjust_level(luma: f64, options: &AsciiOptions) -> f64 {
    let mut level = luma;
    if options.contrast != 1.0 {
        level = (level - 0.5) * options.contrast + 0.5;
    }
    if options.brightness != 0.0 {
        level += options.brightness;
    }
    level = level.clamp(0.0, 1.0);
    if options.gamma != 1.0 {
        level = level.powf(1.0 / options.gamma);
    }
    if options.invert {
        level = 1.0 - level;
    }
    level.clamp(0.0, 1.0)
}

fn apply_saturation(r: u8, g: u8, b: u8, saturation: f64) -> (u8, u8, u8) {
    if (saturation - 1.0).abs() < f64::EPSILON {
        return (r, g, b);
    }
    let y = luma_srgb(r, g, b) * 255.0;
    let adjust = |channel: u8| -> u8 {
        (y + (channel as f64 - y) * saturation)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (adjust(r), adjust(g), adjust(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Pixel(rgba))
    }

    #[test]
    fn ramp_endpoints_and_thresholds() {
        assert_eq!(choose_char_index(1.0, 10), 0); // '@'
        assert_eq!(choose_char_index(0.95, 10), 0);
        assert_eq!(choose_char_index(0.90, 10), 1); // '%'
        assert_eq!(choose_char_index(0.85, 10), 1);
        assert_eq!(choose_char_index(0.50, 10), 5); // '='
        assert_eq!(choose_char_index(0.10, 10), 9); // ' '
        assert_eq!(choose_char_index(0.0, 10), 9); // ' '
        assert_eq!(choose_char_index(2.0, 10), 0);
        assert_eq!(choose_char_index(-1.0, 10), 9);
        assert_eq!(choose_char_index(0.7, 1), 0);
    }

    #[test]
    fn converts_a_solid_white_image_to_dense_glyphs() {
        let sampled = solid(3, 2, [255, 255, 255, 255]);
        let art = image_to_ascii(&sampled, &AsciiOptions::default());
        assert_eq!((art.cols(), art.rows()), (3, 2));
        for cell in art.cells() {
            assert_eq!(cell.ch, '@');
            assert_eq!(cell.fg, Rgba::opaque(255, 255, 255));
        }
    }

    #[test]
    fn rgba_channel_order_is_preserved() {
        // A bright blue pixel survives as a glyph and keeps its channel order.
        let sampled = solid(1, 1, [80, 160, 255, 255]);
        let art = image_to_ascii(&sampled, &AsciiOptions::default());
        let cell = art.cell(0, 0);
        assert_eq!(cell.fg, Rgba::opaque(80, 160, 255));
        assert_ne!(cell.ch, '@');
        assert_ne!(cell.ch, ' ');
    }

    #[test]
    fn black_becomes_blank_with_the_default_ramp() {
        let sampled = solid(2, 2, [0, 0, 0, 255]);
        let art = image_to_ascii(&sampled, &AsciiOptions::default());
        assert!(art.cells().iter().all(|cell| cell.ch == ' '));
        assert_eq!(art.to_plain_text(), "\n\n");
    }

    #[test]
    fn transparent_cells_are_blank_even_without_a_space_in_the_ramp() {
        let sampled = solid(2, 1, [255, 0, 0, 0]);
        let opts = AsciiOptions {
            charset: vec!['@'],
            ..AsciiOptions::default()
        };
        let art = image_to_ascii(&sampled, &opts);
        assert_eq!(
            art.cells(),
            &[AsciiCell {
                ch: ' ',
                fg: Rgba::new(0, 0, 0, 0)
            }; 2]
        );
    }

    #[test]
    fn invert_flips_brightness() {
        let sampled = solid(1, 1, [255, 255, 255, 255]);
        let opts = AsciiOptions {
            invert: true,
            ..AsciiOptions::default()
        };
        let art = image_to_ascii(&sampled, &opts);
        assert_eq!(art.cell(0, 0).ch, ' ');
    }

    #[test]
    fn foreground_overrides_sampled_color() {
        let sampled = solid(2, 2, [10, 200, 30, 255]);
        let white = Rgba::opaque(255, 255, 255);
        let opts = AsciiOptions {
            foreground: Some(white),
            ..AsciiOptions::default()
        };
        let art = image_to_ascii(&sampled, &opts);
        for cell in art.cells() {
            assert_eq!(cell.fg, white);
        }
    }

    #[test]
    fn saturation_zero_produces_gray_glyphs() {
        let sampled = solid(1, 1, [200, 50, 50, 255]);
        let opts = AsciiOptions {
            saturation: 0.0,
            ..AsciiOptions::default()
        };
        let art = image_to_ascii(&sampled, &opts);
        let fg = art.cell(0, 0).fg;
        assert_eq!(fg.r, fg.g);
        assert_eq!(fg.g, fg.b);
    }

    #[test]
    fn dithering_uses_multiple_density_levels_for_a_mid_gray() {
        let sampled = solid(16, 16, [128, 128, 128, 255]);
        let opts = AsciiOptions {
            dither: true,
            ..AsciiOptions::default()
        };
        let art = image_to_ascii(&sampled, &opts);
        let mut unique: Vec<char> = art.cells().iter().map(|cell| cell.ch).collect();
        unique.sort_unstable();
        unique.dedup();
        assert!(
            unique.len() >= 2,
            "dithering should mix at least two glyphs"
        );
        assert!(unique.contains(&'-') || unique.contains(&'+') || unique.contains(&'='));
    }

    #[test]
    fn plain_text_trims_trailing_blanks_only() {
        let cells = vec![
            AsciiCell {
                ch: ' ',
                fg: Rgba::new(0, 0, 0, 0),
            },
            AsciiCell {
                ch: '@',
                fg: Rgba::opaque(255, 255, 255),
            },
            AsciiCell {
                ch: ' ',
                fg: Rgba::new(0, 0, 0, 0),
            },
            AsciiCell {
                ch: '.',
                fg: Rgba::opaque(128, 128, 128),
            },
            AsciiCell {
                ch: ' ',
                fg: Rgba::new(0, 0, 0, 0),
            },
            AsciiCell {
                ch: ' ',
                fg: Rgba::new(0, 0, 0, 0),
            },
        ];
        let art = AsciiArt::new(3, 2, cells);
        assert_eq!(art.to_plain_text(), " @\n.\n");
    }

    #[test]
    fn ansi_output_contains_truecolor_and_reset() {
        let cells = vec![
            AsciiCell {
                ch: '@',
                fg: Rgba::opaque(255, 0, 0),
            },
            AsciiCell {
                ch: '@',
                fg: Rgba::opaque(255, 0, 0),
            },
            AsciiCell {
                ch: ' ',
                fg: Rgba::new(0, 0, 0, 0),
            },
        ];
        let art = AsciiArt::new(3, 1, cells);
        let ansi = art.to_ansi();
        assert_eq!(ansi, "\x1b[38;2;255;0;0m@@\x1b[0m\n");
    }

    #[test]
    fn sampling_resizes_to_requested_grid() {
        // Left half white, right half black, composited onto black.
        let mut src = RgbaImage::from_pixel(4, 2, Pixel([0, 0, 0, 255]));
        for y in 0..2 {
            for x in 0..2 {
                src.put_pixel(x, y, Pixel([255, 255, 255, 255]));
            }
        }
        let out = sample_image(&src, 2, 1);
        assert_eq!(out.dimensions(), (2, 1));
        assert!(out.get_pixel(0, 0)[0] > 200);
        assert_eq!(out.get_pixel(0, 0)[3], 255);
        assert!(out.get_pixel(1, 0)[0] < 30);
    }

    #[test]
    fn sampling_preserves_transparency_and_straight_color() {
        let transparent = solid(2, 2, [255, 255, 255, 0]);
        let out = sample_image(&transparent, 1, 1);
        assert_eq!(out.get_pixel(0, 0).0, [0, 0, 0, 0]);

        let translucent = solid(2, 2, [255, 255, 255, 128]);
        let out = sample_image(&translucent, 1, 1);
        let px = out.get_pixel(0, 0).0;
        assert_eq!(px[0], 255, "straight color must not be darkened by alpha");
        assert!((px[3] as i32 - 128).abs() <= 1);
    }

    #[test]
    fn transparent_pixels_do_not_tint_neighboring_glyphs() {
        // Half opaque white, half transparent black; the resulting cell should
        // still be white-ish rather than gray from averaged black.
        let mut src = RgbaImage::from_pixel(2, 1, Pixel([0, 0, 0, 0]));
        src.put_pixel(0, 0, Pixel([255, 255, 255, 255]));
        let out = sample_image(&src, 1, 1);
        let px = out.get_pixel(0, 0).0;
        assert!(px[0] >= 250 && px[1] >= 250 && px[2] >= 250, "got {px:?}");
        assert!((px[3] as i32 - 128).abs() <= 2, "got {px:?}");
    }
}
