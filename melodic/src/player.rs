//! Playback through mpv's JSON IPC interface.
//!
//! mpv owns the audio output and does the decoding, which keeps melodic's dependency surface small and
//! gives it broad format support. The UI thread sends commands and polls a shared snapshot plus an event
//! channel, so the terminal never blocks on the player.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

/// Default output volume when no saved volume is available.
pub const DEFAULT_VOLUME: f64 = 80.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaybackState {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub idle: bool,
    pub volume: f64,
    pub muted: bool,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            position: 0.0,
            duration: 0.0,
            paused: false,
            idle: true,
            volume: DEFAULT_VOLUME,
            muted: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    TrackEnded { generation: u64 },
    TrackFailed { generation: u64, message: String },
    BackendError { message: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerCommand {
    Play {
        generation: u64,
        path: PathBuf,
        duration: f64,
    },
    Pause,
    Resume,
    Stop,
    SeekAbsolute(f64),
    SetVolume(f64),
    SetMuted(bool),
    Quit,
}

#[derive(Debug)]
pub enum PlayerError {
    MpvNotFound(String),
    Spawn {
        program: String,
        source: std::io::Error,
    },
    ExitedEarly(std::process::ExitStatus),
    SocketTimeout(PathBuf),
    Io(std::io::Error),
}

impl fmt::Display for PlayerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MpvNotFound(program) => write!(
                formatter,
                "could not start '{program}': install mpv (https://mpv.io) or set MELODIC_MPV to its path"
            ),
            Self::Spawn { program, source } => {
                write!(formatter, "could not start '{program}': {source}")
            }
            Self::ExitedEarly(status) => write!(formatter, "mpv exited during startup ({status})"),
            Self::SocketTimeout(path) => {
                write!(
                    formatter,
                    "mpv did not open its control socket at {}",
                    path.display()
                )
            }
            Self::Io(error) => write!(formatter, "mpv IPC error: {error}"),
        }
    }
}

impl std::error::Error for PlayerError {}

/// The UI-side handle to the playback backend. Cheap to share behind an `Rc`.
pub struct Player {
    commands: Sender<PlayerCommand>,
    events: Receiver<PlayerEvent>,
    state: Arc<Mutex<PlaybackState>>,
    alive: Arc<AtomicBool>,
    backend: Option<std::thread::JoinHandle<()>>,
}

impl fmt::Debug for Player {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Player")
            .field("state", &self.snapshot())
            .finish_non_exhaustive()
    }
}

impl Player {
    /// Starts an mpv process at the default volume and connects to its IPC socket.
    pub fn spawn() -> Result<Self, PlayerError> {
        Self::spawn_with_volume(DEFAULT_VOLUME)
    }

    /// Starts an mpv process at `volume` (clamped to 0–100).
    pub fn spawn_with_volume(volume: f64) -> Result<Self, PlayerError> {
        imp::spawn(volume.clamp(0.0, 100.0))
    }

    /// A handle with no backend process, paired with the other ends of its channels. Tests drive
    /// playback events and read commands through the returned [`FakePlayer`].
    #[doc(hidden)]
    pub fn fake(initial: PlaybackState) -> (Self, FakePlayer) {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(initial));
        let alive = Arc::new(AtomicBool::new(true));
        let player = Self {
            commands: command_tx,
            events: event_rx,
            state: Arc::clone(&state),
            alive: Arc::clone(&alive),
            backend: None,
        };
        (
            player,
            FakePlayer {
                commands: command_rx,
                events: event_tx,
                state,
                alive,
            },
        )
    }

    pub fn snapshot(&self) -> PlaybackState {
        *lock(&self.state)
    }

    /// Whether the backend can still accept commands. False once mpv has exited or the IPC
    /// connection has been lost.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn drain_events(&self) -> Vec<PlayerEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }

    /// Load a track and start playing it from the beginning. Shared state is updated before the command
    /// reaches the backend, so polling the snapshot never shows the previous track's position.
    pub fn play(&self, generation: u64, path: PathBuf, duration: f64) {
        {
            let mut state = lock(&self.state);
            state.position = 0.0;
            state.duration = duration;
            state.paused = false;
            state.idle = false;
        }
        let _ = self.commands.send(PlayerCommand::Play {
            generation,
            path,
            duration,
        });
    }

    pub fn pause(&self) {
        lock(&self.state).paused = true;
        let _ = self.commands.send(PlayerCommand::Pause);
    }

    pub fn resume(&self) {
        lock(&self.state).paused = false;
        let _ = self.commands.send(PlayerCommand::Resume);
    }

    /// Stop playback and keep the loaded track. mpv becomes idle until the next `play`.
    pub fn stop(&self) {
        {
            let mut state = lock(&self.state);
            state.position = 0.0;
            state.paused = false;
            state.idle = true;
        }
        let _ = self.commands.send(PlayerCommand::Stop);
    }

    pub fn seek_absolute(&self, seconds: f64) {
        {
            let mut state = lock(&self.state);
            let upper = if state.duration > 0.0 {
                state.duration
            } else {
                seconds.max(0.0)
            };
            state.position = seconds.clamp(0.0, upper);
        }
        let _ = self.commands.send(PlayerCommand::SeekAbsolute(seconds));
    }

    pub fn set_volume(&self, volume: f64) {
        let volume = volume.clamp(0.0, 100.0);
        lock(&self.state).volume = volume;
        let _ = self.commands.send(PlayerCommand::SetVolume(volume));
    }

    pub fn set_muted(&self, muted: bool) {
        lock(&self.state).muted = muted;
        let _ = self.commands.send(PlayerCommand::SetMuted(muted));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.commands.send(PlayerCommand::Quit);
        if let Some(handle) = self.backend.take() {
            let _ = handle.join();
        }
    }
}

