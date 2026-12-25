//! Rendering an [`AsciiArt`] grid to pixels or SVG.

use crate::color::Rgba;
use crate::convert::AsciiArt;
use anyhow::{bail, Result};
use fontdue::{Font, FontSettings};
use image::{Rgba as Pixel, RgbaImage};
use std::collections::HashMap;
use std::fmt::Write as _;

/// JetBrains Mono Regular 2.304, licensed under the SIL Open Font License 1.1.
/// See `assets/OFL.txt`.
pub const EMBEDDED_FONT: &[u8] = include_bytes!("../assets/JetBrainsMono-Regular.ttf");

/// Parses a TrueType/OpenType font (or a single face from a collection).
pub fn load_font(bytes: &[u8], collection_index: u32) -> Result<Font> {
    let settings = FontSettings {
        collection_index,
        ..FontSettings::default()
    };
    Font::from_bytes(bytes, settings).map_err(|err| anyhow::anyhow!("failed to parse font: {err}"))
}

/// Baseline position inside a cell. The built-in 12px font on 14px lines sits
/// on a baseline 12px below the top of the cell, matching the reference style.
/// Larger line heights distribute the extra leading evenly above and below.
pub fn baseline_offset(font_size: f32, line_height: u32) -> f32 {
    font_size + (line_height as f32 - font_size * 14.0 / 12.0) / 2.0
}

#[derive(Debug)]
struct Glyph {
    bitmap: Vec<u8>,
    width: usize,
    height: usize,
    /// Bottom edge of the bitmap relative to the baseline (positive is up).
    ymin: i32,
}

/// Rasterized glyphs for every non-blank character in the ramp.
#[derive(Debug)]
pub struct GlyphAtlas {
    glyphs: HashMap<char, Glyph>,
    font_size: f32,
    cell_width: u32,
    line_height: u32,
}

impl GlyphAtlas {
    pub fn new(
        font: &Font,
        font_size: f32,
        cell_width: u32,
        line_height: u32,
        charset: &[char],
    ) -> Result<Self> {
        if font_size <= 0.0 || cell_width == 0 || line_height == 0 {
            bail!("font size, cell width and line height must all be positive");
        }
        let mut glyphs = HashMap::new();
        for &ch in charset {
            if ch == ' ' {
                continue;
            }
            if font.lookup_glyph_index(ch) == 0 {
                bail!(
                    "the selected font has no glyph for {ch:?}; choose another --charset or --font"
                );
            }
            let (metrics, bitmap) = font.rasterize(ch, font_size);
            glyphs.entry(ch).or_insert_with(|| Glyph {
                bitmap,
                width: metrics.width,
                height: metrics.height,
                ymin: metrics.ymin,
            });
        }
        Ok(Self {
            glyphs,
            font_size,
            cell_width,
            line_height,
        })
    }

    fn glyph(&self, ch: char) -> Option<&Glyph> {
        self.glyphs.get(&ch)
    }
}

/// Paints the character grid onto an RGBA canvas.
///
/// `margin` is the blank border on all four sides. The caller is responsible
/// for passing canvas dimensions that fit `margin * 2 + cols * cell_width` by
/// `margin * 2 + rows * line_height` (extra space simply stays background).
pub fn render_raster(
    art: &AsciiArt,
    atlas: &GlyphAtlas,
    canvas_width: u32,
    canvas_height: u32,
    margin: u32,
    background: Rgba,
) -> RgbaImage {
    let mut canvas = RgbaImage::from_pixel(
        canvas_width,
        canvas_height,
        Pixel([background.r, background.g, background.b, background.a]),
    );
    let cw = atlas.cell_width as i32;
    let lh = atlas.line_height as i32;
    let baseline = baseline_offset(atlas.font_size, atlas.line_height).round() as i32;
    let margin_i = margin as i32;

    for row in 0..art.rows() {
        for col in 0..art.cols() {
            let cell = art.cell(col, row);
            if cell.ch == ' ' || cell.fg.a == 0 {
                continue;
            }
            let Some(glyph) = atlas.glyph(cell.ch) else {
                continue;
            };
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }

            let cell_left = margin_i + col as i32 * cw;
            let cell_top = margin_i + row as i32 * lh;
            let glyph_left = cell_left + (cw - glyph.width as i32).div_euclid(2);
            let glyph_top = cell_top + baseline - (glyph.ymin + glyph.height as i32);

            for gy in 0..glyph.height {
                let y = glyph_top + gy as i32;
                if y < 0 || y >= canvas_height as i32 {
                    continue;
                }
                let bitmap_row = gy * glyph.width;
                for gx in 0..glyph.width {
                    let coverage = glyph.bitmap[bitmap_row + gx];
                    if coverage == 0 {
                        continue;
                    }
                    let x = glyph_left + gx as i32;
                    if x < 0 || x >= canvas_width as i32 {
                        continue;
                    }
                    let pixel = canvas.get_pixel_mut(x as u32, y as u32);
                    blend_glyph(pixel, cell.fg.with_coverage(coverage as f32 / 255.0));
                }
            }
        }
    }

    canvas
}

