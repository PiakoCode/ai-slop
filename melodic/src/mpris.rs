//! MPRIS2 service: exposes melodic on the session bus as `org.mpris.MediaPlayer2.melodic`.
//!
//! The D-Bus server runs on its own thread with a current-thread Tokio runtime. The terminal UI
//! never touches D-Bus directly: it sends [`MprisUpdate`] values to the worker and drains
//! [`MprisControl`] requests that desktop media controls (or `playerctl`) send back.

use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player, Time, Volume};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Everything MPRIS clients read as player properties.
#[derive(Clone, Debug, PartialEq)]
pub struct MprisState {
    pub playback_status: PlaybackStatus,
    pub loop_status: LoopStatus,
    pub shuffle: bool,
    /// Linear volume from 0.0 to 1.0.
    pub volume: f64,
    pub metadata: Metadata,
    pub position_us: i64,
}

impl MprisState {
    /// Whether the announced properties match. Position is intentionally excluded: it changes
    /// constantly and is read on demand through the `Position` property instead of emitting
    /// `PropertiesChanged` every tick.
    pub fn same_properties(&self, other: &Self) -> bool {
        self.playback_status == other.playback_status
            && self.loop_status == other.loop_status
            && self.shuffle == other.shuffle
            && (self.volume - other.volume).abs() < 1e-6
            && self.metadata == other.metadata
    }
}

/// Messages from the UI thread to the MPRIS worker.
#[derive(Clone, Debug, PartialEq)]
pub enum MprisUpdate {
    State(MprisState),
    Position {
        micros: i64,
        /// Emit the `Seeked` signal after updating the position.
        seeked: bool,
    },
    Shutdown,
}

/// Requests from MPRIS clients, applied on the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub enum MprisControl {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    SeekByMicros(i64),
    SetPosition { track_id: String, micros: i64 },
    SetLoopStatus(LoopStatus),
    SetShuffle(bool),
    SetVolume(f64),
    Quit,
}

pub struct MprisService {
    updates: Option<UnboundedSender<MprisUpdate>>,
    controls: Receiver<MprisControl>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for MprisService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MprisService")
            .field("enabled", &self.updates.is_some())
            .finish_non_exhaustive()
    }
}