/// Test harness for [`Player::fake`].
#[doc(hidden)]
pub struct FakePlayer {
    pub commands: Receiver<PlayerCommand>,
    pub events: Sender<PlayerEvent>,
    pub state: Arc<Mutex<PlaybackState>>,
    alive: Arc<AtomicBool>,
}

impl FakePlayer {
    pub fn set_state(&self, change: impl FnOnce(&mut PlaybackState)) {
        change(&mut lock(&self.state));
    }

    pub fn send(&self, event: PlayerEvent) {
        let _ = self.events.send(event);
    }

    pub fn next_command(&self) -> Option<PlayerCommand> {
        self.commands.try_recv().ok()
    }

    pub fn die(&self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(unix)]
mod imp {
    use super::{PlaybackState, Player, PlayerCommand, PlayerError, PlayerEvent, lock};
    use serde_json::{Value, json};
    use std::fs;
    use std::io::{BufRead, BufReader, ErrorKind, Write};
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    enum Incoming {
        Line(String),
        Closed,
    }

    pub fn spawn(initial_volume: f64) -> Result<Player, PlayerError> {
        let program = std::env::var("MELODIC_MPV").unwrap_or_else(|_| "mpv".to_string());
        let socket_path = socket_path();
        let _ = fs::remove_file(&socket_path);

        let mut child = Command::new(&program)
            .args([
                "--no-config",
                "--no-terminal",
                "--really-quiet",
                "--msg-level=all=no",
                "--idle=yes",
                "--no-video",
                "--audio-display=no",
                "--keep-open=no",
                "--audio-client-name=melodic",
            ])
            .arg(format!("--volume={initial_volume}"))
            .arg(format!("--input-ipc-server={}", socket_path.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| {
                if source.kind() == ErrorKind::NotFound {
                    PlayerError::MpvNotFound(program.clone())
                } else {
                    PlayerError::Spawn {
                        program: program.clone(),
                        source,
                    }
                }
            })?;

        // The socket appears as soon as mpv's IPC server is listening.
        let deadline = Instant::now() + Duration::from_secs(4);
        let stream = loop {
            match UnixStream::connect(&socket_path) {
                Ok(stream) => break Some(stream),
                Err(_) => {
                    if let Ok(Some(status)) = child.try_wait() {
                        let _ = fs::remove_file(&socket_path);
                        return Err(PlayerError::ExitedEarly(status));
                    }
                    if Instant::now() >= deadline {
                        break None;
                    }
                    thread::sleep(Duration::from_millis(15));
                }
            }
        };
        let Some(stream) = stream else {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&socket_path);
            return Err(PlayerError::SocketTimeout(socket_path));
        };

        let reader_stream = stream.try_clone().map_err(PlayerError::Io)?;
        stream.set_nonblocking(false).map_err(PlayerError::Io)?;

        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let (line_tx, line_rx) = mpsc::channel();
        let state = Arc::new(std::sync::Mutex::new(PlaybackState {
            volume: initial_volume,
            ..PlaybackState::default()
        }));

        let reader = thread::spawn(move || {
            let mut reader = BufReader::new(reader_stream);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if line_tx
                            .send(Incoming::Line(std::mem::take(&mut line)))
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            }
            let _ = line_tx.send(Incoming::Closed);
        });

        let backend_state = Arc::clone(&state);
        let socket_for_backend = socket_path;
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let backend_alive = Arc::clone(&alive);
        let backend = thread::spawn(move || {
            backend_loop(
                stream,
                child,
                command_rx,
                event_tx,
                line_rx,
                backend_state,
                &socket_for_backend,
                reader,
            );
            backend_alive.store(false, std::sync::atomic::Ordering::SeqCst);
        });

        Ok(Player {
            commands: command_tx,
            events: event_rx,
            state,
            alive,
            backend: Some(backend),
        })
    }

