//! Finding audio files and reading their tags.

use lofty::picture::{Picture, PictureType};
use lofty::prelude::*;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Extensions melodic hands to the player. The list is deliberately generous: mpv decodes many
/// containers beyond the MP3/FLAC/WAV core.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "wave", "ogg", "oga", "opus", "m4a", "m4b", "mp4", "aac", "wma", "ape",
    "wv", "mka", "aiff", "aif", "dsf", "dff",
];

/// Where a track's cover art comes from. The image bytes are loaded lazily when the track starts
/// playing, so scanning a large library does not keep every cover in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoverSource {
    /// A picture embedded in the audio file's tag (prefers the front cover).
    Embedded,
    /// A cover image file in the track's folder or one of its parent folders.
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverArt {
    pub bytes: Vec<u8>,
    pub mime: String,
}

impl CoverArt {
    pub fn extension(&self) -> &'static str {
        match self.mime.as_str() {
            "image/jpeg" | "image/jpg" => "jpg",
            "image/png" => "png",
            "image/webp" => "webp",
            "image/gif" => "gif",
            _ => "img",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<Duration>,
    pub format: String,
    pub track_no: Option<u32>,
    pub cover: Option<CoverSource>,
}

impl Track {
    pub fn duration_secs(&self) -> f64 {
        self.duration.map_or(0.0, |duration| duration.as_secs_f64())
    }

    pub fn artist_or_unknown(&self) -> &str {
        self.artist.as_deref().unwrap_or("Unknown Artist")
    }

    pub fn album_or_unknown(&self) -> &str {
        self.album.as_deref().unwrap_or("Unknown Album")
    }

    /// Precomputed lowercase search text across the fields shown in the library.
    pub fn search_text(&self) -> String {
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut text = String::with_capacity(
            self.title.len()
                + self.artist.as_ref().map_or(0, String::len)
                + self.album.as_ref().map_or(0, String::len)
                + self.format.len()
                + stem.len()
                + 4,
        );
        for value in [
            self.title.to_lowercase(),
            self.artist
                .as_ref()
                .map(|v| v.to_lowercase())
                .unwrap_or_default(),
            self.album
                .as_ref()
                .map(|v| v.to_lowercase())
                .unwrap_or_default(),
            self.format.to_lowercase(),
            stem,
        ] {
            text.push_str(&value);
            text.push('\n');
        }
        text
    }

