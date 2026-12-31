use crate::Raster;
use anyhow::{Context, Result, ensure};
use image::{
    DynamicImage, ImageDecoder, ImageReader, Limits, imageops::FilterType, metadata::Orientation,
};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub width: u32,
    pub height: u32,
    pub fit_width: bool,
}

impl Target {
    /// Fits an oriented source inside the target, using only width in fit-width mode.
    /// A zero target bound counts as one pixel. An empty source gives (0, 0).
    pub fn dimensions(self, source: (u32, u32)) -> (u32, u32) {
        let (width, height) = source;
        if width == 0 || height == 0 {
            return (0, 0);
        }

        let max_width = self.width.clamp(1, width);
        let max_height = if self.fit_width {
            height
        } else {
            self.height.clamp(1, height)
        };
        let height_at_max_width = u64::from(height) * u64::from(max_width);
        let width_at_max_height = u64::from(width) * u64::from(max_height);
        if height_at_max_width <= width_at_max_height {
            (max_width, rounded_dimension(height_at_max_width, width))
        } else {
            (rounded_dimension(width_at_max_height, height), max_height)
        }
    }
}

fn rounded_dimension(numerator: u64, denominator: u32) -> u32 {
    let denominator = u64::from(denominator);
    ((numerator + denominator / 2) / denominator).max(1) as u32
}

/// Decodes a page and keeps the source dimensions in its display orientation.
pub fn decode(bytes: Vec<u8>, target: Target) -> Result<Raster> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(320 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("无法识别图片")?;
    let (width, height) = decoder.dimensions();
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 40_000_000,
        "图片尺寸超限"
    );
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let swaps_axes = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let source = if swaps_axes {
        (height, width)
    } else {
        (width, height)
    };
    let (target_width, target_height) = target.dimensions(source);
    let resize_dimensions = if swaps_axes {
        (target_height, target_width)
    } else {
        (target_width, target_height)
    };

    let page = DynamicImage::from_decoder(decoder).context("图片解码失败")?;
    let mut page = shrink(page, resize_dimensions);
    page.apply_orientation(orientation);
    Ok(Raster {
        source,
        pixels: page.into_rgba8(),
    })
}

fn shrink(mut page: DynamicImage, (width, height): (u32, u32)) -> DynamicImage {
    if (page.width(), page.height()) == (width, height) {
        return page;
    }

    // Average large reductions in the source's pixel format, keeping up to twice the
    // final resolution for the triangle filter. Bound each pass's sample count so
    // the thumbnail filter's integer accumulators also handle 16-bit pixels.
    while page.width() / width >= 4 || page.height() / height >= 4 {
        let next_width = page.width().div_ceil(8).max((2 * width).min(page.width()));
        let next_height = page
            .height()
            .div_ceil(8)
            .max((2 * height).min(page.height()));
        page = page.thumbnail_exact(next_width, next_height);
    }
    page.resize_exact(width, height, FilterType::Triangle)
}

#[cfg(test)]
mod tests {
    use super::{Target, decode};
    use image::{ExtendedColorType, GrayImage, ImageEncoder, Luma, Rgba, codecs::png::PngEncoder};

    #[test]
    fn fits_either_axis_and_rounds_to_the_nearest_pixel() {
        let target = Target {
            width: 100,
            height: 80,
            fit_width: false,
        };
        assert_eq!(target.dimensions((120, 320)), (30, 80));
        assert_eq!(target.dimensions((200, 125)), (100, 63));
        assert_eq!(target.dimensions((60, 70)), (60, 70));
        assert_eq!(target.dimensions((30, 160)), (15, 80));
    }

    #[test]
    fn width_mode_ignores_target_height_and_preserves_short_pages() {
        let target = Target {
            width: 100,
            height: 80,
            fit_width: true,
        };
        assert_eq!(target.dimensions((120, 320)), (100, 267));
        assert_eq!(target.dimensions((60, 120)), (60, 120));
        assert_eq!(target.dimensions((120, 20)), (100, 17));
    }

    #[test]
    fn dimensions_handle_zero_limits_and_u32_extremes() {
        let min = Target {
            width: 0,
            height: 0,
            fit_width: false,
        };
        assert_eq!(min.dimensions((1, u32::MAX)), (1, 1));
        assert_eq!(min.dimensions((u32::MAX, 1)), (1, 1));
        assert_eq!(min.dimensions((0, 10)), (0, 0));
        assert_eq!(
            Target {
                fit_width: true,
                ..min
            }
            .dimensions((1, u32::MAX)),
            (1, u32::MAX)
        );

        let max = u32::MAX;
        let target = Target {
            width: max - 1,
            height: max - 2,
            fit_width: false,
        };
        assert_eq!(target.dimensions((max, max)), (max - 2, max - 2));
    }

    #[test]
    fn decodes_a_large_reduction_to_rgba_and_retains_source_size() {
        let source = GrayImage::from_fn(128, 256, |x, y| Luma([((x + y) % 2 * 255) as u8]));
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(source.as_raw(), 128, 256, ExtendedColorType::L8)
            .unwrap();

        let raster = decode(
            bytes,
            Target {
                width: 4,
                height: 4,
                fit_width: true,
            },
        )
        .unwrap();

        assert_eq!(raster.source, (128, 256));
        assert_eq!(raster.pixels.dimensions(), (4, 8));
        assert!(
            raster
                .pixels
                .pixels()
                .all(|&p| p == Rgba([128, 128, 128, 255]))
        );
    }

    #[test]
    fn applies_exif_rotation_and_sizes_using_the_rotated_aspect_ratio() {
        // Little-endian TIFF with a single EXIF orientation tag set to 6 (90° clockwise).
        let exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut bytes = Vec::new();
        let mut encoder = PngEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif.to_vec()).unwrap();
        let pixels = [[255, 0, 0, 128].repeat(4), [0, 255, 0, 128].repeat(4)].concat();
        encoder
            .write_image(&pixels, 2, 4, ExtendedColorType::Rgba8)
            .unwrap();

        let raster = decode(
            bytes,
            Target {
                width: 2,
                height: 1,
                fit_width: false,
            },
        )
        .unwrap();

        assert_eq!(raster.source, (4, 2));
        assert_eq!(raster.pixels.dimensions(), (2, 1));
        let left = raster.pixels.get_pixel(0, 0).0;
        let right = raster.pixels.get_pixel(1, 0).0;
        assert!(left[1] > left[0] && right[0] > right[1]);
        assert_eq!((left[3], right[3]), (128, 128));
    }

    #[test]
    fn rejects_invalid_input_and_oversized_source_headers() {
        let target = Target {
            width: 1,
            height: 1,
            fit_width: false,
        };
        assert_eq!(
            decode(b"bad".to_vec(), target).err().unwrap().to_string(),
            "无法识别图片"
        );

        let mut bytes = Vec::new();
        image::codecs::bmp::BmpEncoder::new(&mut bytes)
            .encode(&[255, 255, 255], 1, 1, ExtendedColorType::Rgb8)
            .unwrap();
        // Replace the DIB dimensions. No large pixel allocation is needed for this fixture.
        bytes[18..22].copy_from_slice(&8_000u32.to_le_bytes());
        bytes[22..26].copy_from_slice(&6_000u32.to_le_bytes());
        assert_eq!(
            decode(bytes, target).err().unwrap().to_string(),
            "图片尺寸超限"
        );
    }
}