    fn socket_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        std::env::temp_dir().join(format!("melodic-{}-{nanos:x}.sock", std::process::id()))
    }

    fn write_json(stream: &mut UnixStream, value: &Value) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        stream.write_all(&bytes)?;
        stream.flush()
    }

    fn command(stream: &mut UnixStream, args: Value) {
        let _ = write_json(stream, &json!({ "command": args }));
    }

    #[allow(clippy::too_many_arguments)]
    fn backend_loop(
        mut stream: UnixStream,
        mut child: Child,
        command_rx: Receiver<PlayerCommand>,
        event_tx: Sender<PlayerEvent>,
        line_rx: Receiver<Incoming>,
        state: Arc<std::sync::Mutex<PlaybackState>>,
        socket_path: &PathBuf,
        reader: thread::JoinHandle<()>,
    ) {
        for (id, property) in [
            (1, "time-pos"),
            (2, "duration"),
            (3, "pause"),
            (4, "volume"),
            (5, "mute"),
            (6, "core-idle"),
        ] {
            command(&mut stream, json!(["observe_property", id, property]));
        }

        let mut generation = 0u64;
        let mut backend_alive = true;

        'outer: loop {
            loop {
                match line_rx.try_recv() {
                    Ok(Incoming::Line(line)) => handle_line(&line, &state, &event_tx, generation),
                    Ok(Incoming::Closed) => {
                        backend_alive = false;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        backend_alive = false;
                        break;
                    }
                }
            }
            if !backend_alive {
                let _ = event_tx.send(PlayerEvent::BackendError {
                    message: "lost connection to mpv".to_string(),
                });
                break;
            }

            match command_rx.recv_timeout(Duration::from_millis(10)) {
                Ok(PlayerCommand::Quit) => break 'outer,
                Ok(player_command) => apply_command(
                    player_command,
                    &mut stream,
                    &state,
                    &event_tx,
                    &mut generation,
                ),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break 'outer,
            }
        }

        command(&mut stream, json!(["quit"]));
        drop(stream);

        // Give mpv a moment to quit cleanly, then make sure it cannot outlive the app.
        let deadline = Instant::now() + Duration::from_millis(600);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
        let _ = reader.join();
        let _ = fs::remove_file(socket_path);
    }

    fn apply_command(
        player_command: PlayerCommand,
        stream: &mut UnixStream,
        state: &Arc<std::sync::Mutex<PlaybackState>>,
        event_tx: &Sender<PlayerEvent>,
        generation: &mut u64,
    ) {
        match player_command {
            PlayerCommand::Play {
                generation: new_generation,
                path,
                duration,
            } => {
                *generation = new_generation;
                let Some(path) = path.to_str() else {
                    let _ = event_tx.send(PlayerEvent::TrackFailed {
                        generation: new_generation,
                        message: "the file path is not valid UTF-8".to_string(),
                    });
                    return;
                };
                {
                    let mut snapshot = lock(state);
                    snapshot.position = 0.0;
                    snapshot.duration = duration;
                    snapshot.paused = false;
                    snapshot.idle = false;
                }
                command(stream, json!(["loadfile", path, "replace"]));
                command(stream, json!(["set_property", "pause", false]));
            }
            PlayerCommand::Pause => {
                lock(state).paused = true;
                command(stream, json!(["set_property", "pause", true]));
            }
            PlayerCommand::Resume => {
                lock(state).paused = false;
                command(stream, json!(["set_property", "pause", false]));
            }
            PlayerCommand::Stop => {
                {
                    let mut snapshot = lock(state);
                    snapshot.position = 0.0;
                    snapshot.paused = false;
                    snapshot.idle = true;
                }
                command(stream, json!(["stop"]));
            }
            PlayerCommand::SeekAbsolute(seconds) => {
                let target = seconds.max(0.0);
                lock(state).position = target;
                command(stream, json!(["seek", target, "absolute"]));
            }
            PlayerCommand::SetVolume(volume) => {
                let volume = volume.clamp(0.0, 100.0);
                lock(state).volume = volume;
                command(stream, json!(["set_property", "volume", volume]));
            }
            PlayerCommand::SetMuted(muted) => {
                lock(state).muted = muted;
                command(stream, json!(["set_property", "mute", muted]));
            }
            PlayerCommand::Quit => {}
        }
    }

    fn handle_line(
        line: &str,
        state: &Arc<std::sync::Mutex<PlaybackState>>,
        event_tx: &Sender<PlayerEvent>,
        generation: u64,
    ) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if let Some(event) = message.get("event").and_then(Value::as_str) {
            match event {
                "property-change" => {
                    if let Some(id) = message.get("id").and_then(Value::as_i64) {
                        apply_property(state, id, message.get("data").unwrap_or(&Value::Null));
                    }
                }
                "end-file" => {
                    let reason = message.get("reason").and_then(Value::as_str).unwrap_or("");
                    match reason {
                        "eof" => {
                            let mut snapshot = lock(state);
                            snapshot.idle = true;
                            snapshot.paused = false;
                            if snapshot.duration > 0.0 {
                                snapshot.position = snapshot.duration;
                            }
                            drop(snapshot);
                            let _ = event_tx.send(PlayerEvent::TrackEnded { generation });
                        }
                        "error" => {
                            let error = message
                                .get("error")
                                .and_then(Value::as_str)
                                .or_else(|| message.get("file_error").and_then(Value::as_str))
                                .unwrap_or("mpv could not open the file")
                                .to_string();
                            let mut snapshot = lock(state);
                            snapshot.idle = true;
                            snapshot.paused = false;
                            drop(snapshot);
                            let _ = event_tx.send(PlayerEvent::TrackFailed {
                                generation,
                                message: error,
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_property(state: &Arc<std::sync::Mutex<PlaybackState>>, id: i64, data: &Value) {
        let mut snapshot = lock(state);
        match (id, data) {
            (1, Value::Number(number)) => {
                if let Some(position) = number.as_f64().filter(|value| value.is_finite()) {
                    snapshot.position = position.max(0.0);
                }
            }
            (2, Value::Number(number)) => {
                if let Some(duration) = number
                    .as_f64()
                    .filter(|value| value.is_finite() && *value > 0.0)
                {
                    snapshot.duration = duration;
                }
            }
            (3, Value::Bool(paused)) => snapshot.paused = *paused,
            (4, Value::Number(number)) => {
                if let Some(volume) = number.as_f64().filter(|value| value.is_finite()) {
                    snapshot.volume = volume.clamp(0.0, 100.0);
                }
            }
            (5, Value::Bool(muted)) => snapshot.muted = *muted,
            (6, Value::Bool(idle)) => snapshot.idle = *idle,
            _ => {}
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn property_messages_update_only_their_field() {
            let state = Arc::new(std::sync::Mutex::new(PlaybackState::default()));
            apply_property(&state, 1, &json!(12.5));
            apply_property(&state, 2, &json!(180.0));
            apply_property(&state, 3, &json!(true));
            apply_property(&state, 4, &json!(55.0));
            apply_property(&state, 5, &json!(true));
            apply_property(&state, 6, &json!(false));
            {
                let snapshot = lock(&state);
                assert_eq!(snapshot.position, 12.5);
                assert_eq!(snapshot.duration, 180.0);
                assert!(snapshot.paused);
                assert_eq!(snapshot.volume, 55.0);
                assert!(snapshot.muted);
                assert!(!snapshot.idle);
            }

            // Nulls, wrong types, and out-of-range volumes do not corrupt the snapshot.
            apply_property(&state, 1, &Value::Null);
            apply_property(&state, 4, &json!(900.0));
            apply_property(&state, 2, &json!(-4.0));
            let snapshot = lock(&state);
            assert_eq!(snapshot.position, 12.5);
            assert_eq!(snapshot.volume, 100.0);
            assert_eq!(snapshot.duration, 180.0);
        }

        #[test]
        #[ignore = "spawns mpv and needs a working audio output"]
        fn mpv_plays_a_wav_to_eof() {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos());
            let path = std::env::temp_dir().join(format!("melodic-e2e-{nanos}.wav"));
            let sample_rate = 8_000u32;
            let frames = 3_200u32; // 0.4 s
            let data_len = frames * 2;
            let mut bytes = Vec::new();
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
                let sample = (((frame as f32) * 0.2).sin() * 3_000.0) as i16;
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            fs::write(&path, bytes).unwrap();

            let player = super::super::Player::spawn().expect("mpv should start");
            player.play(7, path.clone(), 0.4);
            let deadline = Instant::now() + Duration::from_secs(6);
            let mut ended = false;
            let mut failed = None;
            while Instant::now() < deadline && !ended {
                for event in player.drain_events() {
                    match event {
                        PlayerEvent::TrackEnded { generation: 7 } => ended = true,
                        PlayerEvent::TrackFailed { message, .. } => failed = Some(message),
                        PlayerEvent::BackendError { message } => failed = Some(message),
                        _ => {}
                    }
                }
                if failed.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            let snapshot = player.snapshot();
            drop(player);
            let _ = fs::remove_file(&path);
            assert!(failed.is_none(), "mpv reported a failure: {failed:?}");
            assert!(ended, "track did not finish; snapshot = {snapshot:?}");
            assert!(
                snapshot.duration > 0.3,
                "duration was not observed: {snapshot:?}"
            );
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use super::{Player, PlayerError};

    pub fn spawn(_initial_volume: f64) -> Result<Player, PlayerError> {
        Err(PlayerError::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the mpv IPC backend currently supports Unix sockets only",
        )))
    }
}