    /// Case-insensitive search across the fields shown in the library.
    pub fn matches(&self, lowercase_term: &str) -> bool {
        let term = lowercase_term.trim();
        if term.is_empty() {
            return true;
        }
        self.search_text().contains(term)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    pub root: PathBuf,
    pub tracks: Vec<Track>,
    pub single_file: bool,
}

#[derive(Debug)]
pub enum LibraryError {
    NotFound(PathBuf),
    NotFileOrDirectory(PathBuf),
    UnsupportedFormat {
        path: PathBuf,
        extension: String,
    },
    NoAudioFiles(PathBuf),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for LibraryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(path) => write!(formatter, "path does not exist: {}", path.display()),
            Self::NotFileOrDirectory(path) => {
                write!(formatter, "not a file or directory: {}", path.display())
            }
            Self::UnsupportedFormat { path, extension } => write!(
                formatter,
                "unsupported audio format '.{extension}' for {}\nsupported formats: {}",
                path.display(),
                SUPPORTED_EXTENSIONS.join(", ")
            ),
            Self::NoAudioFiles(path) => {
                write!(
                    formatter,
                    "no supported audio files found in {}",
                    path.display()
                )
            }
            Self::Io { path, source } => {
                write!(formatter, "cannot read {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub fn is_supported_audio(path: &Path) -> bool {
    extension(path).is_some_and(|ext| SUPPORTED_EXTENSIONS.contains(&ext.as_str()))
}

pub fn extension(path: &Path) -> Option<String> {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
}

/// Validated audio file list ready to be read on a background thread.
#[derive(Clone, Debug)]
pub struct LibraryPrepare {
    pub root: PathBuf,
    pub single_file: bool,
    pub files: Vec<PathBuf>,
}

/// Validate `path` and collect/sort its audio files quickly, without reading any tags or covers.
pub fn prepare(path: &Path) -> Result<LibraryPrepare, LibraryError> {
    let metadata = fs::metadata(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => LibraryError::NotFound(path.to_path_buf()),
        _ => LibraryError::Io {
            path: path.to_path_buf(),
            source: error,
        },
    })?;
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    if metadata.is_file() {
        if !is_supported_audio(&canonical) {
            return Err(LibraryError::UnsupportedFormat {
                path: path.to_path_buf(),
                extension: extension(path).unwrap_or_else(|| "unknown".to_string()),
            });
        }
        let root = canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        return Ok(LibraryPrepare {
            root,
            single_file: true,
            files: vec![canonical],
        });
    }

    if !metadata.is_dir() {
        return Err(LibraryError::NotFileOrDirectory(path.to_path_buf()));
    }

    let mut files = Vec::new();
    collect_files(&canonical, &mut files)?;
    files.sort_by(|left, right| {
        let left_key = left
            .strip_prefix(&canonical)
            .unwrap_or(left)
            .to_string_lossy()
            .to_lowercase();
        let right_key = right
            .strip_prefix(&canonical)
            .unwrap_or(right)
            .to_string_lossy()
            .to_lowercase();
        natural_cmp(&left_key, &right_key)
    });
    if files.is_empty() {
        return Err(LibraryError::NoAudioFiles(path.to_path_buf()));
    }
    Ok(LibraryPrepare {
        root: canonical,
        single_file: false,
        files,
    })
}

/// Minimal filename-based tracks shown immediately while tag scanning runs in the background.
pub fn placeholder_tracks(prepared: &LibraryPrepare) -> Vec<Track> {
    prepared
        .files
        .iter()
        .map(|file| Track {
            path: file.clone(),
            title: fallback_title(file),
            artist: None,
            album: None,
            duration: None,
            format: format_label(file),
            track_no: None,
            cover: None,
        })
        .collect()
}

/// Read tags and cover sources for all prepared files. Runs safely on a worker thread.
pub fn load_prepared(prepared: LibraryPrepare) -> Vec<Track> {
    let mut cover_cache = HashMap::new();
    prepared
        .files
        .iter()
        .map(|file| read_track(file, &prepared.root, &mut cover_cache))
        .collect()
}

pub fn load(path: &Path) -> Result<Library, LibraryError> {
    let prepared = prepare(path)?;
    let root = prepared.root.clone();
    let single_file = prepared.single_file;
    let tracks = load_prepared(prepared);
    if tracks.is_empty() {
        return Err(LibraryError::NoAudioFiles(path.to_path_buf()));
    }
    Ok(Library {
        root,
        tracks,
        single_file,
    })
}

fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), LibraryError> {
    let entries = fs::read_dir(directory).map_err(|source| LibraryError::Io {
        path: directory.to_path_buf(),
        source,
    })?;

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let name = entry.file_name();
        // Hidden files and folders are skipped, the same convention music library tools use.
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        // Symlinks are skipped so recursive scans cannot cycle.
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            // An unreadable subfolder should not hide the rest of the library.
            let _ = collect_files(&path, files);
        } else if file_type.is_file() && is_supported_audio(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn read_track(
    path: &Path,
    library_root: &Path,
    folder_covers: &mut HashMap<PathBuf, Option<PathBuf>>,
) -> Track {
    let mut title = None;
    let mut artist = None;
    let mut album = None;
    let mut duration = None;
    let mut track_no = None;
    let mut cover = None;

    if let Ok(tagged) = lofty::read_from_path(path) {
        let properties = tagged.properties();
        if properties.duration() > Duration::ZERO {
            duration = Some(properties.duration());
        }
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            title = clean_tag(tag.title().as_deref());
            artist = clean_tag(tag.artist().as_deref());
            album = clean_tag(tag.album().as_deref());
            track_no = tag.track();
            if choose_picture(tag).is_some() {
                cover = Some(CoverSource::Embedded);
            }
        }
    }

    if cover.is_none() {
        let directory = path.parent().unwrap_or(library_root);
        cover = find_folder_cover(directory, library_root, folder_covers).map(CoverSource::File);
    }

    Track {
        path: path.to_path_buf(),
        title: title.unwrap_or_else(|| fallback_title(path)),
        artist,
        album,
        duration,
        format: format_label(path),
        track_no,
        cover,
    }
}

fn choose_picture(tag: &lofty::tag::Tag) -> Option<&Picture> {
    tag.get_picture_type(PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
}

/// Cover art filenames recognised inside a folder, in priority order.
const COVER_BASENAMES: &[&str] = &[
    "cover",
    "folder",
    "front",
    "album",
    "albumart",
    "album_art",
    "thumb",
];
const COVER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif"];

fn folder_cover_in_dir(directory: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(directory).ok()?;
    let mut candidates: Vec<(usize, usize, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(file_extension) = extension(&path) else {
            continue;
        };
        let Some(extension_rank) = COVER_EXTENSIONS
            .iter()
            .position(|candidate| *candidate == file_extension)
        else {
            continue;
        };
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let Some(name_rank) = COVER_BASENAMES.iter().position(|name| *name == stem) else {
            continue;
        };
        candidates.push((name_rank, extension_rank, path));
    }
    candidates.sort_by_key(|(name_rank, extension_rank, _)| (*name_rank, *extension_rank));
    candidates.into_iter().next().map(|(_, _, path)| path)
}

/// Look for a cover in the track's folder, then in its ancestors up to the library root.
fn find_folder_cover(
    directory: &Path,
    library_root: &Path,
    cache: &mut HashMap<PathBuf, Option<PathBuf>>,
) -> Option<PathBuf> {
    if let Some(cached) = cache.get(directory) {
        return cached.clone();
    }
    let mut answer = None;
    let mut current = Some(directory);
    while let Some(candidate) = current {
        if candidate != directory
            && let Some(cached) = cache.get(candidate)
        {
            answer = cached.clone();
            break;
        }
        if let Some(found) = folder_cover_in_dir(candidate) {
            answer = Some(found);
            break;
        }
        if candidate == library_root {
            break;
        }
        current = candidate
            .parent()
            .filter(|parent| parent.starts_with(library_root));
    }
    cache.insert(directory.to_path_buf(), answer.clone());
    answer
}

/// Load the cover bytes for a track. Returns `None` when no cover was found or the image data is
/// empty; the caller still has to validate that the image decodes.
pub fn load_cover(track: &Track) -> Option<CoverArt> {
    match track.cover.as_ref()? {
        CoverSource::File(path) => {
            let bytes = fs::read(path).ok()?;
            if bytes.is_empty() {
                return None;
            }
            let fallback = mime_for_path(path).unwrap_or("application/octet-stream");
            Some(CoverArt {
                mime: detect_mime(&bytes, fallback).to_string(),
                bytes,
            })
        }
        CoverSource::Embedded => {
            let tagged = lofty::read_from_path(&track.path).ok()?;
            let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
            let picture = choose_picture(tag)?;
            let bytes = picture.data();
            if bytes.is_empty() {
                return None;
            }
            let fallback = picture
                .mime_type()
                .map_or("application/octet-stream", |mime| mime.as_str());
            Some(CoverArt {
                mime: detect_mime(bytes, fallback).to_string(),
                bytes: bytes.to_vec(),
            })
        }
    }
}

/// Relative luminance (WCAG) the title color is normalized to. Around 0.21 gives roughly 4:1 or
/// better contrast against both pure white and pure black terminal backgrounds.
const TITLE_COLOR_LUMINANCE: f32 = 0.21;

/// Pick the dominant color of a cover for the control bar title. The returned color keeps the
/// cover's dominant hue but is normalized to a mid-bright luminance so it stays readable on
/// dark and light terminals alike.
pub fn dominant_cover_color(bytes: &[u8]) -> Option<[u8; 3]> {
    let pixels = make_centered_thumbnail(bytes)?;
    dominant_color_from_thumbnail(&pixels)
}

/// Pick the title color from an already decoded centered thumbnail so callers can share one decode
/// between the list thumbnail and the dominant color.
pub fn dominant_color_from_thumbnail(pixels: &[u8]) -> Option<[u8; 3]> {
    dominant_color_from_rgba(pixels, THUMBNAIL_CANVAS, THUMBNAIL_CANVAS)
}

fn dominant_color_from_rgba(pixels: &[u8], width: u32, height: u32) -> Option<[u8; 3]> {
    const BINS: usize = 24;
    let mut bin_weight = [0.0f32; BINS];
    let mut bin_sum = [[0.0f32; 3]; BINS];
    let mut all_sum = [0.0f64; 3];
    let mut all_weight = 0.0f64;

    let total_pixels = (width as usize).saturating_mul(height as usize);
    for index in 0..total_pixels {
        let offset = index * 4;
        if offset + 3 >= pixels.len() {
            break;
        }
        let alpha = pixels[offset + 3];
        if alpha < 128 {
            continue;
        }
        let r = pixels[offset] as f32 / 255.0;
        let g = pixels[offset + 1] as f32 / 255.0;
        let b = pixels[offset + 2] as f32 / 255.0;
        let weight = f64::from(alpha) / 255.0;
        all_sum[0] += f64::from(pixels[offset]) * weight;
        all_sum[1] += f64::from(pixels[offset + 1]) * weight;
        all_sum[2] += f64::from(pixels[offset + 2]) * weight;
        all_weight += weight;

        let (hue, saturation, value) = rgb_to_hsv(r, g, b);
        // Near-black, near-white and grey pixels do not vote for a hue.
        if saturation >= 0.18 && (0.12..=0.98).contains(&value) {
            let bin = ((hue * BINS as f32).floor() as usize).min(BINS - 1);
            let vote = saturation * (0.35 + 0.65 * value);
            bin_weight[bin] += vote;
            bin_sum[bin][0] += r * vote;
            bin_sum[bin][1] += g * vote;
            bin_sum[bin][2] += b * vote;
        }
    }

    if all_weight <= 0.0 {
        return None;
    }
    let best = bin_weight
        .iter()
        .enumerate()
        .max_by(|left, right| left.1.total_cmp(right.1))
        .map(|(index, _)| index)
        .unwrap_or(0);
    let (base_r, base_g, base_b, chromatic) = if bin_weight[best] > 0.0 {
        let weight = bin_weight[best];
        (
            bin_sum[best][0] / weight,
            bin_sum[best][1] / weight,
            bin_sum[best][2] / weight,
            true,
        )
    } else {
        (
            (all_sum[0] / all_weight) as f32 / 255.0,
            (all_sum[1] / all_weight) as f32 / 255.0,
            (all_sum[2] / all_weight) as f32 / 255.0,
            false,
        )
    };

    let (hue, saturation, _) = rgb_to_hsv(base_r, base_g, base_b);
    let title_saturation = if chromatic {
        (saturation * 1.15).clamp(0.42, 0.85)
    } else {
        0.0
    };
    // Binary-search HSL lightness for the target relative luminance. HSL handles blue/yellow
    // hues much more evenly than scaling RGB directly.
    let (mut low, mut high) = (0.15f32, 0.92f32);
    for _ in 0..24 {
        let mid = (low + high) * 0.5;
        let rgb = hsl_to_rgb(hue, title_saturation, mid);
        if relative_luminance(rgb) < TITLE_COLOR_LUMINANCE {
            low = mid;
        } else {
            high = mid;
        }
    }
    let rgb = hsl_to_rgb(hue, title_saturation, (low + high) * 0.5);
    Some([
        (rgb[0] * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgb[1] * 255.0).round().clamp(0.0, 255.0) as u8,
        (rgb[2] * 255.0).round().clamp(0.0, 255.0) as u8,
    ])
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if (max - r).abs() <= f32::EPSILON {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if (max - g).abs() <= f32::EPSILON {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    let saturation = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    (hue.rem_euclid(1.0), saturation, max)
}

fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let segment = hue.rem_euclid(1.0) * 6.0;
    let x = chroma * (1.0 - (segment.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match segment.floor() as i32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma * 0.5;
    [r + m, g + m, b + m]
}

fn relative_luminance(rgb: [f32; 3]) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

/// Edge length of the square RGBA canvas used for list thumbnails. Covers of any aspect ratio
/// are scaled to fit and centered inside it, so wide and tall art stays centered on both axes.
pub const THUMBNAIL_CANVAS: u32 = 96;

/// Decode cover bytes, scale the whole image to fit inside a square transparent canvas without
/// cropping or stretching, and center it horizontally and vertically. Returns RGBA8 pixels.
pub fn make_centered_thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let source = image::load_from_memory(bytes).ok()?.to_rgba8();
    make_centered_thumbnail_from_rgba(&source)
}

/// Scale an already decoded image into the centered square thumbnail canvas.
pub fn make_centered_thumbnail_from_rgba(source: &image::RgbaImage) -> Option<Vec<u8>> {
    let (source_width, source_height) = source.dimensions();
    if source_width == 0 || source_height == 0 {
        return None;
    }
    let scale = (THUMBNAIL_CANVAS as f32 / source_width as f32)
        .min(THUMBNAIL_CANVAS as f32 / source_height as f32);
    let width = ((source_width as f32 * scale).round() as u32).clamp(1, THUMBNAIL_CANVAS);
    let height = ((source_height as f32 * scale).round() as u32).clamp(1, THUMBNAIL_CANVAS);
    let resized =
        image::imageops::resize(source, width, height, image::imageops::FilterType::Triangle);
    let mut canvas = image::RgbaImage::new(THUMBNAIL_CANVAS, THUMBNAIL_CANVAS);
    let offset_x = ((THUMBNAIL_CANVAS - width) / 2) as i64;
    let offset_y = ((THUMBNAIL_CANVAS - height) / 2) as i64;
    image::imageops::overlay(&mut canvas, &resized, offset_x, offset_y);
    Some(canvas.into_raw())
}

fn mime_for_path(path: &Path) -> Option<&'static str> {
    match extension(path).as_deref() {
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("png") => Some("image/png"),
        Some("webp") => Some("image/webp"),
        Some("gif") => Some("image/gif"),
        _ => None,
    }
}

/// Trust the magic bytes over an extension or a vague tag MIME when we recognise them.
fn detect_mime<'a>(bytes: &[u8], fallback: &'a str) -> &'a str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        fallback
    }
}

fn clean_tag(value: Option<&str>) -> Option<String> {
    let cleaned = value?.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// A readable title for files without a title tag: drop a leading track number and turn
/// underscores into spaces.
pub fn fallback_title(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let trimmed = stem.trim();
    let without_prefix = strip_track_prefix(trimmed).unwrap_or(trimmed);
    let cleaned = without_prefix.replace('_', " ");
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string())
    } else {
        collapsed
    }
}

