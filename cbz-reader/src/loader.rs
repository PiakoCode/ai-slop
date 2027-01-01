use cbz_reader::{
    Raster,
    book::Book,
    cache::{Cache, neighbors},
    scale::{self, Target},
};
use opentui::app::AppProxy;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Sender},
};
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct Options {
    pub budget: usize,
    pub ahead: usize,
}

/// The UI receives all slots for a spread together, including any per-page errors.
pub struct Spread {
    pub ticket: u64,
    pub slots: Vec<Result<Arc<Raster>, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub pages: Vec<usize>,
    pub target: Target,
    pub double: bool,
}

impl View {
    // The last unpaired page is displayed at full width.
    fn target_for(&self, index: usize, total: usize) -> Target {
        let mut target = self.target;
        if self.double {
            let anchor = *self.pages.iter().min().unwrap();
            let single = index + 1 == total && index.abs_diff(anchor).is_multiple_of(2);
            match (self.pages.len(), single) {
                (1, false) => target.width = (target.width / 2).max(1),
                (2, true) => target.width = target.width.saturating_mul(2),
                _ => {}
            }
        }
        target
    }
}

struct Request {
    ticket: u64,
    view: View,
    forward: bool,
    visible_needed: bool,
}

fn suitable(raster: &Raster, target: Target) -> bool {
    let (w, h) = target.dimensions(raster.source);
    let (rw, rh) = raster.pixels.dimensions();
    // Reuse a slightly larger raster across small changes in terminal size.
    rw >= w && rh >= h && rw <= w * 2 && rh <= h * 2
}

struct State {
    cache: Cache,
    latest: u64,
    visible: Vec<usize>,
}

impl State {
    fn hit(&mut self, index: usize, target: Target) -> Option<Arc<Raster>> {
        if suitable(self.cache.peek(index)?, target) {
            self.cache.get(index)
        } else {
            None
        }
    }

    fn store(
        &mut self,
        ticket: u64,
        index: usize,
        raster: &Arc<Raster>,
        protected: &[usize],
    ) -> bool {
        if self.latest == ticket {
            self.cache.insert(index, raster.clone(), protected)
        } else if self.visible.contains(&index) && self.cache.peek(index).is_none() {
            // A page being prefetched may have become the next visible page.
            self.cache.insert(index, raster.clone(), &self.visible)
        } else {
            false
        }
    }
}

pub struct Loader {
    sender: Sender<Request>,
    state: Arc<Mutex<State>>,
}

impl Loader {
    pub fn new(mut book: Book, proxy: AppProxy, options: Options) -> Self {
        let (sender, rx) = mpsc::channel::<Request>();
        let state = Arc::new(Mutex::new(State {
            cache: Cache::new(options.budget),
            latest: 0,
            visible: Vec::new(),
        }));
        let shared = state.clone();
        std::thread::spawn(move || {
            let mut next = rx.recv();
            while let Ok(job) = next {
                let job = rx.try_iter().last().unwrap_or(job);
                let current = || shared.lock().unwrap().latest == job.ticket;
                let view = &job.view;
                if job.visible_needed
                    && let Some(spread) = load_visible(&mut book, &shared, &job, &scale::decode)
                    && proxy.send(spread).is_err()
                {
                    break;
                }
                if options.budget > 0 && options.ahead > 0 && current() {
                    // Yield to key repeats before spending CPU on speculative decoding.
                    if let Ok(newer) = rx.recv_timeout(Duration::from_millis(25)) {
                        next = Ok(newer);
                        continue;
                    }
                    let mut protected = view.pages.clone();
                    let total = book.len();
                    for index in neighbors(
                        &view.pages,
                        total,
                        job.forward,
                        options.ahead,
                        options.ahead.div_ceil(2),
                    ) {
                        if !current() {
                            break;
                        }
                        let target = view.target_for(index, total);
                        let hit = shared
                            .lock()
                            .unwrap()
                            .cache
                            .peek(index)
                            .is_some_and(|page| suitable(page, target));
                        if !hit {
                            let Ok(raster) = decode(&mut book, index, target) else {
                                continue;
                            };
                            if !shared
                                .lock()
                                .unwrap()
                                .store(job.ticket, index, &raster, &protected)
                            {
                                break;
                            }
                        }
                        // Don't evict nearer pages to make room for more distant ones.
                        protected.push(index);
                    }
                }
                next = rx.recv();
            }
        });
        Self { sender, state }
    }

