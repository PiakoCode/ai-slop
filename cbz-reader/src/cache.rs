use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::Raster;

pub struct Cache {
    budget: usize,
    used: usize,
    pages: HashMap<usize, Entry>,
    by_use: BTreeMap<u128, usize>,
    clock: u128,
}

struct Entry {
    page: Arc<Raster>,
    last_use: u128,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.page.pixels.as_raw().len()
    }
}

impl Cache {
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            pages: HashMap::new(),
            by_use: BTreeMap::new(),
            clock: 0,
        }
    }

    pub fn get(&mut self, index: usize) -> Option<Arc<Raster>> {
        let entry = self.pages.get_mut(&index)?;
        self.by_use.remove(&entry.last_use);
        self.clock += 1;
        entry.last_use = self.clock;
        self.by_use.insert(entry.last_use, index);
        Some(Arc::clone(&entry.page))
    }

    pub fn peek(&self, index: usize) -> Option<&Raster> {
        self.pages.get(&index).map(|entry| entry.page.as_ref())
    }

    /// Inserts a page as most recently used. A failed insertion leaves the cache intact.
    pub fn insert(&mut self, index: usize, page: Arc<Raster>, protected: &[usize]) -> bool {
        let bytes = page.pixels.as_raw().len();
        if self.budget == 0 || bytes > self.budget {
            return false;
        }

        let replaced_bytes = self.pages.get(&index).map_or(0, Entry::bytes);
        let available = self.budget - (self.used - replaced_bytes);
        let mut needed = bytes.saturating_sub(available);
        let mut evictions = Vec::new();
        for &candidate in self.by_use.values() {
            if needed == 0 {
                break;
            }
            if candidate != index && !protected.contains(&candidate) {
                needed = needed.saturating_sub(self.pages[&candidate].bytes());
                evictions.push(candidate);
            }
        }
        if needed != 0 {
            return false;
        }

        for candidate in evictions.into_iter().chain(std::iter::once(index)) {
            if let Some(entry) = self.pages.remove(&candidate) {
                self.by_use.remove(&entry.last_use);
                self.used -= entry.bytes();
            }
        }
        self.clock += 1;
        self.by_use.insert(self.clock, index);
        self.pages.insert(
            index,
            Entry {
                page,
                last_use: self.clock,
            },
        );
        self.used += bytes;
        true
    }
}

/// Returns nearby pages outside the visible spread in reading-direction priority.
pub fn neighbors(
    visible: &[usize],
    total: usize,
    forward: bool,
    ahead: usize,
    behind: usize,
) -> Vec<usize> {
    let mut visible = visible.iter().copied().filter(|&index| index < total);
    let Some(first) = visible.next() else {
        return Vec::new();
    };
    let (low, high) = visible.fold((first, first), |(low, high), index| {
        (low.min(index), high.max(index))
    });
    let lower = (0..low).rev();
    let upper = high + 1..total;
    if forward {
        upper.take(ahead).chain(lower.take(behind)).collect()
    } else {
        lower.take(ahead).chain(upper.take(behind)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Cache, Raster, neighbors};

    fn page(width: u32) -> Arc<Raster> {
        Arc::new(Raster {
            source: (2000, 3000),
            pixels: image::RgbaImage::new(width, 1),
        })
    }

    #[test]
    fn only_get_promotes_a_cached_page() {
        let mut cache = Cache::new(8);
        let second = page(1);
        assert!(cache.insert(0, page(1), &[]));
        assert!(cache.insert(1, Arc::clone(&second), &[]));
        assert!(cache.peek(0).is_some());
        assert!(cache.insert(2, page(1), &[]));
        assert!(cache.peek(0).is_none());

        assert!(Arc::ptr_eq(&cache.get(1).unwrap(), &second));
        assert!(cache.insert(3, page(1), &[]));
        assert!(cache.get(2).is_none());
        assert!(cache.peek(1).is_some());
        assert!(cache.peek(3).is_some());
    }

    #[test]
    fn protects_pages_and_preserves_cache_on_failed_admission() {
        let mut cache = Cache::new(20);
        assert!(cache.insert(0, page(2), &[]));
        assert!(cache.insert(1, page(1), &[]));
        assert!(cache.insert(2, page(1), &[]));
        assert!(cache.insert(3, page(1), &[]));
        assert!(!cache.insert(4, page(4), &[0]));
        assert!((0..4).all(|index| cache.peek(index).is_some()));
        assert!(cache.peek(4).is_none());

        assert!(cache.insert(4, page(2), &[0]));
        assert!(cache.peek(0).is_some());
        assert!(cache.peek(1).is_none());
        assert!(cache.peek(2).is_none());
        assert!(cache.peek(3).is_some());
        assert!(cache.peek(4).is_some());
    }

    #[test]
    fn replaces_the_resolution_and_accounts_for_the_old_bytes() {
        let mut cache = Cache::new(12);
        assert!(cache.insert(0, page(1), &[]));
        assert!(cache.insert(1, page(1), &[]));
        assert!(cache.insert(2, page(1), &[]));
        let larger = page(2);
        assert!(cache.insert(0, Arc::clone(&larger), &[0, 1]));
        assert!(cache.peek(1).is_some());
        assert!(cache.peek(2).is_none());

        assert!(!cache.insert(0, page(3), &[0, 1]));
        assert!(!cache.insert(0, page(4), &[]));
        assert!(Arc::ptr_eq(&cache.get(0).unwrap(), &larger));
        assert!(cache.insert(0, page(1), &[0, 1]));
        assert_eq!(cache.peek(0).unwrap().pixels.width(), 1);
        assert!(cache.insert(3, page(1), &[0, 1]));
        assert!(cache.peek(1).is_some());
    }

    #[test]
    fn zero_budget_disables_all_admissions() {
        let mut cache = Cache::new(0);
        assert!(!cache.insert(0, page(1), &[]));
        assert!(!cache.insert(0, page(0), &[]));
        assert!(cache.get(0).is_none());
    }

    #[test]
    fn neighbors_prioritize_direction_regardless_of_visual_order() {
        assert_eq!(neighbors(&[3, 4], 9, true, 3, 2), [5, 6, 7, 2, 1]);
        assert_eq!(neighbors(&[4, 3], 9, true, 3, 2), [5, 6, 7, 2, 1]);
        assert_eq!(neighbors(&[4, 3], 9, false, 3, 2), [2, 1, 0, 5, 6]);
        assert_eq!(neighbors(&[3], 9, true, 0, 2), [2, 1]);
    }

    #[test]
    fn neighbors_clip_to_the_book_and_ignore_invalid_visible_indices() {
        assert!(neighbors(&[], 9, true, 1, 1).is_empty());
        assert!(neighbors(&[0], 0, true, 1, 1).is_empty());
        assert!(neighbors(&[9], 9, true, 1, 1).is_empty());
        assert_eq!(neighbors(&[9, 0, 0], 4, false, 9, usize::MAX), [1, 2, 3]);
        assert_eq!(neighbors(&[3], 4, true, 9, usize::MAX), [2, 1, 0]);
        assert_eq!(
            neighbors(&[usize::MAX - 1], usize::MAX, true, 9, 1),
            [usize::MAX - 2]
        );
    }
}
