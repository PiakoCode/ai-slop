//! img2ascii turns pictures into colored ASCII art.
//!
//! The crate is split into small pieces that can also be used as a library:
//!
//! * [`convert`] samples an image and maps each cell to a character and color.
//! * [`render`] paints that grid to an RGBA raster or an SVG document.
//! * [`output`] writes PNG, JPEG, WebP and text files.
//! * [`color`] parses CSS-style colors and performs alpha compositing.
//! * [`cli`] defines the command-line front end.

pub mod cli;
pub mod color;
pub mod convert;
pub mod output;
pub mod render;

use crate::cli::Cli;
use crate::color::parse_color;
use crate::convert::{image_to_ascii, sample_image, AsciiArt, AsciiOptions};
use crate::output::{save_raster, save_text, ImageFormat};
use crate::render::{load_font, render_raster, render_svg, GlyphAtlas, EMBEDDED_FONT};
use anyhow::{anyhow, bail, Context, Result};
use image::{ImageReader, RgbaImage};
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

const DEFAULT_IMAGE_WIDTH: u32 = 1920;
const DEFAULT_TEXT_COLUMNS: u32 = 120;
const MAX_CANVAS_SIDE: u32 = 32_768;
const MAX_CANVAS_PIXELS: u64 = 64_000_000;
const MAX_GRID_CELLS: u64 = 2_000_000;
const MAX_TEXT_CELLS: u64 = 20_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Raster(ImageFormat),
    Svg,
    Plain,
    Ansi,
}

impl OutputFormat {
    fn is_image_like(self) -> bool {
        matches!(self, Self::Raster(_) | Self::Svg)
    }
}

/// Executes one conversion as described by the parsed command line.
pub fn run(cli: &Cli) -> Result<()> {
    cli.validate()?;
    let (format, output_path, to_stdout) = resolve_output(cli)?;

    let src = load_image(&cli.input)?;
    let background = parse_color(&cli.background)?;
    let foreground = cli
        .foreground
        .as_deref()
        .map(parse_color)
        .transpose()
        .context("invalid --foreground")?;
    let options = AsciiOptions {
        charset: cli.charset.chars().collect(),
        invert: cli.invert,
        dither: cli.dither,
        contrast: cli.contrast,
        brightness: cli.brightness,
        gamma: cli.gamma,
        saturation: cli.saturation,
        foreground,
    };

    if format.is_image_like() {
        let (cell_width, line_height) = cell_geometry(cli);
        let (cols, rows) =
            resolve_image_grid(src.width(), src.height(), cli, cell_width, line_height)?;
        let canvas_width = cols
            .checked_mul(cell_width)
            .and_then(|value| value.checked_add(cli.margin * 2))
            .ok_or_else(|| anyhow!("output dimensions overflow"))?;
        let canvas_height = rows
            .checked_mul(line_height)
            .and_then(|value| value.checked_add(cli.margin * 2))
            .ok_or_else(|| anyhow!("output dimensions overflow"))?;
        guard_canvas(canvas_width, canvas_height, cols as u64 * rows as u64)?;

        let sampled = sample_image(&src, cols, rows);
        let art = image_to_ascii(&sampled, &options);
        let path = output_path.expect("file outputs always have a path");

        match format {
            OutputFormat::Svg => {
                let svg = render_svg(
                    &art,
                    canvas_width,
                    canvas_height,
                    cli.font_size,
                    cell_width,
                    line_height,
                    cli.margin,
                    background,
                );
                save_text(&svg, &path)?;
            }
            OutputFormat::Raster(image_format) => {
                let font_bytes = read_font(cli)?;
                let font = load_font(&font_bytes, cli.font_index)?;
                let atlas = GlyphAtlas::new(
                    &font,
                    cli.font_size,
                    cell_width,
                    line_height,
                    &options.charset,
                )?;
                let canvas = render_raster(
                    &art,
                    &atlas,
                    canvas_width,
                    canvas_height,
                    cli.margin,
                    background,
                );
                save_raster(&canvas, &path, image_format, cli.quality)?;
            }
            _ => unreachable!("text formats are handled below"),
        }

        if !cli.quiet {
            eprintln!(
                "Wrote {} ({}x{} px, {}x{} characters)",
                path.display(),
                canvas_width,
                canvas_height,
                cols,
                rows
            );
        }
        return Ok(());
    }

    // Text and ANSI output.
    let cols = resolve_text_columns(cli, to_stdout)?;
    let rows = natural_rows(cols, src.width(), src.height(), 1, 2)?;
    if cols as u64 * rows as u64 > MAX_TEXT_CELLS {
        bail!(
            "text output would be too large ({}x{} characters); reduce --cols/--width",
            cols,
            rows
        );
    }
    let sampled = sample_image(&src, cols, rows);
    let art = image_to_ascii(&sampled, &options);
    let content = match format {
        OutputFormat::Plain => art.to_plain_text(),
        OutputFormat::Ansi => art.to_ansi(),
        _ => unreachable!("image formats returned earlier"),
    };

    if let Some(path) = output_path {
        save_text(&content, &path)?;
        if !cli.quiet {
            eprintln!("Wrote {} ({}x{} characters)", path.display(), cols, rows);
        }
    } else {
        let mut stdout = io::stdout().lock();
        stdout.write_all(content.as_bytes())?;
        stdout.flush()?;
    }
    Ok(())
}

