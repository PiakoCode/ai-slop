//! Background cover pipeline.
//!
//! Decoding and resizing cover art happens on a dedicated worker thread so switching tracks or
//! scrolling the song list never decodes images on the UI thread. The worker shares one decode of
//! each cover between the list thumbnail, the title dominant color, and the stage image, and keeps
//! a small LRU of thumbnails for covers it has already seen.

use crate::library::{
    CoverArt, Track, dominant_color_from_thumbnail, load_cover, make_centered_thumbnail_from_rgba,
};
use image::imageops::FilterType;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

/// Largest edge of the image handed to the main cover stage. Covers bigger than this are scaled
/// down on the worker thread; the stage uses `ImageFit::Contain`, so the aspect ratio is kept.
pub const MAX_STAGE_EDGE: u32 = 1024;
/// Number of decoded thumbnails + dominant colors kept by the worker.
const THUMB_CACHE_LIMIT: usize = 128;
/// Number of fully prepared main covers (stage + thumbnail + art bytes) kept for instant reuse.
const MAIN_CACHE_LIMIT: usize = 4;

#[derive(Clone)]
pub struct StageImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub struct MainCover {
    pub key: PathBuf,
    pub generation: u64,
    pub thumb_rgba: Option<Vec<u8>>,
    pub color: Option<[u8; 3]>,
    pub stage: Option<StageImage>,
    /// Temporary image file written for MPRIS clients, if the cover bytes were valid.
    pub art_path: Option<PathBuf>,
}

pub enum CoverResult {
    Thumbnail {
        key: PathBuf,
        thumb_rgba: Option<Vec<u8>>,
    },
    Main(MainCover),
}

struct ThumbData {
    thumb_rgba: Vec<u8>,
    color: Option<[u8; 3]>,
}

struct ThumbCache {
    entries: HashMap<PathBuf, ThumbData>,
    order: VecDeque<PathBuf>,
}

impl ThumbCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &PathBuf) -> Option<&ThumbData> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.order.retain(|existing| existing != key);
        self.order.push_back(key.clone());
        self.entries.get(key)
    }

    fn insert(&mut self, key: PathBuf, data: ThumbData) {
        self.order.retain(|existing| existing != &key);
        self.order.push_back(key.clone());
        self.entries.insert(key, data);
        while self.entries.len() > THUMB_CACHE_LIMIT {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }
}

#[derive(Clone)]
struct PreparedCover {
    thumb_rgba: Vec<u8>,
    color: Option<[u8; 3]>,
    stage: StageImage,
    art: CoverArt,
}

struct MainCache {
    entries: HashMap<PathBuf, PreparedCover>,
    order: VecDeque<PathBuf>,
}

impl MainCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &Path) -> Option<PreparedCover> {
        let data = self.entries.get(key)?.clone();
        let key = key.to_path_buf();
        self.order.retain(|existing| existing != &key);
        self.order.push_back(key);
        Some(data)
    }

    fn contains(&self, key: &Path) -> bool {
        self.entries.contains_key(key)
    }

    fn insert(&mut self, key: PathBuf, data: PreparedCover) {
        self.order.retain(|existing| existing != &key);
        self.order.push_back(key.clone());
        self.entries.insert(key, data);
        while self.entries.len() > MAIN_CACHE_LIMIT {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }
}

enum RequestKind {
    Thumbnail,
    Main { generation: u64 },
    PrefetchMain,
}

struct Request {
    key: PathBuf,
    track: Track,
    kind: RequestKind,
}

struct QueueState {
    /// Main cover requests are urgent and only the newest one matters.
    main: Option<Request>,
    thumbnails: VecDeque<Request>,
    closed: bool,
}

type SharedQueue = Arc<(Mutex<QueueState>, Condvar)>;

static NEXT_COVER_SERVICE: AtomicU64 = AtomicU64::new(1);

pub struct CoverService {
    queue: SharedQueue,
    results: Receiver<CoverResult>,
    thread: Option<JoinHandle<()>>,
    #[cfg(test)]
    decoded_thumbnails: Arc<AtomicU64>,
}