/// Source-over blends one premultiplied-by-coverage glyph pixel onto the canvas.
fn blend_glyph(dst: &mut Pixel<u8>, src: Rgba) {
    let sa = src.a as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }

    // Fast path: opaque glyph on an opaque background.
    if src.a == 255 && dst[3] == 255 {
        let inv = 1.0 - sa;
        dst[0] = (src.r as f32 * sa + dst[0] as f32 * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[1] = (src.g as f32 * sa + dst[1] as f32 * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[2] = (src.b as f32 * sa + dst[2] as f32 * inv)
            .round()
            .clamp(0.0, 255.0) as u8;
        return;
    }

    let blended = src.over(Rgba::new(dst[0], dst[1], dst[2], dst[3]));
    *dst = Pixel([blended.r, blended.g, blended.b, blended.a]);
}

/// Renders the art as a standalone SVG document. Each glyph is positioned
/// individually so the layout does not depend on the viewer's font metrics.
#[allow(clippy::too_many_arguments)]
pub fn render_svg(
    art: &AsciiArt,
    canvas_width: u32,
    canvas_height: u32,
    font_size: f32,
    cell_width: u32,
    line_height: u32,
    margin: u32,
    background: Rgba,
) -> String {
    let baseline = baseline_offset(font_size, line_height);
    let mut out = String::with_capacity(art.cells().len() * 70 + 512);

    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{canvas_width}\" height=\"{canvas_height}\" viewBox=\"0 0 {canvas_width} {canvas_height}\">"
    );
    if background.a > 0 {
        if background.a == 255 {
            let _ = writeln!(
                out,
                "  <rect width=\"100%\" height=\"100%\" fill=\"{}\"/>",
                background.to_hex()
            );
        } else {
            let _ = writeln!(
                out,
                "  <rect width=\"100%\" height=\"100%\" fill=\"{}\" fill-opacity=\"{:.3}\"/>",
                background.to_hex(),
                background.a as f32 / 255.0
            );
        }
    }
    let _ = writeln!(
        out,
        "  <style>text{{font-family:'JetBrains Mono','Fira Code','Cascadia Mono','DejaVu Sans Mono',monospace;font-size:{}px;font-weight:400}}</style>",
        fmt_num(font_size)
    );

    for row in 0..art.rows() {
        let y = fmt_num(margin as f32 + row as f32 * line_height as f32 + baseline);
        for col in 0..art.cols() {
            let cell = art.cell(col, row);
            if cell.ch == ' ' || cell.fg.a == 0 {
                continue;
            }
            let x = fmt_num(margin as f32 + (col as f32 + 0.5) * cell_width as f32);
            let escaped = escape_xml_char(cell.ch);
            if cell.fg.a == 255 {
                let _ = writeln!(
                    out,
                    "  <text x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" fill=\"{}\">{escaped}</text>",
                    cell.fg.to_hex()
                );
            } else {
                let _ = writeln!(
                    out,
                    "  <text x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" fill=\"{}\" fill-opacity=\"{:.3}\">{escaped}</text>",
                    cell.fg.to_hex(),
                    cell.fg.a as f32 / 255.0
                );
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

fn fmt_num(value: f32) -> String {
    if (value - value.round()).abs() < 0.0005 {
        format!("{}", value.round() as i64)
    } else {
        let text = format!("{value:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn escape_xml_char(ch: char) -> String {
    match ch {
        '&' => "&amp;".to_string(),
        '<' => "&lt;".to_string(),
        '>' => "&gt;".to_string(),
        '"' => "&quot;".to_string(),
        '\'' => "&apos;".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{image_to_ascii, AsciiCell, AsciiOptions, DEFAULT_RAMP};
    use image::Rgba as Px;

    fn white_art(cols: usize, rows: usize) -> AsciiArt {
        let cells = vec![
            AsciiCell {
                ch: '@',
                fg: Rgba::opaque(255, 255, 255)
            };
            cols * rows
        ];
        AsciiArt::new(cols, rows, cells)
    }

    #[test]
    fn embedded_font_parses_and_contains_the_default_ramp() {
        let font = load_font(EMBEDDED_FONT, 0).unwrap();
        let atlas = GlyphAtlas::new(
            &font,
            12.0,
            7,
            14,
            &DEFAULT_RAMP.chars().collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(atlas.glyph('@').is_some());
        assert!(atlas.glyph(' ').is_none());
    }

    #[test]
    fn missing_glyphs_produce_a_clear_error() {
        let font = load_font(EMBEDDED_FONT, 0).unwrap();
        // U+4E2D (中) is not part of JetBrains Mono.
        let err = GlyphAtlas::new(&font, 12.0, 7, 14, &['中']).unwrap_err();
        assert!(err.to_string().contains("no glyph"));
    }

    #[test]
    fn raster_canvas_has_expected_size_and_background() {
        let font = load_font(EMBEDDED_FONT, 0).unwrap();
        let atlas = GlyphAtlas::new(
            &font,
            12.0,
            7,
            14,
            &DEFAULT_RAMP.chars().collect::<Vec<_>>(),
        )
        .unwrap();
        let art = white_art(5, 3);
        let bg = Rgba::opaque(35, 38, 39);
        let canvas = render_raster(&art, &atlas, 2 + 5 * 7, 2 + 3 * 14, 1, bg);
        assert_eq!(canvas.dimensions(), (37, 44));
        // Top-left corner is untouched background.
        assert_eq!(canvas.get_pixel(0, 0).0, [35, 38, 39, 255]);
        // Some glyph ink must be present inside the first cell.
        let mut lit = 0;
        for y in 1..15 {
            for x in 1..8 {
                let p = canvas.get_pixel(x, y);
                if p[0] > 100 && p[1] > 100 && p[2] > 100 {
                    lit += 1;
                }
            }
        }
        assert!(lit > 5, "expected the '@' glyph to paint pixels, got {lit}");
    }

    #[test]
    fn transparent_background_leaves_blank_cells_transparent() {
        let font = load_font(EMBEDDED_FONT, 0).unwrap();
        let atlas = GlyphAtlas::new(
            &font,
            12.0,
            7,
            14,
            &DEFAULT_RAMP.chars().collect::<Vec<_>>(),
        )
        .unwrap();
        let art = AsciiArt::new(
            2,
            1,
            vec![
                AsciiCell {
                    ch: '@',
                    fg: Rgba::opaque(255, 0, 0),
                },
                AsciiCell {
                    ch: ' ',
                    fg: Rgba::new(0, 0, 0, 0),
                },
            ],
        );
        let canvas = render_raster(&art, &atlas, 2 + 14, 2 + 14, 1, Rgba::new(0, 0, 0, 0));
        // Right cell is created from background pixel blended with nothing.
        let p = canvas.get_pixel(10, 5);
        assert_eq!(p[3], 0);
        let any_ink = (0..16).any(|y| (0..8).any(|x| canvas.get_pixel(x, y)[3] > 0));
        assert!(any_ink);
    }

    #[test]
    fn raster_uses_sampled_colors_per_cell() {
        let font = load_font(EMBEDDED_FONT, 0).unwrap();
        let red = [255, 0, 0, 255];
        let blue = [80, 160, 255, 255];
        let mut img = RgbaImage::from_pixel(2, 1, Px(red));
        img.put_pixel(1, 0, Px(blue));
        let art = image_to_ascii(&img, &AsciiOptions::default());
        let atlas = GlyphAtlas::new(
            &font,
            12.0,
            7,
            14,
            &DEFAULT_RAMP.chars().collect::<Vec<_>>(),
        )
        .unwrap();
        let canvas = render_raster(&art, &atlas, 16, 16, 1, Rgba::opaque(0, 0, 0));
        let left_red = (0..16).any(|y| (0..8).any(|x| canvas.get_pixel(x, y)[0] > 150));
        let right_blue = (0..16).any(|y| (8..16).any(|x| canvas.get_pixel(x, y)[2] > 150));
        assert!(left_red);
        assert!(right_blue);
    }

    #[test]
    fn svg_is_well_formed_and_escapes_special_glyphs() {
        let art = AsciiArt::new(
            2,
            1,
            vec![
                AsciiCell {
                    ch: '<',
                    fg: Rgba::opaque(255, 255, 255),
                },
                AsciiCell {
                    ch: '&',
                    fg: Rgba::opaque(255, 255, 255),
                },
            ],
        );
        let svg = render_svg(&art, 16, 16, 12.0, 7, 14, 1, Rgba::opaque(35, 38, 39));
        assert!(svg.contains("viewBox=\"0 0 16 16\""));
        assert!(svg.contains("&lt;"));
        assert!(svg.contains("&amp;"));
        assert!(svg.contains("fill=\"#232627\""));
        assert!(svg.ends_with("</svg>\n"));
    }

    #[test]
    fn svg_skips_blank_cells_and_transparent_background_rects() {
        let art = AsciiArt::new(
            2,
            1,
            vec![
                AsciiCell {
                    ch: ' ',
                    fg: Rgba::new(0, 0, 0, 0),
                },
                AsciiCell {
                    ch: '@',
                    fg: Rgba::new(255, 0, 0, 128),
                },
            ],
        );
        let svg = render_svg(&art, 16, 16, 12.0, 7, 14, 1, Rgba::new(0, 0, 0, 0));
        assert!(!svg.contains("<rect"));
        assert_eq!(svg.matches("<text").count(), 1);
        assert!(svg.contains("fill-opacity=\"0.502\""));
    }
}