    /// A warm turn bypasses the worker even if a speculative decode is in progress.
    pub fn load(&self, ticket: u64, view: View, forward: bool) -> Option<Spread> {
        let mut state = self.state.lock().unwrap();
        state.latest = ticket;
        state.visible.clone_from(&view.pages);
        let ready: Option<Vec<_>> = view
            .pages
            .iter()
            .map(|&index| state.hit(index, view.target).map(Ok))
            .collect();
        drop(state);
        let _ = self.sender.send(Request {
            ticket,
            view,
            forward,
            visible_needed: ready.is_none(),
        });
        ready.map(|slots| Spread { ticket, slots })
    }
}

fn load_visible(
    book: &mut Book,
    shared: &Mutex<State>,
    job: &Request,
    decode_image: &(impl Fn(Vec<u8>, Target) -> anyhow::Result<Raster> + Sync),
) -> Option<Spread> {
    let view = &job.view;
    let current = || shared.lock().unwrap().latest == job.ticket;
    // Recheck after prefetch. Never hold the cache lock during I/O or decoding.
    let hits: Vec<_> = {
        let mut state = shared.lock().unwrap();
        if state.latest != job.ticket {
            return None;
        }
        view.pages
            .iter()
            .map(|&i| state.hit(i, view.target))
            .collect()
    };
    let decode_page = |bytes| {
        decode_image(bytes, view.target)
            .map(Arc::new)
            .map_err(|e| e.to_string())
    };
    let load = |book: &mut Book, index| {
        if !current() {
            return None;
        }
        let bytes = book.read(index).map_err(|e| e.to_string());
        current().then(|| bytes.and_then(decode_page))
    };

    // Only the loader touches the ZIP cursor. Overlap the first decode with
    // reading and decoding the second page, and join even on cancellation.
    let slots = if let ([first, second], [None, None]) = (view.pages.as_slice(), hits.as_slice()) {
        let bytes = book.read(*first).map_err(|e| e.to_string());
        if !current() {
            return None;
        }
        std::thread::scope(|scope| {
            let worker = std::thread::Builder::new().name("cbz-page".into());
            let Ok(handle) = worker.spawn_scoped(scope, move || bytes.and_then(decode_page)) else {
                // If thread creation fails, re-read the moved buffer and run serially.
                return Some(vec![load(book, *first)?, load(book, *second)?]);
            };
            let right = load(book, *second);
            let left = handle.join().unwrap_or_else(|_| Err("图片解码失败".into()));
            Some(vec![left, right?])
        })?
    } else {
        let mut slots = Vec::with_capacity(hits.len());
        for (&index, hit) in view.pages.iter().zip(&hits) {
            slots.push(match hit {
                Some(page) => Ok(page.clone()),
                None => load(book, index)?,
            });
        }
        slots
    };

    let mut state = shared.lock().unwrap();
    for ((&index, hit), result) in view.pages.iter().zip(hits).zip(&slots) {
        if hit.is_none()
            && let Ok(page) = result
        {
            state.store(job.ticket, index, page, &view.pages);
        }
    }
    (state.latest == job.ticket).then_some(Spread {
        ticket: job.ticket,
        slots,
    })
}

