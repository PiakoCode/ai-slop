pub mod book;
pub mod cache;
pub mod layout;
pub mod scale;

/// Oriented source size and a display-sized copy of the same page.
pub struct Raster {
    pub source: (u32, u32),
    pub pixels: image::RgbaImage,
}
