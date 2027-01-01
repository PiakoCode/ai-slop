//! Player state and library filtering, independent of the terminal widgets.

use crate::library::Track;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::All => "ALL",
            Self::One => "ONE",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }

    pub fn from_saved(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "all" => Some(Self::All),
            "one" => Some(Self::One),
            _ => None,
        }
    }
}

pub struct DurationWidth(usize);

impl DurationWidth {
    pub fn for_tracks(tracks: &[Track]) -> Self {
        let width = tracks
            .iter()
            .map(|track| format_time_or_dashes(track.duration_secs()).len())
            .max()
            .unwrap_or(5)
            .clamp(5, 7);
        Self(width)
    }

    pub fn get(self) -> usize {
        self.0
    }
}

pub struct Model {
    pub tracks: Vec<Track>,
    /// Indices into `tracks` that match `query`, in library order.
    pub view: Vec<usize>,
    /// Selection within `view`.
    pub selected: usize,
    pub query: String,
    /// Index into `tracks` of the loaded track.
    pub current: Option<usize>,
    pub status: Status,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub shuffle_order: Vec<usize>,
    pub shuffle_pos: usize,
    pub shuffle_history: Vec<usize>,
    /// Position to resume when a restored stopped track is started.
    pub resume_position: Option<f64>,
    pub generation: u64,
    pub error: Option<String>,
    pub help_open: bool,
    /// Cached duration-column width for the list layout.
    pub duration_width: usize,
    search_keys: Vec<String>,
    rng: u64,
}

impl Model {
    pub fn new(tracks: Vec<Track>) -> Self {
        let view: Vec<usize> = (0..tracks.len()).collect();
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0x9e37_79b9_7f4a_7c15, |time| time.as_nanos() as u64)
            ^ (tracks.as_ptr() as usize as u64).rotate_left(17)
            ^ 0x2545_f491_4f6c_dd1d;
        let search_keys = tracks.iter().map(Track::search_text).collect();
        let duration_width = DurationWidth::for_tracks(&tracks).get();
        Self {
            tracks,
            view,
            selected: 0,
            query: String::new(),
            current: None,
            status: Status::Stopped,
            position: 0.0,
            duration: 0.0,
            volume: 80.0,
            muted: false,
            shuffle: false,
            repeat: Repeat::Off,
            shuffle_order: Vec::new(),
            shuffle_pos: 0,
            shuffle_history: Vec::new(),
            resume_position: None,
            generation: 0,
            error: None,
            help_open: false,
            duration_width,
            search_keys,
            rng: seed | 1,
        }
    }

    /// Replace the track list (for example after a background tag scan finishes), rebuilding
    /// cached search and layout data.
    pub fn replace_tracks(&mut self, tracks: Vec<Track>) {
        self.tracks = tracks;
        self.search_keys = self.tracks.iter().map(Track::search_text).collect();
        self.duration_width = DurationWidth::for_tracks(&self.tracks).get();
        self.refilter();
    }

    pub fn refilter(&mut self) {
        let terms: Vec<String> = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        self.view = (0..self.tracks.len())
            .filter(|&index| {
                self.search_keys
                    .get(index)
                    .is_some_and(|key| terms.iter().all(|term| key.contains(term)))
            })
            .collect();
        self.selected = 0;
    }

    pub fn selected_library_index(&self) -> Option<usize> {
        self.view.get(self.selected).copied()
    }

    pub fn move_selection(&mut self, delta: isize) -> bool {
        if self.view.is_empty() {
            return false;
        }
        let last = self.view.len() - 1;
        let next = if delta < 0 {
            self.selected.saturating_sub(delta.unsigned_abs())
        } else {
            self.selected.saturating_add(delta as usize).min(last)
        };
        let changed = next != self.selected;
        self.selected = next;
        changed
    }

    pub fn move_selection_to(&mut self, position: usize) -> bool {
        if self.view.is_empty() {
            return false;
        }
        let next = position.min(self.view.len() - 1);
        let changed = next != self.selected;
        self.selected = next;
        changed
    }

    /// Keep the selected row on the playing track when it is visible in the current filter.
    pub fn select_library_index(&mut self, index: usize) -> bool {
        let Some(position) = self.view.iter().position(|candidate| *candidate == index) else {
            return false;
        };
        let changed = position != self.selected;
        self.selected = position;
        changed
    }

    pub fn current_track(&self) -> Option<&Track> {
        self.current.and_then(|index| self.tracks.get(index))
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.tracks.iter().map(Track::duration_secs).sum()
    }

    fn next_random(&mut self) -> u64 {
        // xorshift64*: plenty for shuffle bags, and deterministic once seeded.
        let mut state = self.rng;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.rng = state;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn shuffle_indices(&mut self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.tracks.len()).collect();
        for index in (1..order.len()).rev() {
            let swap_with = (self.next_random() % (index as u64 + 1)) as usize;
            order.swap(index, swap_with);
        }
        order
    }

    /// Start a fresh shuffle bag with `first` at position zero, followed by the rest in random order.
    pub fn reshuffle_with_current(&mut self, first: Option<usize>) {
        let mut order = self.shuffle_indices();
        if let Some(first) = first
            && let Some(position) = order.iter().position(|candidate| *candidate == first)
        {
            order.remove(position);
            order.insert(0, first);
        }
        self.shuffle_order = order;
        self.shuffle_pos = 0;
        self.shuffle_history.clear();
    }
}

pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "--:--".to_string();
    }
    let total = seconds.floor() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

pub fn format_time_or_dashes(seconds: f64) -> String {
    if seconds > 0.0 {
        format_time(seconds)
    } else {
        "--:--".to_string()
    }
}

pub fn format_total(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m")
    } else {
        format!("{total}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Track;
    use std::path::PathBuf;
    use std::time::Duration;

    fn track(title: &str, artist: &str) -> Track {
        Track {
            path: PathBuf::from(format!("/music/{title}.mp3")),
            title: title.to_string(),
            artist: Some(artist.to_string()),
            album: Some("Album".to_string()),
            duration: Some(Duration::from_secs(200)),
            format: "MP3".to_string(),
            track_no: None,
            cover: None,
        }
    }

    #[test]
    fn filtering_matches_title_artist_album_and_all_terms() {
        let mut model = Model::new(vec![
            track("Midnight City", "M83"),
            track("Intro", "The xx"),
            track("Outro", "M83"),
        ]);
        model.query = "m83".to_string();
        model.refilter();
        assert_eq!(model.view, vec![0, 2]);
        model.query = "m83 out".to_string();
        model.refilter();
        assert_eq!(model.view, vec![2]);
        model.query = "nothing".to_string();
        model.refilter();
        assert!(model.view.is_empty());
        assert_eq!(model.selected_library_index(), None);
        model.query.clear();
        model.refilter();
        assert_eq!(model.view, vec![0, 1, 2]);
    }

    #[test]
    fn time_formatting_handles_minutes_and_hours() {
        assert_eq!(format_time(0.0), "00:00");
        assert_eq!(format_time(65.9), "01:05");
        assert_eq!(format_time(3_725.0), "1:02:05");
        assert_eq!(format_time_or_dashes(0.0), "--:--");
        assert_eq!(format_total(3_725.0), "1h 02m");
        assert_eq!(format_total(125.0), "2m");
    }

    #[test]
    fn shuffle_bag_contains_every_track_once_and_starts_with_the_current_one() {
        let mut model = Model::new(
            (0..12)
                .map(|i| track(&format!("Track {i}"), "Artist"))
                .collect(),
        );
        model.reshuffle_with_current(Some(5));
        assert_eq!(model.shuffle_order.len(), 12);
        assert_eq!(model.shuffle_order[0], 5);
        let mut sorted = model.shuffle_order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..12).collect::<Vec<_>>());
        assert_eq!(model.shuffle_pos, 0);
    }
}