fn strip_track_prefix(stem: &str) -> Option<&str> {
    let digit_count = stem.bytes().take_while(u8::is_ascii_digit).count();
    if digit_count == 0 || digit_count > 4 {
        return None;
    }
    let rest = &stem[digit_count..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(['-', '.', '_', ')', ']'])?;
    let rest = rest
        .trim_start_matches([' ', '-', '.', '_', ')', ']'])
        .trim();
    (!rest.is_empty()).then_some(rest)
}

pub fn format_label(path: &Path) -> String {
    match extension(path).as_deref() {
        Some("mp3") => "MP3".to_string(),
        Some("flac") => "FLAC".to_string(),
        Some("wav") | Some("wave") => "WAV".to_string(),
        Some("ogg") | Some("oga") => "OGG".to_string(),
        Some("opus") => "OPUS".to_string(),
        Some("m4a") | Some("m4b") | Some("mp4") | Some("aac") => "M4A".to_string(),
        Some("wma") => "WMA".to_string(),
        Some("ape") => "APE".to_string(),
        Some("wv") => "WV".to_string(),
        Some("mka") => "MKA".to_string(),
        Some("aiff") | Some("aif") => "AIFF".to_string(),
        Some("dsf") | Some("dff") => "DSD".to_string(),
        Some(other) => other.to_ascii_uppercase(),
        None => "AUDIO".to_string(),
    }
}

/// Compare two strings so digit runs sort by value: `track2` comes before `track10`.
pub fn natural_cmp(left: &str, right: &str) -> Ordering {
    let left_chars: Vec<char> = left.chars().collect();
    let right_chars: Vec<char> = right.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);

    while i < left_chars.len() && j < right_chars.len() {
        let (a, b) = (left_chars[i], right_chars[j]);
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let start_i = i;
            let start_j = j;
            while i < left_chars.len() && left_chars[i].is_ascii_digit() {
                i += 1;
            }
            while j < right_chars.len() && right_chars[j].is_ascii_digit() {
                j += 1;
            }
            let a_digits = &left_chars[start_i..i];
            let b_digits = &right_chars[start_j..j];
            let a_trim: Vec<char> = a_digits.iter().copied().skip_while(|c| *c == '0').collect();
            let b_trim: Vec<char> = b_digits.iter().copied().skip_while(|c| *c == '0').collect();
            match a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(&b_trim))
            {
                Ordering::Equal => {}
                other => return other,
            }
        } else {
            let a_lower = a.to_lowercase().next().unwrap_or(a);
            let b_lower = b.to_lowercase().next().unwrap_or(b);
            match a_lower.cmp(&b_lower) {
                Ordering::Equal => {
                    i += 1;
                    j += 1;
                }
                other => return other,
            }
        }
    }

    left_chars
        .len()
        .cmp(&right_chars.len())
        .then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let unique = NEXT_TEMP.fetch_add(1, AtomicOrdering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "melodic-test-{label}-{}-{}-{unique}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |duration| duration.as_nanos())
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_wav(path: &Path, seconds: f32) {
        let sample_rate = 8_000u32;
        let frames = (sample_rate as f32 * seconds) as u32;
        let data_len = frames * 2;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for frame in 0..frames {
            let sample = (((frame as f32) * 0.1).sin() * 2_000.0) as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn natural_sort_orders_numbers_by_value() {
        let mut names = vec!["track10.mp3", "track2.mp3", "track1.mp3", "alpha.mp3"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            ["alpha.mp3", "track1.mp3", "track2.mp3", "track10.mp3"]
        );
    }

    #[test]
    fn fallback_titles_drop_track_prefixes_and_underscores() {
        assert_eq!(
            fallback_title(Path::new("01 - Midnight_City.mp3")),
            "Midnight City"
        );
        assert_eq!(
            fallback_title(Path::new("02. First_Light.flac")),
            "First Light"
        );
        assert_eq!(fallback_title(Path::new("1999.mp3")), "1999");
        assert_eq!(fallback_title(Path::new("2 Hearts.mp3")), "2 Hearts");
    }

    #[test]
    fn scans_directories_recursively_in_natural_order_and_skips_hidden_files() {
        let temp = TempDir::new("scan");
        fs::create_dir_all(temp.0.join("disc 2")).unwrap();
        write_wav(&temp.0.join("disc 2").join("02 - Nested.wav"), 0.5);
        write_wav(&temp.0.join("track1.wav"), 0.25);
        write_wav(&temp.0.join("track10.wav"), 0.25);
        write_wav(&temp.0.join("track2.wav"), 0.25);
        fs::write(temp.0.join("cover.txt"), "not audio").unwrap();
        write_wav(&temp.0.join(".hidden.wav"), 0.25);

        let library = load(&temp.0).unwrap();
        assert!(!library.single_file);
        let names: Vec<String> = library
            .tracks
            .iter()
            .map(|track| {
                track
                    .path
                    .strip_prefix(&library.root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            [
                "disc 2/02 - Nested.wav",
                "track1.wav",
                "track2.wav",
                "track10.wav"
            ]
        );
        // The nested track loses the "02 - " prefix, and every duration comes from the WAV header.
        let nested = &library.tracks[0];
        assert_eq!(nested.title, "Nested");
        assert_eq!(nested.format, "WAV");
        assert!(nested.duration.unwrap().as_secs_f32() > 0.4);
    }

    #[test]
    fn single_file_and_error_cases() {
        let temp = TempDir::new("single");
        let song = temp.0.join("01 - Solo.wav");
        write_wav(&song, 0.2);
        let library = load(&song).unwrap();
        assert!(library.single_file);
        assert_eq!(library.tracks.len(), 1);
        assert_eq!(library.tracks[0].title, "Solo");

        assert!(matches!(
            load(&temp.0.join("missing")),
            Err(LibraryError::NotFound(_))
        ));
        let text = temp.0.join("notes.txt");
        fs::write(&text, "hi").unwrap();
        assert!(matches!(
            load(&text),
            Err(LibraryError::UnsupportedFormat { .. })
        ));
        let empty = TempDir::new("empty");
        assert!(matches!(load(&empty.0), Err(LibraryError::NoAudioFiles(_))));
    }

    #[test]
    fn folder_covers_are_inherited_from_parent_folders_and_loaded() {
        let temp = TempDir::new("folder-cover");
        fs::create_dir_all(temp.0.join("Disc 1")).unwrap();
        write_wav(&temp.0.join("Disc 1").join("Track.wav"), 0.2);
        let cover_bytes = include_bytes!("../tests/fixtures/cover.png");
        fs::write(temp.0.join("cover.png"), cover_bytes).unwrap();

        let library = load(&temp.0).unwrap();
        let track = &library.tracks[0];
        assert_eq!(
            track.cover,
            Some(CoverSource::File(
                temp.0.canonicalize().unwrap().join("cover.png")
            ))
        );
        let art = load_cover(track).expect("folder cover should load");
        assert_eq!(art.bytes, cover_bytes);
        assert_eq!(art.mime, "image/png");
        assert_eq!(art.extension(), "png");
    }

    #[test]
    fn embedded_front_cover_wins_over_a_folder_cover() {
        let temp = TempDir::new("embedded-cover");
        let tagged = temp.0.join("tagged.mp3");
        let plain = temp.0.join("plain.wav");
        fs::copy("tests/fixtures/tagged_with_cover.mp3", &tagged).unwrap();
        write_wav(&plain, 0.2);
        fs::write(
            temp.0.join("folder.jpg"),
            include_bytes!("../tests/fixtures/cover.png"),
        )
        .unwrap();

        let library = load(&temp.0).unwrap();
        let with_embedded = library
            .tracks
            .iter()
            .find(|track| track.path == temp.0.canonicalize().unwrap().join("tagged.mp3"))
            .unwrap();
        assert_eq!(with_embedded.title, "Embedded Song");
        assert_eq!(with_embedded.artist.as_deref(), Some("Tag Artist"));
        assert_eq!(with_embedded.album.as_deref(), Some("Tag Album"));
        assert_eq!(with_embedded.track_no, Some(7));
        assert_eq!(with_embedded.cover, Some(CoverSource::Embedded));

        let art = load_cover(with_embedded).expect("embedded cover should load");
        assert_eq!(art.mime, "image/png");
        assert!(art.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(art.bytes.len() > 100);

        let with_folder = library
            .tracks
            .iter()
            .find(|track| track.path.extension().is_some_and(|ext| ext == "wav"))
            .unwrap();
        assert!(matches!(with_folder.cover, Some(CoverSource::File(_))));
        assert!(load_cover(with_folder).is_some());
    }

    #[test]
    fn tracks_without_art_have_no_cover_source() {
        let temp = TempDir::new("no-cover");
        write_wav(&temp.0.join("Bare.wav"), 0.2);
        let library = load(&temp.0).unwrap();
        assert_eq!(library.tracks[0].cover, None);
        assert_eq!(load_cover(&library.tracks[0]), None);
    }

    fn png_bytes(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba(color));
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    fn opaque_bounds(pixels: &[u8], canvas: u32) -> (u32, u32, u32, u32) {
        let (mut left, mut top, mut right, mut bottom) = (canvas, canvas, 0u32, 0u32);
        for y in 0..canvas {
            for x in 0..canvas {
                let alpha = pixels[((y * canvas + x) * 4 + 3) as usize];
                if alpha > 0 {
                    left = left.min(x);
                    right = right.max(x);
                    top = top.min(y);
                    bottom = bottom.max(y);
                }
            }
        }
        (left, top, right, bottom)
    }

    #[test]
    fn thumbnails_fit_whole_cover_into_a_centered_square_canvas() {
        assert_eq!(THUMBNAIL_CANVAS, 96);

        // A wide 3:1 cover fills the canvas width and is centered vertically with transparent bars.
        let side = THUMBNAIL_CANVAS;
        let wide = make_centered_thumbnail(&png_bytes(60, 20, [200, 40, 80, 255])).unwrap();
        assert_eq!(wide.len(), (side * side * 4) as usize);
        let (left, top, right, bottom) = opaque_bounds(&wide, side);
        assert_eq!((left, right), (0, side - 1));
        assert_eq!(bottom - top + 1, side / 3);
        assert_eq!(top, (side - (bottom - top + 1)) / 2);
        assert_eq!(alpha_at(&wide, side, 0, 0), 0);
        assert_eq!(alpha_at(&wide, side, side / 2, side / 2), 255);

        // A tall 1:3 cover fills the canvas height and is centered horizontally.
        let tall = make_centered_thumbnail(&png_bytes(20, 60, [40, 180, 120, 255])).unwrap();
        let (left, top, right, bottom) = opaque_bounds(&tall, side);
        assert_eq!((top, bottom), (0, side - 1));
        assert_eq!(right - left + 1, side / 3);
        assert_eq!(left, (side - (right - left + 1)) / 2);
        assert_eq!(alpha_at(&tall, side, 0, side / 2), 0);

        // A square cover fills the whole canvas without padding.
        let square = make_centered_thumbnail(&png_bytes(40, 40, [90, 90, 200, 255])).unwrap();
        assert_eq!(opaque_bounds(&square, side), (0, 0, side - 1, side - 1));

        // Real fixtures decode too, and garbage is rejected.
        assert!(make_centered_thumbnail(include_bytes!("../tests/fixtures/cover.png")).is_some());
        assert!(make_centered_thumbnail(b"not an image").is_none());
    }

    fn alpha_at(pixels: &[u8], side: u32, x: u32, y: u32) -> u8 {
        pixels[((y * side + x) * 4 + 3) as usize]
    }

    #[test]
    fn dominant_cover_color_follows_hue_and_stays_readable() {
        let red = dominant_cover_color(&png_bytes(32, 32, [220, 30, 40, 255])).unwrap();
        assert!(
            red[0] > red[1] && red[0] > red[2],
            "red cover should give a red-leaning title: {red:?}"
        );

        let blue = dominant_cover_color(&png_bytes(32, 32, [30, 60, 220, 255])).unwrap();
        assert!(
            blue[2] > blue[0] && blue[2] > blue[1],
            "blue cover should give a blue-leaning title: {blue:?}"
        );

        let green = dominant_cover_color(&png_bytes(32, 32, [30, 200, 80, 255])).unwrap();
        assert!(
            green[1] > green[0] && green[1] > green[2],
            "green cover should give a green-leaning title: {green:?}"
        );

        // Grey covers keep a neutral hue while still landing in the readable luminance band.
        let grey = dominant_cover_color(&png_bytes(32, 32, [128, 128, 128, 255])).unwrap();
        let spread = grey.iter().max().unwrap() - grey.iter().min().unwrap();
        assert!(spread <= 2, "grey cover should stay neutral: {grey:?}");

        for color in [red, blue, green, grey] {
            let luminance = relative_luminance(color.map(|channel| channel as f32 / 255.0));
            assert!(
                (0.17..=0.26).contains(&luminance),
                "title color {color:?} has luminance {luminance} outside the readable band"
            );
        }

        // A small contrasting patch must not steal the dominant hue from the main area.
        let mut mixed = image::RgbaImage::from_pixel(40, 40, image::Rgba([220, 30, 40, 255]));
        image::imageops::overlay(
            &mut mixed,
            &image::RgbaImage::from_pixel(10, 10, image::Rgba([20, 40, 230, 255])),
            0,
            0,
        );
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(mixed)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let dominant = dominant_cover_color(&bytes).unwrap();
        assert!(
            dominant[0] > dominant[2],
            "red area dominates over the small blue corner: {dominant:?}"
        );

        // Real fixtures work and garbage is rejected.
        assert!(dominant_cover_color(include_bytes!("../tests/fixtures/cover.png")).is_some());
        assert!(dominant_cover_color(b"not an image").is_none());
    }
}
