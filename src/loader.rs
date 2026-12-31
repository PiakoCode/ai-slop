use anyhow::{Context, Result, ensure};
use cbz_reader::book::Book;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage};
use opentui::app::AppProxy;
use std::io::Cursor;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Sender},
};

pub struct Page {
    pub ticket: u64,
    pub slot: usize,
    pub pixels: Result<RgbaImage>,
}

struct Request {
    ticket: u64,
    pages: Vec<usize>,
}

/// A single decoder bounds peak memory even when the user holds down a key.
/// A new book gets its own sender, so queued indices never cross books.
pub struct Loader {
    sender: Sender<Request>,
    current: Arc<AtomicU64>,
}

impl Loader {
    pub fn new(mut book: Book, proxy: AppProxy) -> Self {
        let (sender, rx) = mpsc::channel::<Request>();
        let current = Arc::new(AtomicU64::new(0));
        let latest = current.clone();
        std::thread::spawn(move || {
            for request in rx {
                for (slot, index) in request.pages.into_iter().enumerate() {
                    if latest.load(Ordering::Relaxed) != request.ticket {
                        break;
                    }
                    let pixels = book.read(index).and_then(decode);
                    if latest.load(Ordering::Relaxed) != request.ticket {
                        break;
                    }
                    if proxy
                        .send(Page {
                            ticket: request.ticket,
                            slot,
                            pixels,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
        Self { sender, current }
    }

    pub fn load(&self, ticket: u64, pages: Vec<usize>) {
        self.current.store(ticket, Ordering::Relaxed);
        let _ = self.sender.send(Request { ticket, pages });
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.current.store(0, Ordering::Relaxed);
    }
}

fn decode(bytes: Vec<u8>) -> Result<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(320 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("无法识别图片")?;
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 40_000_000,
        "图片尺寸超限"
    );
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut page = DynamicImage::from_decoder(decoder).context("图片解码失败")?;
    page.apply_orientation(orientation);
    Ok(page.into_rgba8())
}