fn load_image(path: &Path) -> Result<RgbaImage> {
    let reader = ImageReader::open(path)
        .with_context(|| format!("cannot open input image '{}'", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("cannot inspect input image '{}'", path.display()))?;
    let image = reader
        .decode()
        .with_context(|| format!("failed to decode image '{}'", path.display()))?;
    Ok(image.to_rgba8())
}

fn resolve_output(cli: &Cli) -> Result<(OutputFormat, Option<PathBuf>, bool)> {
    let output_is_dash = cli
        .output
        .as_ref()
        .is_some_and(|path| path.as_os_str() == "-");
    let to_stdout = cli.stdout || output_is_dash;

    if to_stdout {
        let is_terminal = io::stdout().is_terminal();
        let no_color = std::env::var_os("NO_COLOR").is_some();
        let format = if is_terminal && !no_color {
            OutputFormat::Ansi
        } else {
            OutputFormat::Plain
        };
        return Ok((format, None, true));
    }

    let path = match &cli.output {
        Some(path) => path.clone(),
        None => default_output_path(&cli.input)?,
    };
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let format = match extension.as_str() {
        "svg" => OutputFormat::Svg,
        "txt" | "text" => OutputFormat::Plain,
        "ansi" | "ans" => OutputFormat::Ansi,
        _ => match ImageFormat::from_extension(&extension) {
            Some(image_format) => OutputFormat::Raster(image_format),
            None => bail!(
                "unsupported output extension '.{}' for '{}'; use .png, .jpg, .jpeg, \
                 .webp, .svg, .txt or .ansi",
                extension,
                path.display()
            ),
        },
    };
    Ok((format, Some(path), false))
}

fn default_output_path(input: &Path) -> Result<PathBuf> {
    let stem = input
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .ok_or_else(|| {
            anyhow!(
                "cannot derive an output name from '{}'; pass --output",
                input.display()
            )
        })?;
    Ok(PathBuf::from(format!("{stem}_ascii.png")))
}

fn read_font(cli: &Cli) -> Result<Vec<u8>> {
    match &cli.font {
        Some(path) => {
            fs::read(path).with_context(|| format!("cannot read font file '{}'", path.display()))
        }
        None => Ok(EMBEDDED_FONT.to_vec()),
    }
}

fn cell_geometry(cli: &Cli) -> (u32, u32) {
    let font_size = cli.font_size;
    let cell_width = cli
        .cell_width
        .unwrap_or_else(|| ((font_size * 7.0 / 12.0).round() as u32).max(1));
    let line_height = cli
        .line_height
        .unwrap_or_else(|| ((font_size * 14.0 / 12.0).round() as u32).max(1));
    (cell_width, line_height)
}

fn columns_for_width(width: u32, margin: u32, cell_width: u32) -> Result<u32> {
    let border = margin.saturating_mul(2);
    let minimum = border.saturating_add(cell_width);
    if width < minimum {
        bail!(
            "--width {width} is too small: margins ({border}px total) plus one \
             {cell_width}px cell need at least {minimum}px"
        );
    }
    let cols = (width - border) / cell_width;
    if cols == 0 {
        bail!("--width {width} is too small for a single column");
    }
    if cols > 20_000 {
        bail!("the requested width would produce {cols} columns (maximum 20000)");
    }
    Ok(cols)
}

fn rows_for_height(height: u32, margin: u32, line_height: u32) -> Result<u32> {
    let border = margin.saturating_mul(2);
    let minimum = border.saturating_add(line_height);
    if height < minimum {
        bail!(
            "--height {height} is too small: margins ({border}px total) plus one \
             {line_height}px line need at least {minimum}px"
        );
    }
    let rows = (height - border) / line_height;
    if rows == 0 {
        bail!("--height {height} is too small for a single row");
    }
    if rows > 40_000 {
        bail!("the requested height would produce {rows} rows (maximum 40000)");
    }
    Ok(rows)
}

/// Number of rows whose cells keep the source aspect ratio.
fn natural_rows(
    cols: u32,
    src_width: u32,
    src_height: u32,
    cell_width: u32,
    line_height: u32,
) -> Result<u32> {
    let value = cols as f64
        * (src_height as f64 / src_width as f64)
        * (cell_width as f64 / line_height as f64);
    let rows = value.round();
    if !rows.is_finite() || rows > 40_000.0 {
        bail!(
            "the artwork would need about {:.0} rows, which is too tall; \
             use fewer columns or a wider image",
            value
        );
    }
    Ok((rows as u32).max(1))
}

/// Number of columns whose cells keep the source aspect ratio.
fn natural_cols(
    rows: u32,
    src_width: u32,
    src_height: u32,
    cell_width: u32,
    line_height: u32,
) -> Result<u32> {
    let value = rows as f64
        * (src_width as f64 / src_height as f64)
        * (line_height as f64 / cell_width as f64);
    let cols = value.round();
    if !cols.is_finite() || cols > 20_000.0 {
        bail!(
            "the artwork would need about {:.0} columns, which is too wide; \
             use fewer rows or a taller image",
            value
        );
    }
    Ok((cols as u32).max(1))
}

fn resolve_image_grid(
    src_width: u32,
    src_height: u32,
    cli: &Cli,
    cell_width: u32,
    line_height: u32,
) -> Result<(u32, u32)> {
    if let Some(cols) = cli.cols {
        let rows = natural_rows(cols, src_width, src_height, cell_width, line_height)?;
        return Ok((cols, rows));
    }

    match (cli.width, cli.height) {
        (width, None) => {
            let cols =
                columns_for_width(width.unwrap_or(DEFAULT_IMAGE_WIDTH), cli.margin, cell_width)?;
            let rows = natural_rows(cols, src_width, src_height, cell_width, line_height)?;
            Ok((cols, rows))
        }
        (None, Some(height)) => {
            let rows = rows_for_height(height, cli.margin, line_height)?;
            let cols = natural_cols(rows, src_width, src_height, cell_width, line_height)?;
            Ok((cols, rows))
        }
        (Some(width), Some(height)) => {
            let max_cols = columns_for_width(width, cli.margin, cell_width)?;
            let max_rows = rows_for_height(height, cli.margin, line_height)?;
            let mut cols = max_cols;
            let mut rows = natural_rows(cols, src_width, src_height, cell_width, line_height)?;
            if rows > max_rows {
                // Height is the tighter constraint: shrink the rows to fit,
                // then recompute columns from the aspect ratio.
                rows = max_rows;
                cols = natural_cols(rows, src_width, src_height, cell_width, line_height)?
                    .min(max_cols);
            }
            Ok((cols, rows))
        }
    }
}

fn resolve_text_columns(cli: &Cli, to_stdout: bool) -> Result<u32> {
    if cli.height.is_some() {
        bail!("--height only applies to image and SVG output; use --cols or --width for text");
    }
    if let Some(cols) = cli.cols {
        return Ok(cols);
    }
    if let Some(width) = cli.width {
        return Ok(width);
    }
    if to_stdout {
        let detected = terminal_size::terminal_size().map(|(w, _)| w.0 as u32);
        return Ok(detected
            .map(|width| width.saturating_sub(1).clamp(20, 400))
            .unwrap_or(DEFAULT_TEXT_COLUMNS));
    }
    Ok(DEFAULT_TEXT_COLUMNS)
}

fn guard_canvas(width: u32, height: u32, cells: u64) -> Result<()> {
    if width == 0 || height == 0 {
        bail!("output canvas must not be empty");
    }
    if width > MAX_CANVAS_SIDE || height > MAX_CANVAS_SIDE {
        bail!(
            "output canvas {width}x{height} exceeds the {MAX_CANVAS_SIDE}px side limit; \
             reduce --width/--height/--cols"
        );
    }
    if width as u64 * height as u64 > MAX_CANVAS_PIXELS {
        bail!(
            "output canvas {width}x{height} is too large (max {} megapixels)",
            MAX_CANVAS_PIXELS / 1_000_000
        );
    }
    if cells > MAX_GRID_CELLS {
        bail!(
            "character grid of {cells} cells is too large (maximum {MAX_GRID_CELLS}); \
             reduce the output size"
        );
    }
    Ok(())
}

/// Convenience helper for library users: convert an in-memory image to an
/// [`AsciiArt`] grid without going through files or the command line.
pub fn convert_image(source: &RgbaImage, cols: u32, rows: u32, options: &AsciiOptions) -> AsciiArt {
    let sampled = sample_image(source, cols, rows);
    image_to_ascii(&sampled, options)
}