impl MprisService {
    /// Start the D-Bus service on a background thread. If the session bus is unavailable or the
    /// name is already taken, the worker simply exits and the UI keeps working without MPRIS.
    pub fn spawn() -> Self {
        let (update_tx, update_rx) = unbounded_channel();
        let (control_tx, control_rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("melodic-mpris".to_string())
            .spawn(move || worker(update_rx, control_tx))
            .ok();
        Self {
            updates: Some(update_tx),
            controls: control_rx,
            thread,
        }
    }

    /// A service with no thread, for tests and headless use.
    pub fn disabled() -> Self {
        let (_, control_rx) = mpsc::channel();
        Self {
            updates: None,
            controls: control_rx,
            thread: None,
        }
    }

    pub fn update(&self, update: MprisUpdate) {
        if let Some(updates) = &self.updates {
            let _ = updates.send(update);
        }
    }

    pub fn drain_controls(&self) -> Vec<MprisControl> {
        let mut controls = Vec::new();
        while let Ok(control) = self.controls.try_recv() {
            controls.push(control);
        }
        controls
    }

    /// A fake service whose outgoing updates can be read and whose incoming controls can be sent
    /// by a test without touching D-Bus.
    #[cfg(test)]
    pub fn fake() -> (Self, UnboundedReceiver<MprisUpdate>, Sender<MprisControl>) {
        let (update_tx, update_rx) = unbounded_channel();
        let (control_tx, control_rx) = mpsc::channel();
        (
            Self {
                updates: Some(update_tx),
                controls: control_rx,
                thread: None,
            },
            update_rx,
            control_tx,
        )
    }
}

impl Drop for MprisService {
    fn drop(&mut self) {
        if let Some(updates) = self.updates.take() {
            let _ = updates.send(MprisUpdate::Shutdown);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The MPRIS track ID used for a library entry. It only needs to be a valid D-Bus object path
/// and unique within this player.
pub fn track_object_path(index: usize) -> String {
    format!("/com/melodic/track/{index}")
}

/// A `file://` URI for a local path, percent-encoding everything outside the URL path-safe set.
pub fn file_url(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    let mut url = String::with_capacity("file://".len() + text.len());
    url.push_str("file://");
    for byte in text.bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~');
        if safe {
            url.push(byte as char);
        } else {
            url.push('%');
            url.push_str(&format!("{byte:02X}"));
        }
    }
    url
}

fn worker(mut updates: UnboundedReceiver<MprisUpdate>, controls: Sender<MprisControl>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async move {
        let Ok(player) = build_player().await else {
            return;
        };
        install_callbacks(&player, controls);
        let server = player.run();
        tokio::task::spawn_local(server);

        while let Some(update) = updates.recv().await {
            match update {
                MprisUpdate::State(state) => apply_state(&player, state).await,
                MprisUpdate::Position { micros, seeked } => {
                    let position = Time::from_micros(micros.max(0));
                    player.set_position(position);
                    if seeked {
                        let _ = player.seeked(position).await;
                    }
                }
                MprisUpdate::Shutdown => break,
            }
        }
        drop(player);
    });
}

async fn build_player() -> mpris_server::zbus::Result<Player> {
    Player::builder("melodic")
        .identity("melodic")
        .desktop_entry("melodic")
        .supported_uri_schemes(["file"])
        .supported_mime_types([
            "audio/mpeg",
            "audio/flac",
            "audio/wav",
            "audio/ogg",
            "audio/opus",
            "audio/mp4",
            "audio/aac",
        ])
        .can_quit(true)
        .can_raise(false)
        .has_track_list(false)
        .can_go_next(true)
        .can_go_previous(true)
        .can_play(true)
        .can_pause(true)
        .can_seek(true)
        .can_control(true)
        .rate(1.0)
        .minimum_rate(1.0)
        .maximum_rate(1.0)
        .build()
        .await
}

fn install_callbacks(player: &Player, controls: Sender<MprisControl>) {
    macro_rules! connect {
        ($method:ident, $control:expr) => {{
            let controls = controls.clone();
            player.$method(move |_player| {
                let _ = controls.send($control);
            });
        }};
    }

    connect!(connect_play, MprisControl::Play);
    connect!(connect_pause, MprisControl::Pause);
    connect!(connect_play_pause, MprisControl::PlayPause);
    connect!(connect_stop, MprisControl::Stop);
    connect!(connect_next, MprisControl::Next);
    connect!(connect_previous, MprisControl::Previous);
    connect!(connect_quit, MprisControl::Quit);

    {
        let controls = controls.clone();
        player.connect_seek(move |_player, offset: Time| {
            let _ = controls.send(MprisControl::SeekByMicros(offset.as_micros()));
        });
    }
    {
        let controls = controls.clone();
        player.connect_set_position(move |_player, track_id, position: Time| {
            let _ = controls.send(MprisControl::SetPosition {
                track_id: track_id.to_string(),
                micros: position.as_micros(),
            });
        });
    }
    {
        let controls = controls.clone();
        player.connect_set_loop_status(move |_player, status: LoopStatus| {
            let _ = controls.send(MprisControl::SetLoopStatus(status));
        });
    }
    {
        let controls = controls.clone();
        player.connect_set_shuffle(move |_player, shuffle: bool| {
            let _ = controls.send(MprisControl::SetShuffle(shuffle));
        });
    }
    {
        let controls = controls.clone();
        player.connect_set_volume(move |_player, volume: Volume| {
            let _ = controls.send(MprisControl::SetVolume(volume));
        });
    }
}

async fn apply_state(player: &Player, state: MprisState) {
    // Metadata first so a PlaybackStatus change to Playing already shows the new track.
    let _ = player.set_metadata(state.metadata).await;
    player.set_position(Time::from_micros(state.position_us.max(0)));
    let _ = player.set_volume(state.volume.clamp(0.0, 1.0)).await;
    let _ = player.set_loop_status(state.loop_status).await;
    let _ = player.set_shuffle(state.shuffle).await;
    let _ = player.set_playback_status(state.playback_status).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpris_server::{Metadata, TrackId};

    fn state(title: &str, position_us: i64) -> MprisState {
        MprisState {
            playback_status: PlaybackStatus::Playing,
            loop_status: LoopStatus::None,
            shuffle: false,
            volume: 0.8,
            metadata: Metadata::builder()
                .trackid(TrackId::try_from("/com/melodic/track/0").unwrap())
                .title(title)
                .build(),
            position_us,
        }
    }

    #[test]
    fn property_comparison_ignores_position_but_detects_real_changes() {
        let base = state("Song", 0);
        let later = state("Song", 42_000_000);
        assert!(base.same_properties(&later));

        let mut other_title = later.clone();
        other_title.metadata = state("Other", 0).metadata;
        assert!(!base.same_properties(&other_title));

        let mut paused = later.clone();
        paused.playback_status = PlaybackStatus::Paused;
        assert!(!base.same_properties(&paused));

        let mut louder = later.clone();
        louder.volume = 0.81;
        assert!(!base.same_properties(&louder));

        let mut shuffled = later.clone();
        shuffled.shuffle = true;
        assert!(!base.same_properties(&shuffled));

        let mut looping = later.clone();
        looping.loop_status = LoopStatus::Track;
        assert!(!base.same_properties(&looping));
    }

    #[test]
    fn file_urls_escape_spaces_and_non_ascii_bytes() {
        assert_eq!(
            file_url(std::path::Path::new("/music/Album 1/01 - Song.flac")),
            "file:///music/Album%201/01%20-%20Song.flac"
        );
        assert_eq!(
            file_url(std::path::Path::new("/music/夜曲.mp3")),
            "file:///music/%E5%A4%9C%E6%9B%B2.mp3"
        );
        assert_eq!(track_object_path(12), "/com/melodic/track/12");
    }

    #[test]
    fn disabled_service_accepts_updates_and_has_no_controls() {
        let service = MprisService::disabled();
        service.update(MprisUpdate::Position {
            micros: 1,
            seeked: false,
        });
        assert!(service.drain_controls().is_empty());
    }
}
