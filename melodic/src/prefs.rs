//! Small persistent user preferences.
//!
//! Only the volume is remembered for now: it is stored as a single decimal number in
//! `$XDG_CONFIG_HOME/melodic/volume` (or `~/.config/melodic/volume`), overridable with
//! `MELODIC_CONFIG_DIR`.

use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

pub const DEFAULT_VOLUME: f64 = 80.0;

#[derive(Debug)]
pub struct VolumePrefs {
    path: Option<PathBuf>,
    initial: Option<f64>,
    last_saved: RefCell<Option<String>>,
}

impl VolumePrefs {
    /// Load the persisted volume (if any) from the configured path.
    pub fn load() -> Self {
        Self::from_path(config_path())
    }

    /// A preference store with no file backing, used by tests and headless use.
    pub fn disabled() -> Self {
        Self {
            path: None,
            initial: None,
            last_saved: RefCell::new(None),
        }
    }

    pub fn from_path(path: Option<PathBuf>) -> Self {
        let mut initial = None;
        let mut last_saved = None;
        if let Some(path) = &path
            && let Ok(text) = fs::read_to_string(path)
            && let Ok(value) = text.trim().parse::<f64>()
            && value.is_finite()
        {
            let value = value.clamp(0.0, 100.0);
            initial = Some(value);
            last_saved = Some(format!("{value:.1}"));
        }
        Self {
            path,
            initial,
            last_saved: RefCell::new(last_saved),
        }
    }

    /// Volume restored from disk at startup, if a valid saved value exists.
    pub fn initial_volume(&self) -> Option<f64> {
        self.initial
    }

    /// Persist `volume` (0–100). Unchanged values are ignored and I/O errors never affect
    /// playback.
    pub fn save(&self, volume: f64) {
        let volume = volume.clamp(0.0, 100.0);
        let text = format!("{volume:.1}");
        if self.last_saved.borrow().as_deref() == Some(text.as_str()) {
            return;
        }
        let Some(path) = &self.path else {
            *self.last_saved.borrow_mut() = Some(text);
            return;
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        if fs::write(path, format!("{text}\n")).is_ok() {
            *self.last_saved.borrow_mut() = Some(text);
        }
    }
}

fn config_path() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("MELODIC_CONFIG_DIR").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join("volume"));
    }
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("melodic").join("volume"));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("melodic")
                .join("volume")
        })
}

/// State remembered between runs in `state.json` (aside from the volume file).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedSession {
    #[serde(default)]
    pub source: Option<PathBuf>,
    #[serde(default)]
    pub track_path: Option<PathBuf>,
    #[serde(default)]
    pub position_secs: f64,
    #[serde(default)]
    pub shuffle: Option<bool>,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub sidebar_visible: Option<bool>,
}

/// Session preference store with asynchronous atomic writes.
pub struct SessionPrefs {
    path: Option<PathBuf>,
    initial: SavedSession,
    last_saved: RefCell<String>,
    writer: Option<Sender<String>>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for SessionPrefs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionPrefs")
            .field("enabled", &self.path.is_some())
            .finish_non_exhaustive()
    }
}

impl SessionPrefs {
    pub fn load() -> Self {
        Self::from_path(state_path())
    }

    pub fn disabled() -> Self {
        Self {
            path: None,
            initial: SavedSession::default(),
            last_saved: RefCell::new(String::new()),
            writer: None,
            worker: None,
        }
    }