fn decode(book: &mut Book, index: usize, target: Target) -> Result<Arc<Raster>, String> {
    book.read(index)
        .and_then(|bytes| scale::decode(bytes, target))
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

impl Drop for Loader {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.latest = 0;
        state.visible.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use opentui::testing::TestApp;
    use std::cell::RefCell;
    use std::rc::Rc;
    use tempfile::TempDir;

    fn setup(options: Options) -> (TempDir, TestApp, Loader) {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5 {
            RgbImage::from_pixel(200, 400, Rgb([i * 20, 32, 64]))
                .save(dir.path().join(format!("{i}.png")))
                .unwrap();
        }
        let app = TestApp::new(80, 24);
        let loader = Loader::new(Book::open(dir.path()).unwrap(), app.proxy(), options);
        (dir, app, loader)
    }

    fn single(index: usize) -> View {
        View {
            pages: vec![index],
            target: Target {
                width: 100,
                height: 80,
                fit_width: false,
            },
            double: false,
        }
    }

    #[test]
    fn prefetch_is_a_synchronous_hit_and_zoom_requests_more_detail() {
        let (_dir, app, loader) = setup(Options {
            budget: 1024 * 1024,
            ahead: 1,
        });
        assert!(loader.load(1, single(0), true).is_none());
        assert!(app.wait_until(Duration::from_secs(3), || {
            loader.state.lock().unwrap().cache.peek(1).is_some()
        }));
        let warm = loader
            .load(2, single(1), true)
            .expect("adjacent page should already be decoded");
        let page = warm.slots[0].as_ref().unwrap();
        assert_eq!(page.pixels.dimensions(), (40, 80));
        let repeat = loader.load(3, single(1), true).unwrap();
        assert!(Arc::ptr_eq(page, repeat.slots[0].as_ref().unwrap()));
        let mut large = single(1);
        large.target.height = 160;
        assert!(loader.load(4, large.clone(), true).is_none());
        assert!(app.wait_until(Duration::from_secs(3), || {
            loader
                .state
                .lock()
                .unwrap()
                .cache
                .peek(1)
                .unwrap()
                .pixels
                .height()
                == 160
        }));
        assert!(loader.load(5, large, false).is_some());
    }

    #[test]
    fn a_failed_slot_and_a_good_slot_are_delivered_as_one_message_even_without_cache() {
        let (dir, app, loader) = setup(Options {
            budget: 0,
            ahead: 4,
        });
        std::fs::write(dir.path().join("1.png"), b"bad").unwrap();
        let view = View {
            pages: vec![1, 0],
            double: true,
            ..single(0)
        };
        let received = Rc::new(RefCell::new(Vec::new()));
        let messages = received.clone();
        app.on_message::<Spread>(move |_, spread| {
            messages.borrow_mut().push((
                spread.ticket,
                spread.slots.iter().map(Result::is_ok).collect::<Vec<_>>(),
            ));
        });
        assert!(loader.load(1, view.clone(), true).is_none());
        assert!(app.wait_until(Duration::from_secs(3), || !received.borrow().is_empty()));
        assert_eq!(*received.borrow(), [(1, vec![false, true])]);
        assert!(loader.load(2, view, true).is_none());
    }

    #[test]
    fn cold_pair_decodes_overlap_and_stale_pairs_are_discarded() {
        use std::sync::Condvar;

        let (dir, _app, loader) = setup(Options {
            budget: 0,
            ahead: 0,
        });
        let mut book = Book::open(dir.path()).unwrap();
        let job = Request {
            ticket: 1,
            view: View {
                pages: vec![1, 0],
                double: true,
                ..single(0)
            },
            forward: true,
            visible_needed: true,
        };
        loader.state.lock().unwrap().latest = job.ticket;

        // Each decoder waits for the other to enter. A timeout fails the test
        // instead of deadlocking if decoding becomes serial again.
        let entered = Mutex::new(0);
        let both = Condvar::new();
        let spread = load_visible(&mut book, &loader.state, &job, &|bytes, target| {
            let mut count = entered.lock().unwrap();
            *count += 1;
            both.notify_all();
            let (count, _) = both
                .wait_timeout_while(count, Duration::from_secs(3), |n| *n < 2)
                .unwrap();
            anyhow::ensure!(*count == 2, "decoders did not overlap");
            drop(count);
            scale::decode(bytes, target)
        })
        .unwrap();
        let colors: Vec<_> = spread
            .slots
            .iter()
            .map(|page| page.as_ref().unwrap().pixels.get_pixel(0, 0)[0])
            .collect();
        assert_eq!(colors, [20, 0]);

        let stale = load_visible(&mut book, &loader.state, &job, &|bytes, target| {
            loader.state.lock().unwrap().latest = job.ticket + 1;
            scale::decode(bytes, target)
        });
        assert!(stale.is_none());
    }

    #[test]
    fn odd_last_page_is_prefetched_at_full_width() {
        let pair = View {
            pages: vec![3, 2],
            double: true,
            ..single(0)
        };
        assert_eq!(pair.target_for(4, 5).width, 200);
        assert_eq!(pair.target_for(4, 6).width, 100);
        let last = View {
            double: true,
            ..single(4)
        };
        assert_eq!(last.target_for(2, 5).width, 50);
    }
}
