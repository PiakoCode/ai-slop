//! File encoders for raster images and text outputs.

use anyhow::{Context, Result};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, RgbaImage};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Raster formats this tool can write. (Input decoding supports many more.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
}

impl ImageFormat {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::WebP),
            _ => None,
        }
    }
}

/// Encodes `canvas` into `path`. PNG is compressed losslessly, JPEG uses
/// `quality` (1-100), and WebP is written losslessly (the pure-Rust encoder
/// bundled with `image` has no lossy mode).
pub fn save_raster(
    canvas: &RgbaImage,
    path: &Path,
    format: ImageFormat,
    quality: u8,
) -> Result<()> {
    let file = File::create(path)
        .with_context(|| format!("cannot create output file '{}'", path.display()))?;
    let mut writer = BufWriter::new(file);
    let (width, height) = canvas.dimensions();

    let encode_result = match format {
        ImageFormat::Png => {
            PngEncoder::new_with_quality(&mut writer, CompressionType::Best, FilterType::Adaptive)
                .write_image(canvas.as_raw(), width, height, ExtendedColorType::Rgba8)
        }
        ImageFormat::Jpeg => {
            let rgb = DynamicImage::ImageRgba8(canvas.clone()).to_rgb8();
            JpegEncoder::new_with_quality(&mut writer, quality).encode_image(&rgb)
        }
        ImageFormat::WebP => WebPEncoder::new_lossless(&mut writer).encode(
            canvas.as_raw(),
            width,
            height,
            ExtendedColorType::Rgba8,
        ),
    };

    encode_result.with_context(|| format!("failed to encode '{}'", path.display()))?;
    writer
        .flush()
        .with_context(|| format!("failed to write '{}'", path.display()))?;
    Ok(())
}

/// Writes UTF-8 text (plain text or ANSI sequences) to a file.
pub fn save_text(content: &str, path: &Path) -> Result<()> {
    let mut file = File::create(path)
        .with_context(|| format!("cannot create output file '{}'", path.display()))?;
    file.write_all(content.as_bytes())
        .with_context(|| format!("failed to write '{}'", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba as Pixel, RgbaImage};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch_path(name: &str) -> std::path::PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("img2ascii_output_{unique}_{name}"))
    }

    fn sample_canvas() -> RgbaImage {
        let mut canvas = RgbaImage::from_pixel(24, 16, Pixel([35, 38, 39, 255]));
        canvas.put_pixel(3, 4, Pixel([255, 0, 0, 255]));
        canvas
    }

    #[test]
    fn extensions_map_to_formats() {
        assert_eq!(ImageFormat::from_extension("PNG"), Some(ImageFormat::Png));
        assert_eq!(ImageFormat::from_extension("jpeg"), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::from_extension("webp"), Some(ImageFormat::WebP));
        assert_eq!(ImageFormat::from_extension("txt"), None);
        assert_eq!(ImageFormat::from_extension("gif"), None);
    }

    #[test]
    fn png_round_trips_pixels() {
        let path = scratch_path("roundtrip.png");
        let canvas = sample_canvas();
        save_raster(&canvas, &path, ImageFormat::Png, 92).unwrap();
        let decoded = image::open(&path).unwrap().to_rgba8();
        assert_eq!(decoded, canvas);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn jpeg_and_webp_outputs_are_readable_images() {
        let canvas = sample_canvas();
        for (name, format) in [
            ("out.jpg", ImageFormat::Jpeg),
            ("out.webp", ImageFormat::WebP),
        ] {
            let path = scratch_path(name);
            save_raster(&canvas, &path, format, 90).unwrap();
            let decoded = image::open(&path).unwrap().to_rgba8();
            assert_eq!(decoded.dimensions(), (24, 16));
            assert!(decoded.get_pixel(3, 4)[0] > 200);
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn text_is_written_as_utf8() {
        let path = scratch_path("art.txt");
        save_text("hello\n世界\n", &path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello\n世界\n");
        fs::remove_file(path).unwrap();
    }
}