    pub fn from_path(path: Option<PathBuf>) -> Self {
        let initial = path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<SavedSession>(&text).ok())
            .unwrap_or_default();
        let initial = SavedSession {
            position_secs: if initial.position_secs.is_finite() {
                initial.position_secs.max(0.0)
            } else {
                0.0
            },
            ..initial
        };
        let last_saved = serde_json::to_string(&initial).unwrap_or_default();
        let (writer, worker) = if let Some(path) = path.clone() {
            let (tx, rx) = mpsc::channel::<String>();
            let worker = thread::Builder::new()
                .name("melodic-prefs".to_string())
                .spawn(move || {
                    for text in rx {
                        write_atomic(&path, &text);
                    }
                })
                .ok();
            (worker.is_some().then_some(tx), worker)
        } else {
            (None, None)
        };
        Self {
            path,
            initial,
            last_saved: RefCell::new(last_saved),
            writer,
            worker,
        }
    }

    pub fn initial(&self) -> &SavedSession {
        &self.initial
    }

    /// Queue a session snapshot. Duplicate snapshots are ignored; file I/O happens on a worker
    /// thread using an atomic temp-file rename.
    pub fn save(&self, state: &SavedSession) {
        let Ok(text) = serde_json::to_string(state) else {
            return;
        };
        if *self.last_saved.borrow() == text {
            return;
        }
        if let Some(writer) = &self.writer {
            if writer.send(text.clone()).is_err() {
                return;
            }
            *self.last_saved.borrow_mut() = text;
        } else if self.path.is_none() {
            *self.last_saved.borrow_mut() = text;
        }
    }
}

impl Drop for SessionPrefs {
    fn drop(&mut self) {
        self.writer.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn write_atomic(path: &PathBuf, text: &str) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let temp = path.with_extension("json.tmp");
    if fs::write(&temp, text).is_ok() {
        let _ = fs::rename(&temp, path);
    }
}

fn state_path() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("MELODIC_CONFIG_DIR").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join("state.json"));
    }
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("melodic").join("state.json"));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("melodic")
                .join("state.json")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        env::temp_dir().join(format!(
            "melodic-prefs-test-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn saves_clamps_and_reloads_volume() {
        let path = temp_path("volume");
        let prefs = VolumePrefs::from_path(Some(path.clone()));
        assert_eq!(prefs.initial_volume(), None);

        prefs.save(67.34);
        assert_eq!(fs::read_to_string(&path).unwrap(), "67.3\n");
        let reloaded = VolumePrefs::from_path(Some(path.clone()));
        assert_eq!(reloaded.initial_volume(), Some(67.3));

        prefs.save(150.0);
        let reloaded = VolumePrefs::from_path(Some(path.clone()));
        assert_eq!(reloaded.initial_volume(), Some(100.0));
        prefs.save(-5.0);
        let reloaded = VolumePrefs::from_path(Some(path.clone()));
        assert_eq!(reloaded.initial_volume(), Some(0.0));

        fs::write(&path, "not a number\n").unwrap();
        assert_eq!(
            VolumePrefs::from_path(Some(path.clone())).initial_volume(),
            None
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn session_prefs_round_trip_and_deduplicate() {
        let path = temp_path("state.json");
        let prefs = SessionPrefs::from_path(Some(path.clone()));
        assert_eq!(prefs.initial(), &SavedSession::default());
        let state = SavedSession {
            source: Some(PathBuf::from("/music")),
            track_path: Some(PathBuf::from("/music/song.flac")),
            position_secs: 42.5,
            shuffle: Some(true),
            repeat: Some("all".to_string()),
            sidebar_visible: Some(false),
        };
        prefs.save(&state);
        prefs.save(&state);
        drop(prefs);
        let reloaded = SessionPrefs::from_path(Some(path.clone()));
        assert_eq!(reloaded.initial(), &state);
        let _ = fs::remove_file(path.clone());
        let _ = fs::remove_file(path.with_extension("json.tmp"));
    }

    #[test]
    fn disabled_session_prefs_never_touch_the_filesystem() {
        let path = temp_path("disabled-state.json");
        let prefs = SessionPrefs::disabled();
        prefs.save(&SavedSession::default());
        drop(prefs);
        assert!(!path.exists());
    }

    #[test]
    fn disabled_prefs_never_touch_the_filesystem() {
        let path = temp_path("disabled");
        let disabled = VolumePrefs::disabled();
        assert_eq!(disabled.initial_volume(), None);
        disabled.save(42.0);
        assert!(!path.exists());
    }
}