impl CoverService {
    pub fn spawn() -> Self {
        let queue: SharedQueue = Arc::new((
            Mutex::new(QueueState {
                main: None,
                thumbnails: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let (result_tx, results) = mpsc::channel();
        let decoded_thumbnails = Arc::new(AtomicU64::new(0));
        let instance = NEXT_COVER_SERVICE.fetch_add(1, Ordering::Relaxed);
        let worker_queue = Arc::clone(&queue);
        let worker_decoded = Arc::clone(&decoded_thumbnails);
        let thread = thread::Builder::new()
            .name("melodic-covers".to_string())
            .spawn(move || worker(worker_queue, result_tx, worker_decoded, instance))
            .ok();
        Self {
            queue,
            results,
            thread,
            #[cfg(test)]
            decoded_thumbnails,
        }
    }

    /// Queue the cover for the currently playing track. Any older pending main request is dropped.
    pub fn request_main(&self, track: Track, key: PathBuf, generation: u64) {
        let (lock, cv) = &*self.queue;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        state.main = Some(Request {
            key,
            track,
            kind: RequestKind::Main { generation },
        });
        cv.notify_one();
    }

    /// Queue a list thumbnail unless the same key is already waiting in the thumbnail queue.
    pub fn request_thumbnail(&self, track: Track, key: PathBuf) {
        let (lock, cv) = &*self.queue;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        if state
            .thumbnails
            .iter()
            .any(|pending| matches!(pending.kind, RequestKind::Thumbnail) && pending.key == key)
            || state
                .main
                .as_ref()
                .is_some_and(|pending| pending.key == key)
        {
            return;
        }
        state.thumbnails.push_back(Request {
            key,
            track,
            kind: RequestKind::Thumbnail,
        });
        cv.notify_one();
    }

    /// Warm the full main-cover cache for the next track without producing a UI result.
    pub fn prefetch_main(&self, track: Track, key: PathBuf) {
        let (lock, cv) = &*self.queue;
        let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
        if state
            .main
            .as_ref()
            .is_some_and(|pending| pending.key == key)
            || state.thumbnails.iter().any(|pending| {
                matches!(pending.kind, RequestKind::PrefetchMain) && pending.key == key
            })
        {
            return;
        }
        state.thumbnails.push_back(Request {
            key,
            track,
            kind: RequestKind::PrefetchMain,
        });
        cv.notify_one();
    }

    pub fn try_recv(&self) -> Option<CoverResult> {
        self.results.try_recv().ok()
    }

    pub fn shutdown(&mut self) {
        {
            let (lock, cv) = &*self.queue;
            let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
            state.closed = true;
            state.main = None;
            state.thumbnails.clear();
            cv.notify_all();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    #[cfg(test)]
    pub fn decoded_thumbnails(&self) -> u64 {
        self.decoded_thumbnails.load(Ordering::Relaxed)
    }
}

impl Drop for CoverService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker(
    queue: SharedQueue,
    results: mpsc::Sender<CoverResult>,
    decoded: Arc<AtomicU64>,
    instance: u64,
) {
    let mut cache = ThumbCache::new();
    let mut main_cache = MainCache::new();
    loop {
        let request = {
            let (lock, cv) = &*queue;
            let mut state = lock.lock().unwrap_or_else(|error| error.into_inner());
            loop {
                if state.closed {
                    return;
                }
                if let Some(request) = state.main.take() {
                    break Some(request);
                }
                if let Some(request) = state.thumbnails.pop_front() {
                    break Some(request);
                }
                state = cv.wait(state).unwrap_or_else(|error| error.into_inner());
            }
        };
        let Some(request) = request else {
            return;
        };
        match request.kind {
            RequestKind::Thumbnail => {
                let data = match cache.get(&request.key) {
                    Some(cached) => Some(ThumbData {
                        thumb_rgba: cached.thumb_rgba.clone(),
                        color: cached.color,
                    }),
                    None => {
                        let data = build_thumbnail(&request.track);
                        if data.is_some() {
                            decoded.fetch_add(1, Ordering::Relaxed);
                        }
                        data
                    }
                };
                if let Some(data) = &data {
                    cache.insert(
                        request.key.clone(),
                        ThumbData {
                            thumb_rgba: data.thumb_rgba.clone(),
                            color: data.color,
                        },
                    );
                }
                let result = CoverResult::Thumbnail {
                    key: request.key,
                    thumb_rgba: data.map(|data| data.thumb_rgba),
                };
                if results.send(result).is_err() {
                    return;
                }
            }
            RequestKind::Main { generation } => {
                let main = build_main(
                    &request.track,
                    &request.key,
                    generation,
                    instance,
                    &mut cache,
                    &mut main_cache,
                    &decoded,
                );
                let art_path = main.art_path.clone();
                if results.send(CoverResult::Main(main)).is_err() {
                    if let Some(path) = art_path {
                        let _ = fs::remove_file(path);
                    }
                    return;
                }
            }
            RequestKind::PrefetchMain => {
                if !main_cache.contains(&request.key)
                    && let Some(prepared) = prepare_cover(&request.track, &decoded)
                {
                    cache.insert(
                        request.key.clone(),
                        ThumbData {
                            thumb_rgba: prepared.thumb_rgba.clone(),
                            color: prepared.color,
                        },
                    );
                    main_cache.insert(request.key.clone(), prepared);
                }
            }
        }
    }
}

fn build_thumbnail(track: &Track) -> Option<ThumbData> {
    let art = load_cover(track)?;
    let source = image::load_from_memory(&art.bytes).ok()?.to_rgba8();
    let thumb_rgba = make_centered_thumbnail_from_rgba(&source)?;
    let color = dominant_color_from_thumbnail(&thumb_rgba);
    Some(ThumbData { thumb_rgba, color })
}

fn prepare_cover(track: &Track, decoded: &Arc<AtomicU64>) -> Option<PreparedCover> {
    let art = load_cover(track)?;
    let source = image::load_from_memory(&art.bytes).ok()?.to_rgba8();
    decoded.fetch_add(1, Ordering::Relaxed);
    let thumb_rgba = make_centered_thumbnail_from_rgba(&source)?;
    let color = dominant_color_from_thumbnail(&thumb_rgba);
    let stage = make_stage_image(&source, MAX_STAGE_EDGE);
    Some(PreparedCover {
        thumb_rgba,
        color,
        stage,
        art,
    })
}

fn write_main_cover(
    prepared: &PreparedCover,
    key: &Path,
    generation: u64,
    instance: u64,
) -> MainCover {
    let path = std::env::temp_dir().join(format!(
        "melodic-{}-{instance}-cover-{generation}.{}",
        std::process::id(),
        prepared.art.extension()
    ));
    let art_path = fs::write(&path, &prepared.art.bytes).ok().map(|_| path);
    MainCover {
        key: key.to_path_buf(),
        generation,
        thumb_rgba: Some(prepared.thumb_rgba.clone()),
        color: prepared.color,
        stage: Some(prepared.stage.clone()),
        art_path,
    }
}

fn build_main(
    track: &Track,
    key: &Path,
    generation: u64,
    instance: u64,
    cache: &mut ThumbCache,
    main_cache: &mut MainCache,
    decoded: &Arc<AtomicU64>,
) -> MainCover {
    if let Some(prepared) = main_cache.get(key) {
        return write_main_cover(&prepared, key, generation, instance);
    }
    let Some(prepared) = prepare_cover(track, decoded) else {
        return MainCover {
            key: key.to_path_buf(),
            generation,
            thumb_rgba: None,
            color: None,
            stage: None,
            art_path: None,
        };
    };
    cache.insert(
        key.to_path_buf(),
        ThumbData {
            thumb_rgba: prepared.thumb_rgba.clone(),
            color: prepared.color,
        },
    );
    let result = write_main_cover(&prepared, key, generation, instance);
    main_cache.insert(key.to_path_buf(), prepared);
    result
}

/// Scale a decoded cover down so neither edge exceeds `max_edge`, preserving the aspect ratio.
pub fn make_stage_image(source: &image::RgbaImage, max_edge: u32) -> StageImage {
    let (width, height) = source.dimensions();
    let longest = width.max(height);
    if longest <= max_edge {
        return StageImage {
            width,
            height,
            pixels: source.as_raw().clone(),
        };
    }
    let scale = max_edge as f32 / longest as f32;
    let target_width = ((width as f32 * scale).round() as u32).clamp(1, max_edge);
    let target_height = ((height as f32 * scale).round() as u32).clamp(1, max_edge);
    let resized =
        image::imageops::resize(source, target_width, target_height, FilterType::Triangle);
    StageImage {
        width: target_width,
        height: target_height,
        pixels: resized.into_raw(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::THUMBNAIL_CANVAS;
    use std::time::{Duration, Instant};

    fn cover_track() -> Track {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tagged_with_cover.mp3");
        crate::library::load(&path)
            .unwrap()
            .tracks
            .into_iter()
            .next()
            .unwrap()
    }

    fn wait_for<T>(mut receive: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = receive() {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the cover worker"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn main_cover_produces_thumbnail_color_and_bounded_stage_from_one_decode() {
        let mut service = CoverService::spawn();
        let track = cover_track();
        let key = track.path.clone();
        service.request_main(track, key.clone(), 7);
        let main = match wait_for(|| service.try_recv()) {
            CoverResult::Main(main) => main,
            CoverResult::Thumbnail { .. } => panic!("expected the main cover"),
        };
        assert_eq!(main.generation, 7);
        assert_eq!(main.key, key);
        assert_eq!(
            main.thumb_rgba.as_ref().unwrap().len(),
            (THUMBNAIL_CANVAS * THUMBNAIL_CANVAS * 4) as usize
        );
        assert!(main.color.is_some());
        let stage = main.stage.as_ref().unwrap();
        assert!(stage.width <= MAX_STAGE_EDGE && stage.height <= MAX_STAGE_EDGE);
        assert_eq!(
            stage.pixels.len(),
            (stage.width * stage.height * 4) as usize
        );
        assert_eq!(
            service.decoded_thumbnails(),
            1,
            "one decode should feed all outputs"
        );
        let art_path = main.art_path.unwrap();
        assert!(art_path.exists());
        let _ = fs::remove_file(art_path);
        service.shutdown();
    }

    #[test]
    fn thumbnail_requests_are_cached_and_deduplicated() {
        let mut service = CoverService::spawn();
        let track = cover_track();
        let key = track.path.clone();
        service.request_thumbnail(track.clone(), key.clone());
        service.request_thumbnail(track.clone(), key.clone());
        let first = wait_for(|| service.try_recv());
        match first {
            CoverResult::Thumbnail {
                key: got,
                thumb_rgba,
            } => {
                assert_eq!(got, key);
                assert_eq!(
                    thumb_rgba.unwrap().len(),
                    (THUMBNAIL_CANVAS * THUMBNAIL_CANVAS * 4) as usize
                );
            }
            CoverResult::Main(_) => panic!("expected a thumbnail"),
        }
        assert_eq!(service.decoded_thumbnails(), 1);
        // The duplicate queued request was skipped and the cached thumbnail is served without decoding.
        service.request_thumbnail(track, key.clone());
        let second = wait_for(|| service.try_recv());
        assert!(matches!(second, CoverResult::Thumbnail { key: got, .. } if got == key));
        assert_eq!(service.decoded_thumbnails(), 1);
        service.shutdown();
    }

    #[test]
    fn main_cover_cache_reuses_decoded_art_and_prefetch_warms_it() {
        let mut service = CoverService::spawn();
        let track = cover_track();
        let key = track.path.clone();
        service.prefetch_main(track.clone(), key.clone());
        thread::sleep(Duration::from_millis(100));
        service.request_main(track.clone(), key.clone(), 1);
        let first = match wait_for(|| service.try_recv()) {
            CoverResult::Main(main) => main,
            CoverResult::Thumbnail { .. } => panic!("expected the main cover"),
        };
        assert!(first.stage.is_some());
        assert_eq!(
            service.decoded_thumbnails(),
            1,
            "prefetch should decode once and the main request should reuse it"
        );
        service.request_main(track, key, 2);
        let second = match wait_for(|| service.try_recv()) {
            CoverResult::Main(main) => main,
            CoverResult::Thumbnail { .. } => panic!("expected the main cover"),
        };
        assert_eq!(second.generation, 2);
        assert_eq!(
            service.decoded_thumbnails(),
            1,
            "cached main cover should not decode again"
        );
        for path in [first.art_path, second.art_path].into_iter().flatten() {
            let _ = fs::remove_file(path);
        }
        service.shutdown();
    }

    #[test]
    fn stage_scaling_preserves_aspect_and_limits_the_long_edge() {
        let source = image::RgbaImage::from_pixel(2000, 1000, image::Rgba([10, 20, 30, 255]));
        let stage = make_stage_image(&source, MAX_STAGE_EDGE);
        assert_eq!((stage.width, stage.height), (1024, 512));
        assert_eq!(stage.pixels.len(), 1024 * 512 * 4);

        let small = image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]));
        let unchanged = make_stage_image(&small, MAX_STAGE_EDGE);
        assert_eq!((unchanged.width, unchanged.height), (40, 30));
        assert_eq!(unchanged.pixels, small.into_raw());
    }
}
