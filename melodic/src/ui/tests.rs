use super::*;
use crate::library::{dominant_cover_color, load_cover};
use crate::player::{FakePlayer, PlaybackState, PlayerCommand};
use opentui::testing::TestApp;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use tokio::sync::mpsc::UnboundedReceiver;

fn sample_tracks(count: usize) -> Vec<Track> {
    (0..count)
        .map(|index| Track {
            path: PathBuf::from(format!(
                "/music/Album/{:02} - Song {}.flac",
                index + 1,
                index + 1
            )),
            title: format!("Song {}", index + 1),
            artist: Some(if index % 2 == 0 { "M83" } else { "The xx" }.to_string()),
            album: Some("Album".to_string()),
            duration: Some(Duration::from_secs(245)),
            format: "FLAC".to_string(),
            track_no: Some(index as u32 + 1),
            cover: None,
        })
        .collect()
}

struct Harness {
    app: TestApp,
    ui: Rc<Ui>,
    fake: FakePlayer,
    mpris_updates: RefCell<UnboundedReceiver<MprisUpdate>>,
    mpris_controls: Sender<MprisControl>,
}

impl Harness {
    fn new(width: u16, height: u16, tracks: usize) -> Self {
        Self::from_tracks(width, height, sample_tracks(tracks))
    }

    fn from_tracks(width: u16, height: u16, tracks: Vec<Track>) -> Self {
        Self::from_tracks_with_nerd_font(width, height, tracks, false)
    }

    fn from_tracks_with_nerd_font(
        width: u16,
        height: u16,
        tracks: Vec<Track>,
        nerd_font: bool,
    ) -> Self {
        Self::from_tracks_with_prefs(width, height, tracks, nerd_font, VolumePrefs::disabled())
    }

    fn from_tracks_with_prefs(
        width: u16,
        height: u16,
        tracks: Vec<Track>,
        nerd_font: bool,
        volume_prefs: VolumePrefs,
    ) -> Self {
        Self::from_tracks_with_all_prefs(
            width,
            height,
            tracks,
            nerd_font,
            volume_prefs,
            SessionPrefs::disabled(),
        )
    }

    fn from_tracks_with_all_prefs(
        width: u16,
        height: u16,
        tracks: Vec<Track>,
        nerd_font: bool,
        volume_prefs: VolumePrefs,
        session_prefs: SessionPrefs,
    ) -> Self {
        let app = TestApp::new(width, height);
        let (player, fake) = Player::fake(PlaybackState::default());
        let (mpris, mpris_rx, mpris_tx) = MprisService::fake();
        let ui = build_ui(
            &app,
            tracks,
            player,
            mpris,
            nerd_font,
            volume_prefs,
            session_prefs,
        );
        Self {
            app,
            ui,
            fake,
            mpris_updates: RefCell::new(mpris_rx),
            mpris_controls: mpris_tx,
        }
    }

    fn mpris_updates(&self) -> Vec<MprisUpdate> {
        let mut updates = Vec::new();
        while let Ok(update) = self.mpris_updates.borrow_mut().try_recv() {
            updates.push(update);
        }
        updates
    }

    fn mpris_states(&self) -> Vec<MprisState> {
        self.mpris_updates()
            .into_iter()
            .filter_map(|update| match update {
                MprisUpdate::State(state) => Some(state),
                _ => None,
            })
            .collect()
    }

    fn last_mpris_state(&self) -> Option<MprisState> {
        self.mpris_states().pop()
    }

    fn send_mpris(&self, control: MprisControl) {
        self.mpris_controls.send(control).unwrap();
        self.tick();
    }

    fn commands(&self) -> Vec<PlayerCommand> {
        let mut commands = Vec::new();
        while let Ok(command) = self.fake.commands.try_recv() {
            commands.push(command);
        }
        commands
    }

    fn plays(&self) -> Vec<(u64, String)> {
        self.commands()
            .into_iter()
            .filter_map(|command| match command {
                PlayerCommand::Play {
                    generation, path, ..
                } => Some((
                    generation,
                    path.file_name().unwrap().to_string_lossy().into_owned(),
                )),
                _ => None,
            })
            .collect()
    }

    fn last_play(&self) -> Option<(u64, String)> {
        self.plays().pop()
    }

    fn tick(&self) {
        self.app.advance(Duration::from_millis(TICK_MS));
    }

    fn resize(&self, width: u16, height: u16) {
        self.app.resize(width, height);
        self.app
            .advance(Duration::from_millis(RESIZE_SETTLE_MS + 10));
    }

    /// Pump cover-worker results until `condition` holds, or fail after a generous timeout.
    fn wait_for(&self, mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.ui.pump_cover_results();
            if condition() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the cover worker"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_for_main_cover(&self) {
        let generation = self.ui.model.borrow().generation;
        self.wait_for(|| self.ui.cover_settled_generation.get() == Some(generation));
    }

    fn screen(&self) -> String {
        self.app.render().text()
    }

    fn current(&self) -> Option<usize> {
        self.ui.model.borrow().current
    }

    fn selected(&self) -> usize {
        self.ui.model.borrow().selected
    }
}

#[test]
fn renders_cover_stage_control_bar_and_hidden_sidebar() {
    let harness = Harness::new(100, 30, 8);
    let screen = harness.screen();
    for expected in [
        "NO COVER ART",
        "Nothing playing",
        "SHUFFLE  OFF",
        "REPEAT  OFF",
        "00:00",
        "--:--",
        "80%",
        "tab list",
        "space pause",
        "q quit",
    ] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} in:\n{screen}"
        );
    }
    // The song list is visible on startup and focused on the list.
    assert!(harness.ui.sidebar.is_visible());
    assert!(harness.ui.library_list.is_focused());
    for expected in [
        "Library",
        "Song 1",
        "M83",
        "04:05",
        "8 tracks",
        "Search music…",
        "NO COVER ART",
    ] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} with sidebar shown:\n{screen}"
        );
    }
    assert!(!screen.contains("Keyboard Shortcuts"));

    // Tab on the list hides the sidebar and drops focus.
    harness.app.press("tab");
    let screen = harness.screen();
    assert!(!screen.contains("Library"));
    assert!(!screen.contains("Song 1"));
    assert!(!harness.ui.library_list.is_focused());
    assert!(!harness.ui.search.is_focused());
}

#[test]
fn enter_plays_space_pauses_and_arrows_seek() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    assert_eq!(harness.plays(), vec![(1, "01 - Song 1.flac".to_string())]);
    assert_eq!(harness.current(), Some(0));
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);

    let screen = harness.screen();
    for expected in [
        "▶ Song 1 — M83",
        "SHUFFLE  OFF",
        "REPEAT  OFF",
        "00:00",
        "04:05",
    ] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} in:\n{screen}"
        );
    }

    // Telemetry from the backend drives the progress display while playing.
    harness.fake.set_state(|state| {
        state.position = 30.4;
        state.duration = 245.0;
    });
    harness.tick();
    assert!((harness.ui.model.borrow().position - 30.4).abs() < 0.01);
    let screen = harness.screen();
    assert!(
        screen.contains("00:30"),
        "missing elapsed time in:\n{screen}"
    );
    assert!(screen.contains("04:05"), "missing duration in:\n{screen}");

    harness.app.press("space");
    assert_eq!(harness.commands(), vec![PlayerCommand::Pause]);
    assert_eq!(harness.ui.model.borrow().status, Status::Paused);

    harness.app.press("space");
    assert_eq!(harness.commands(), vec![PlayerCommand::Resume]);
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);

    harness.app.press("left");
    assert_eq!(harness.commands(), vec![PlayerCommand::SeekAbsolute(25.4)]);
    assert!((harness.ui.model.borrow().position - 25.4).abs() < 0.01);

    harness.app.press("right");
    harness.app.press("right");
    assert!(matches!(
        harness.commands().as_slice(),
        [
            PlayerCommand::SeekAbsolute(30.4),
            PlayerCommand::SeekAbsolute(35.4)
        ]
    ));

    // Seeking is clamped to the track bounds.
    harness.fake.set_state(|state| state.position = 243.0);
    harness.tick();
    harness.app.press("right");
    assert_eq!(harness.commands(), vec![PlayerCommand::SeekAbsolute(245.0)]);
}

#[test]
fn next_and_previous_track_and_restart_after_three_seconds() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    harness.commands();
    harness.app.press("n");
    assert_eq!(
        harness.last_play(),
        Some((2, "02 - Song 2.flac".to_string()))
    );
    harness.app.press("n");
    assert_eq!(
        harness.last_play(),
        Some((3, "03 - Song 3.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(2));

    harness.app.press("p");
    assert_eq!(
        harness.last_play(),
        Some((4, "02 - Song 2.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(1));

    harness.fake.set_state(|state| state.position = 12.0);
    harness.tick();
    harness.app.press("p");
    assert_eq!(harness.commands(), vec![PlayerCommand::SeekAbsolute(0.0)]);
    assert_eq!(harness.current(), Some(1));
    assert_eq!(harness.ui.model.borrow().position, 0.0);

    // At the first track, previous wraps to the last one.
    harness.ui.model.borrow_mut().position = 0.0;
    harness.fake.set_state(|state| state.position = 0.0);
    harness.app.press("p");
    assert_eq!(
        harness.last_play().map(|(_, name)| name),
        Some("01 - Song 1.flac".to_string())
    );
    harness.app.press("p");
    assert_eq!(
        harness.last_play().map(|(_, name)| name),
        Some("04 - Song 4.flac".to_string())
    );
    // Next at the last track wraps manually, even with repeat off.
    harness.app.press("n");
    assert_eq!(
        harness.last_play().map(|(_, name)| name),
        Some("01 - Song 1.flac".to_string())
    );
}

#[test]
fn previous_restarting_track_announces_seek_to_mpris() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    harness.commands();
    harness.mpris_updates();
    harness.fake.set_state(|state| state.position = 12.0);
    harness.tick();

    harness.send_mpris(MprisControl::Previous);
    assert_eq!(harness.commands(), vec![PlayerCommand::SeekAbsolute(0.0)]);
    assert_eq!(harness.ui.model.borrow().position, 0.0);
    assert!(harness.mpris_updates().iter().any(|update| matches!(
        update,
        MprisUpdate::Position {
            micros: 0,
            seeked: true
        }
    )));
}

#[test]
fn release_advances_and_stops_at_the_end_when_repeat_is_off() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    harness.commands();

    harness.fake.send(PlayerEvent::TrackEnded { generation: 1 });
    harness.tick();
    assert_eq!(
        harness.last_play(),
        Some((2, "02 - Song 2.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(1));
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);

    // Repeat all wraps around to the first track.
    harness.app.press("r");
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::All);
    harness.app.press("end");
    harness.app.press("enter");
    harness.commands();
    let generation = harness.ui.model.borrow().generation;
    assert_eq!(harness.current(), Some(3));
    harness.fake.send(PlayerEvent::TrackEnded { generation });
    harness.tick();
    assert_eq!(
        harness.last_play(),
        Some((generation + 1, "01 - Song 1.flac".to_string()))
    );

    // Repeat off: the queue ends and stops on the last track.
    harness.app.press("r");
    harness.app.press("r");
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::Off);
    harness.app.press("end");
    harness.app.press("enter");
    harness.commands();
    let generation = harness.ui.model.borrow().generation;
    harness.fake.send(PlayerEvent::TrackEnded { generation });
    harness.tick();
    assert!(harness.commands().is_empty());
    {
        let model = harness.ui.model.borrow();
        assert_eq!(model.status, Status::Stopped);
        assert_eq!(model.current, Some(3));
        assert!((model.position - 245.0).abs() < 0.01);
        assert!(model.error.is_none());
    }
    // Space restarts the track that just ended.
    harness.app.press("space");
    assert_eq!(
        harness.last_play(),
        Some((generation + 1, "04 - Song 4.flac".to_string()))
    );
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);
}

#[test]
fn repeat_one_replays_the_same_track_but_manual_next_still_moves_on() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("r");
    harness.app.press("r");
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::One);
    harness.app.press("enter");
    harness.commands();

    harness.fake.send(PlayerEvent::TrackEnded { generation: 1 });
    harness.tick();
    assert_eq!(
        harness.last_play(),
        Some((2, "01 - Song 1.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(0));

    harness.app.press("n");
    assert_eq!(
        harness.last_play(),
        Some((3, "02 - Song 2.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(1));
}

#[test]
fn a_failed_track_shows_an_error_without_advancing() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    harness.commands();
    harness.fake.send(PlayerEvent::TrackFailed {
        generation: 1,
        message: "unrecognized file format".to_string(),
    });
    harness.tick();
    assert!(harness.commands().is_empty());
    let model = harness.ui.model.borrow();
    assert_eq!(model.status, Status::Stopped);
    assert_eq!(model.current, Some(0));
    let error = model.error.clone().expect("an error should be shown");
    assert!(error.contains("Song 1") && error.contains("unrecognized file format"));
    drop(model);
    let screen = harness.screen();
    assert!(
        screen.contains("couldn't play"),
        "missing error in:\n{screen}"
    );
    assert!(
        screen.contains("unrecognized file"),
        "missing error in:\n{screen}"
    );

    // Starting a healthy track clears the notice.
    harness.app.press("down");
    harness.app.press("enter");
    assert!(harness.ui.model.borrow().error.is_none());
    assert!(!harness.screen().contains("couldn't play"));
}

#[test]
fn shuffle_plays_every_track_once_before_stopping() {
    let harness = Harness::new(100, 30, 6);
    harness.app.press("s");
    assert!(harness.ui.model.borrow().shuffle);
    assert!(harness.screen().contains("SHUFFLE  ON"));
    assert!(harness.commands().is_empty());

    harness.app.press("enter");
    harness.commands();
    let mut order = vec![harness.current().unwrap()];
    for _ in 0..5 {
        let generation = harness.ui.model.borrow().generation;
        harness.fake.send(PlayerEvent::TrackEnded { generation });
        harness.tick();
        order.push(harness.current().unwrap());
        assert!(
            harness.last_play().is_some(),
            "shuffle should keep playing until the bag is empty"
        );
    }
    order.sort_unstable();
    assert_eq!(order, vec![0, 1, 2, 3, 4, 5]);

    let generation = harness.ui.model.borrow().generation;
    harness.fake.send(PlayerEvent::TrackEnded { generation });
    harness.tick();
    assert!(harness.commands().is_empty());
    assert_eq!(harness.ui.model.borrow().status, Status::Stopped);
}

#[test]
fn search_filters_live_plays_with_enter_and_clears_on_escape() {
    let harness = Harness::new(100, 30, 6);
    harness.app.press("/");
    assert!(harness.ui.search.is_focused());

    // Shortcuts are typed into the field instead of triggering actions while searching.
    harness.app.type_text("q");
    assert!(!harness.app.is_quitting());
    assert_eq!(harness.ui.model.borrow().query, "q");
    harness.app.press("escape");
    assert!(harness.ui.model.borrow().query.is_empty());
    assert!(!harness.ui.search.is_focused());

    harness.app.press("/");
    harness.app.type_text("xx");
    assert_eq!(harness.ui.model.borrow().view, vec![1, 3, 5]);
    assert!(harness.screen().contains("3 of 6 tracks"));
    harness.app.press("down");
    assert_eq!(harness.selected(), 1);
    harness.app.press("enter");
    assert!(!harness.ui.search.is_focused());
    assert_eq!(
        harness.last_play(),
        Some((1, "04 - Song 4.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(3));
    let screen = harness.screen();
    assert!(
        screen.contains("▶ Song 4 — The xx"),
        "missing playing track title in:\n{screen}"
    );
    // Playing from search keeps the sidebar open on the filtered list.
    assert!(
        screen.contains("3 of 6 tracks"),
        "missing filtered count:\n{screen}"
    );

    // Escape from the list clears the active filter and restores the whole library.
    harness.app.press("escape");
    assert!(harness.ui.model.borrow().query.is_empty());
    assert_eq!(harness.ui.model.borrow().view.len(), 6);
    assert_eq!(harness.ui.search.value(), "");

    // A search with no matches shows an empty state and Enter does nothing there.
    harness.commands();
    harness.app.press("/");
    harness.app.type_text("zzz");
    assert!(harness.ui.model.borrow().view.is_empty());
    let screen = harness.screen();
    assert!(
        screen.contains("No matches") || screen.contains("No tracks match your search"),
        "missing empty state in:\n{screen}"
    );
    assert!(
        screen.contains("Esc to clear filter"),
        "missing empty-state hint:\n{screen}"
    );
    assert!(screen.contains("0 of 6 tracks"));
    harness.app.press("enter");
    assert!(harness.commands().is_empty());
}

#[test]
fn tab_toggles_the_sidebar_and_moves_focus_between_list_and_search() {
    let harness = Harness::new(100, 30, 6);
    assert!(harness.ui.sidebar.is_visible());
    assert!(harness.ui.library_list.is_focused());

    // Shift+Tab moves focus from the list to the search field.
    harness.app.press("shift+tab");
    assert!(harness.ui.search.is_focused());
    harness.app.type_text("m83");
    assert_eq!(harness.ui.model.borrow().view, vec![0, 2, 4]);

    // Tab from search returns to the list and keeps the sidebar open.
    harness.app.press("tab");
    assert!(!harness.ui.search.is_focused());
    assert!(harness.ui.library_list.is_focused());
    assert!(harness.ui.sidebar.is_visible());
    harness.app.press("down");
    assert_eq!(harness.selected(), 1);
    harness.app.press("enter");
    assert_eq!(harness.current(), Some(2));
    assert!(harness.ui.sidebar.is_visible());

    // Tab on the list closes the sidebar and drops focus; playback keys still work.
    harness.app.press("tab");
    assert!(!harness.ui.sidebar.is_visible());
    assert!(!harness.ui.library_list.is_focused());
    harness.app.press("n");
    assert_eq!(
        harness.last_play().map(|(_, name)| name),
        Some("04 - Song 4.flac".to_string())
    );

    // Esc with no focus clears the leftover filter without opening the sidebar.
    harness.app.press("escape");
    assert!(harness.ui.model.borrow().query.is_empty());
    assert!(!harness.ui.sidebar.is_visible());

    // Shift+Tab also opens a hidden sidebar; Esc on an unfiltered list closes it again.
    harness.app.press("shift+tab");
    assert!(harness.ui.sidebar.is_visible());
    assert!(harness.ui.library_list.is_focused());
    harness.app.press("escape");
    assert!(!harness.ui.sidebar.is_visible());
}

#[test]
fn help_overlay_opens_closes_and_blocks_shortcuts() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("?");
    assert!(harness.ui.model.borrow().help_open);
    let screen = harness.screen();
    for expected in [
        "Keyboard Shortcuts",
        "NAVIGATION",
        "PLAYBACK",
        "seek 5s",
        "play/pause",
        "shuffle",
        "? / Esc close",
    ] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} in:\n{screen}"
        );
    }

    harness.app.press("space");
    harness.app.press("enter");
    harness.app.press("j");
    assert!(harness.commands().is_empty());
    assert_eq!(harness.selected(), 0);
    assert!(harness.ui.model.borrow().help_open);

    harness.app.press("?");
    assert!(!harness.ui.model.borrow().help_open);
    assert!(!harness.screen().contains("Keyboard Shortcuts"));
    harness.app.press("enter");
    assert_eq!(
        harness.last_play(),
        Some((1, "01 - Song 1.flac".to_string()))
    );

    harness.app.press("?");
    harness.app.press("escape");
    assert!(!harness.ui.model.borrow().help_open);
}

#[test]
fn volume_mute_shuffle_and_repeat_controls() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("+");
    assert!((harness.ui.model.borrow().volume - 85.0).abs() < 0.01);
    assert!(harness.screen().contains("85%"));
    harness.app.press("-");
    harness.app.press("-");
    assert!(harness.screen().contains("75%"));
    assert!(matches!(
        harness.commands().last(),
        Some(PlayerCommand::SetVolume(75.0))
    ));

    harness.app.press("m");
    assert!(harness.ui.model.borrow().muted);
    assert!(harness.screen().contains("MUTED"));
    harness.app.press("+");
    assert!(!harness.ui.model.borrow().muted);
    assert!(harness.screen().contains("80%"));
    assert_eq!(
        harness.commands().last(),
        Some(&PlayerCommand::SetMuted(false))
    );

    harness.app.press("s");
    assert!(harness.screen().contains("SHUFFLE  ON"));
    harness.app.press("s");
    assert!(harness.screen().contains("SHUFFLE  OFF"));

    harness.app.press("r");
    assert!(harness.screen().contains("REPEAT  ALL"));
    harness.app.press("r");
    assert!(harness.screen().contains("REPEAT  ONE"));
    harness.app.press("r");
    assert!(harness.screen().contains("REPEAT  OFF"));
}

#[test]
fn keyboard_navigation_covers_jumps_and_pages() {
    let harness = Harness::new(100, 30, 30);
    harness.app.press("end");
    assert_eq!(harness.selected(), 29);
    harness.app.press("home");
    assert_eq!(harness.selected(), 0);
    harness.app.press("pagedown");
    assert_eq!(harness.selected(), 10);
    harness.app.press("pageup");
    assert_eq!(harness.selected(), 0);
    harness.app.press("j");
    harness.app.press("j");
    harness.app.press("k");
    assert_eq!(harness.selected(), 1);
    harness.app.press("G");
    assert_eq!(harness.selected(), 29);
    harness.app.press("g");
    assert_eq!(harness.selected(), 0);
    let screen = harness.screen();
    assert!(
        screen.contains("Song 1"),
        "first tracks should be visible after Home:\n{screen}"
    );
    assert!(
        !screen.contains("Song 30"),
        "late tracks should scroll out of view:\n{screen}"
    );
}

#[test]
fn mouse_click_plays_a_row_and_wheel_moves_selection() {
    let harness = Harness::new(100, 30, 8);
    let _ = harness.screen();
    // With the sidebar shown at 100x30, item 0 spans y=6..7 and x=10 is inside the list.
    harness.app.click(10, 6);
    assert_eq!(
        harness.last_play(),
        Some((1, "01 - Song 1.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(0));

    harness.app.click(10, 10);
    assert_eq!(
        harness.last_play(),
        Some((2, "03 - Song 3.flac".to_string()))
    );
    assert_eq!(harness.current(), Some(2));

    // One wheel notch moves a single item; a rapid burst inside the cooldown is throttled to
    // that one step instead of flying through the list.
    harness.app.scroll(10, 7, true);
    assert_eq!(harness.selected(), 3);
    harness.app.scroll(10, 7, true);
    harness.app.scroll(10, 7, true);
    assert_eq!(
        harness.selected(),
        3,
        "burst events inside 100 ms should be ignored"
    );
    harness.app.advance(Duration::from_millis(100));
    harness.app.scroll(10, 7, true);
    assert_eq!(harness.selected(), 4);
    harness.app.advance(Duration::from_millis(100));
    harness.app.scroll(10, 7, false);
    assert_eq!(harness.selected(), 3);
    harness.app.advance(Duration::from_millis(100));
    harness.app.scroll(10, 7, false);
    assert_eq!(harness.selected(), 2);

    // Hiding the sidebar takes the list's mouse targets away (the old list row now belongs
    // to the cover stage).
    harness.app.press("tab");
    let _ = harness.screen();
    let before = harness.current();
    harness.app.click(10, 6);
    assert_eq!(harness.current(), before);
}

#[test]
fn multiple_tracks_show_the_playing_track_after_telemetry() {
    let harness = Harness::new(110, 32, 10);
    harness.app.press("enter");
    harness.fake.set_state(|state| {
        state.position = 95.0;
        state.duration = 245.0;
    });
    harness.tick();
    let screen = harness.screen();
    assert!(
        screen.contains("♪   Song 1"),
        "no-cover note should start at the thumbnail column:\n{screen}"
    );
    assert!(
        screen.contains("▶ 04:05"),
        "playing state icon should sit just before the duration:\n{screen}"
    );
    assert!(
        !screen.contains("▶ ♪"),
        "the old status-marker column must be gone:\n{screen}"
    );
    assert!(
        screen.contains("Song 1 — M83"),
        "control bar title missing in:\n{screen}"
    );
    assert!(
        screen.contains("01:35"),
        "elapsed time missing in:\n{screen}"
    );
    assert!(
        screen.contains("SHUFFLE  OFF"),
        "mode badges missing in:\n{screen}"
    );
}

#[test]
fn layout_holds_at_common_terminal_sizes() {
    let harness = Harness::new(80, 24, 20);
    let screen = harness.screen();
    for expected in [
        "Library",
        "Song 1",
        "M83",
        "The xx",
        "20 tracks",
        "NO COVER ART",
        "tab list",
    ] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} at 80x24:\n{screen}"
        );
    }

    // Hiding the sidebar lets the now-playing column use the full width.
    harness.app.press("tab");
    let screen = harness.screen();
    assert!(
        !screen.contains("Library"),
        "sidebar should hide:\n{screen}"
    );
    for expected in ["NO COVER ART", "SHUFFLE  OFF", "q quit"] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} with sidebar hidden at 80x24:\n{screen}"
        );
    }
    harness.app.press("tab");

    harness.resize(130, 40);
    let screen = harness.screen();
    assert!(screen.contains("NO COVER ART"));
    assert!(!screen.contains("Terminal too small"));
    harness.app.press("end");
    let screen = harness.screen();
    assert!(
        screen.contains("Song 20"),
        "tall terminal should scroll to the last track:\n{screen}"
    );
    harness.app.press("tab");

    for (width, height) in [(60, 18), (56, 18)] {
        harness.resize(width, height);
        let screen = harness.screen();
        assert!(
            !screen.contains("Terminal too small"),
            "false small-screen warning at {width}x{height}"
        );
        assert!(
            screen.contains("NO COVER ART"),
            "outer frame missing at {width}x{height}:\n{screen}"
        );
        harness.app.press("tab");
        let screen = harness.screen();
        assert!(
            screen.contains("Library"),
            "sidebar missing at {width}x{height}:\n{screen}"
        );
        harness.app.press("tab");
    }
    for (width, height) in [(55, 18), (80, 17), (40, 12)] {
        harness.resize(width, height);
        let screen = harness.screen();
        assert!(
            screen.contains("Terminal too small"),
            "missing small-screen warning at {width}x{height}:\n{screen}"
        );
        assert!(
            screen.contains(&format!("{width}×{height}")),
            "warning lacks current size:\n{screen}"
        );
    }
    harness.resize(80, 24);
    let screen = harness.screen();
    assert!(screen.contains("NO COVER ART") && !screen.contains("Terminal too small"));
    assert!(!screen.contains("Terminal too small"));
}

#[test]
fn shuffle_previous_walks_back_through_history_and_next_resumes_the_bag() {
    let harness = Harness::new(100, 30, 5);
    harness.app.press("s");
    harness.app.press("enter");
    let order = harness.ui.model.borrow().shuffle_order.clone();
    assert_eq!(order.len(), 5);
    assert_eq!(order[0], 0);

    for _ in 0..3 {
        let generation = harness.ui.model.borrow().generation;
        harness.fake.send(PlayerEvent::TrackEnded { generation });
        harness.tick();
    }
    assert_eq!(harness.current(), Some(order[3]));

    harness.app.press("p");
    assert_eq!(harness.current(), Some(order[2]));
    harness.app.press("p");
    assert_eq!(harness.current(), Some(order[1]));
    harness.app.press("n");
    assert_eq!(harness.current(), Some(order[2]));
    harness.app.press("n");
    assert_eq!(harness.current(), Some(order[3]));
    harness.app.press("n");
    assert_eq!(harness.current(), Some(order[4]));
}

#[test]
fn losing_the_playback_engine_stops_playback_and_explains_why() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    harness.commands();

    harness.fake.die();
    harness.fake.send(PlayerEvent::BackendError {
        message: "lost connection to mpv".to_string(),
    });
    harness.tick();
    {
        let model = harness.ui.model.borrow();
        assert_eq!(model.status, Status::Stopped);
        assert_eq!(model.current, Some(0));
        let error = model
            .error
            .clone()
            .expect("engine failure should be reported");
        assert!(
            error.contains("lost connection to mpv"),
            "unexpected error: {error}"
        );
    }
    let screen = harness.screen();
    assert!(
        screen.contains("playback engine error"),
        "missing error banner in:\n{screen}"
    );

    // Further play requests are refused with an explanation instead of silently hanging.
    harness.commands();
    harness.app.press("enter");
    assert!(harness.commands().is_empty());
    let error = harness.ui.model.borrow().error.clone().unwrap();
    assert!(error.contains("not running"), "unexpected error: {error}");
    assert_eq!(harness.ui.model.borrow().status, Status::Stopped);
}

#[test]
fn help_fits_at_the_minimum_terminal_size() {
    let harness = Harness::new(56, 18, 3);
    harness.app.press("?");
    let screen = harness.screen();
    for expected in [
        "Keyboard Shortcuts",
        "NAVIGATION",
        "PLAYBACK",
        "seek 5s",
        "shuffle",
        "? / Esc close",
    ] {
        assert!(
            screen.contains(expected),
            "missing {expected:?} at 56x18:\n{screen}"
        );
    }
    harness.app.press("escape");
    assert!(!harness.ui.model.borrow().help_open);
}

#[test]
fn a_tiny_terminal_starts_with_the_size_warning_and_recovers_after_resize() {
    let harness = Harness::new(44, 12, 3);
    let screen = harness.screen();
    assert!(
        screen.contains("Terminal too small"),
        "missing warning:\n{screen}"
    );
    assert!(screen.contains("44×12"));
    harness.resize(90, 26);
    let screen = harness.screen();
    assert!(!screen.contains("Terminal too small"));
    assert!(screen.contains("NO COVER ART"));
    assert!(harness.screen().contains("Song 1"));
}

#[test]
fn progress_ticks_only_touch_the_control_bar_and_reuse_decoded_covers() {
    let mut tracks = vec![fixture_track()];
    tracks.extend(sample_tracks(7));
    let harness = Harness::from_tracks(100, 30, tracks);

    // The main cover is decoded once; its thumbnail is reused by the list without a second decode.
    harness.app.press("enter");
    harness.wait_for_main_cover();
    assert_eq!(harness.ui.cover_service.decoded_thumbnails(), 1);
    let _ = harness.screen();
    harness.tick();
    assert!(harness.ui.thumb_overlays[0].is_visible());
    assert_eq!(
        harness.ui.cover_service.decoded_thumbnails(),
        1,
        "the list should reuse the main cover's thumbnail instead of decoding it again"
    );

    // Playback progress updates only repaint the control bar and throttle MPRIS Position to 5 Hz.
    harness.mpris_updates();
    for step in 0..10 {
        let position = 10.0 + step as f64 * 0.05;
        harness.fake.set_state(|state| {
            state.position = position;
            state.duration = 200.0;
        });
        harness.tick();
    }
    let updates = harness.mpris_updates();
    let position_updates = updates
        .iter()
        .filter(|update| matches!(update, MprisUpdate::Position { seeked: false, .. }))
        .count();
    assert_eq!(
        position_updates, 2,
        "ten 50 ms ticks should announce Position twice: {updates:?}"
    );
    assert!(
        !updates
            .iter()
            .any(|update| matches!(update, MprisUpdate::State(_))),
        "moving progress must not rebuild MPRIS properties"
    );

    // Paused ticks have no position to announce and do not emit MPRIS updates.
    harness.app.press("space");
    harness.commands();
    harness.mpris_updates();
    for _ in 0..10 {
        harness.tick();
    }
    assert!(harness.mpris_updates().is_empty());
}

#[test]
fn nerd_font_playback_icons_are_used_when_enabled() {
    let harness = Harness::from_tracks_with_nerd_font(100, 30, sample_tracks(3), true);

    harness.app.press("enter");
    let playing = harness.screen();
    assert!(
        playing.contains('\u{f04b}'),
        "nerd play icon missing:\n{playing}"
    );
    assert!(
        !playing.contains('▶'),
        "unicode play icon should be replaced"
    );

    harness.app.press("space");
    let paused = harness.screen();
    assert!(
        paused.contains('\u{f04c}'),
        "nerd pause icon missing:\n{paused}"
    );
    assert!(!paused.contains('‖'));

    harness.send_mpris(MprisControl::Stop);
    harness.app.press("tab");
    let stopped = harness.screen();
    assert!(
        stopped.contains('\u{f04d}'),
        "nerd stop control icon missing:\n{stopped}"
    );
    assert!(
        !stopped.contains('\u{f001}'),
        "the list must not draw a status-marker column:\n{stopped}"
    );
    assert!(!stopped.contains('■'));
}

fn file_cover_track() -> Track {
    let mut track = sample_tracks(1).remove(0);
    track.cover = Some(CoverSource::File(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cover.png"),
    ));
    track
}

#[test]
fn switching_cover_tracks_keeps_the_old_cover_until_the_new_one_is_ready() {
    let mut tracks = vec![fixture_track(), file_cover_track()];
    tracks.extend(sample_tracks(1));
    let harness = Harness::from_tracks(100, 30, tracks);

    harness.app.press("enter");
    harness.wait_for_main_cover();
    assert!(harness.ui.cover_view.is_visible());
    let first_color = harness.ui.title_color.get();
    assert_ne!(first_color, FG);

    harness.app.press("down");
    harness.app.press("enter");
    let generation = harness.ui.model.borrow().generation;
    // The new cover has not been pumped yet: the old image and title color stay visible.
    assert_eq!(harness.ui.cover_settled_generation.get(), None);
    assert!(
        harness.ui.cover_view.is_visible(),
        "the previous cover must stay on screen while the next one loads"
    );
    assert!(!harness.ui.cover_placeholder.is_visible());
    assert_eq!(harness.ui.title_color.get(), first_color);

    harness.wait_for(|| harness.ui.cover_settled_generation.get() == Some(generation));
    assert!(harness.ui.cover_view.is_visible());
    assert!(harness.ui.cover_url.borrow().is_some());
}

#[test]
fn pending_thumbnail_keeps_the_previous_image_until_ready() {
    let harness = Harness::from_tracks(100, 30, vec![fixture_track(), file_cover_track()]);
    let _ = harness.screen();
    harness.tick();
    harness.wait_for(|| {
        harness.ui.thumb_overlays[0].is_visible() && harness.ui.thumb_overlays[1].is_visible()
    });

    // Give track 1 a cover source whose thumbnail has never been decoded yet.
    let temp_cover = std::env::temp_dir().join(format!(
        "melodic-test-cover-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cover.png"),
        &temp_cover,
    )
    .unwrap();
    let new_key = temp_cover.clone();
    {
        let mut model = harness.ui.model.borrow_mut();
        model.tracks[1].cover = Some(CoverSource::File(temp_cover.clone()));
        model.view = vec![1];
        model.selected = 0;
    }
    harness.ui.refresh();
    assert!(
        harness.ui.thumb_overlays[0].is_visible(),
        "a pending thumbnail must not blank the slot before its replacement arrives"
    );
    harness.wait_for(|| !harness.ui.thumb_pending.borrow().contains(&new_key));
    assert!(harness.ui.thumb_overlays[0].is_visible());
    let _ = std::fs::remove_file(temp_cover);
}

#[test]
fn volume_is_persisted_and_restored_from_preferences() {
    let path = std::env::temp_dir().join(format!(
        "melodic-ui-volume-test-{}-{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let prefs = VolumePrefs::from_path(Some(path.clone()));
    let harness = Harness::from_tracks_with_prefs(100, 30, sample_tracks(2), false, prefs);
    assert!((harness.ui.model.borrow().volume - 80.0).abs() < 0.01);

    harness.app.press("+");
    assert!((harness.ui.model.borrow().volume - 85.0).abs() < 0.01);
    let saved = std::fs::read_to_string(&path).expect("volume should be saved");
    assert_eq!(saved.trim(), "85.0");
    let reloaded = VolumePrefs::from_path(Some(path.clone()));
    assert_eq!(reloaded.initial_volume(), Some(85.0));

    // A fresh UI built from the saved preferences starts with the remembered volume.
    let restored = Harness::from_tracks_with_prefs(100, 30, sample_tracks(2), false, reloaded);
    assert!((restored.ui.model.borrow().volume - 85.0).abs() < 0.01);
    assert!(restored.screen().contains("85%"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn vim_paging_keys_move_the_visible_list_page() {
    let harness = Harness::new(100, 30, 40);
    let _ = harness.screen();
    harness.tick();
    let page = harness
        .ui
        .library_list
        .with(|list| list.visible_items.get());
    assert!(page >= 3, "expected a visible page, got {page}");
    let half = (page / 2).max(1);
    assert_eq!(harness.selected(), 0);

    // Ctrl+F / Ctrl+B page forward and back by the visible list height.
    harness.app.press("ctrl+f");
    assert_eq!(harness.selected(), page);
    harness.app.press("ctrl+f");
    assert_eq!(harness.selected(), page * 2);
    harness.app.press("ctrl+b");
    assert_eq!(harness.selected(), page);

    // Ctrl+D / Ctrl+U move half a page, like Vim.
    harness.app.press("ctrl+d");
    assert_eq!(harness.selected(), page + half);
    harness.app.press("ctrl+u");
    assert_eq!(harness.selected(), page);

    // PageUp/PageDown follow the same visible page size when the sidebar is open.
    harness.app.press("pagedown");
    assert_eq!(harness.selected(), page * 2);
    harness.app.press("pageup");
    assert_eq!(harness.selected(), page);

    // Clamped at the start and end of the list.
    harness.app.press("end");
    assert_eq!(harness.selected(), 39);
    harness.app.press("ctrl+f");
    assert_eq!(harness.selected(), 39);
    harness.app.press("home");
    harness.app.press("ctrl+u");
    assert_eq!(harness.selected(), 0);
    harness.app.press("ctrl+d");
    assert_eq!(harness.selected(), half);
}

#[test]
fn control_bar_buttons_support_mouse_clicks() {
    let harness = Harness::new(100, 30, 4);
    let _ = harness.screen();
    let click_action = |action: ControlAction| {
        let rect = harness.ui.control_bar.rect();
        let origin_x = rect.screen_x.round() as usize;
        let origin_y = rect.screen_y.round() as usize;
        let hit = harness
            .ui
            .control_bar
            .with(|bar| {
                bar.hits
                    .borrow()
                    .iter()
                    .find(|hit| hit.action == action)
                    .copied()
            })
            .expect("control hit should be painted");
        let x = origin_x + hit.x + hit.width / 2;
        let y = origin_y + hit.y;
        harness.app.click(x as u16, y as u16);
    };

    // Play/pause icon toggles playback.
    harness.app.press("enter");
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);
    harness.commands();
    click_action(ControlAction::TogglePlay);
    assert_eq!(harness.ui.model.borrow().status, Status::Paused);
    assert_eq!(harness.commands(), vec![PlayerCommand::Pause]);
    click_action(ControlAction::TogglePlay);
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);
    assert_eq!(harness.commands(), vec![PlayerCommand::Resume]);

    // Shuffle badge toggles shuffle.
    assert!(!harness.ui.model.borrow().shuffle);
    click_action(ControlAction::ToggleShuffle);
    assert!(harness.ui.model.borrow().shuffle);
    assert!(harness.screen().contains("SHUFFLE  ON"));
    click_action(ControlAction::ToggleShuffle);
    assert!(!harness.ui.model.borrow().shuffle);

    // Repeat badge cycles the repeat mode.
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::Off);
    click_action(ControlAction::CycleRepeat);
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::All);
    click_action(ControlAction::CycleRepeat);
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::One);
    click_action(ControlAction::CycleRepeat);
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::Off);

    // VOL label toggles mute.
    assert!(!harness.ui.model.borrow().muted);
    harness.commands();
    click_action(ControlAction::ToggleMute);
    assert!(harness.ui.model.borrow().muted);
    assert!(harness.commands().contains(&PlayerCommand::SetMuted(true)));
    click_action(ControlAction::ToggleMute);
    assert!(!harness.ui.model.borrow().muted);
}

#[test]
fn playing_and_selected_rows_share_inverse_highlight_with_state_icon() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    let _ = harness.screen();
    harness.app.press("down");

    let row_cells = |capture: &opentui::native::Capture, title: &str| {
        for y in 0..capture.height {
            let row = capture.row(y);
            if let Some(byte_index) = row.find(title) {
                let x = row[..byte_index].chars().count();
                let title_cell = capture.cell(x as u32, y).cloned().unwrap();
                let cells: Vec<_> = (0..capture.width)
                    .filter_map(|cx| capture.cell(cx, y).cloned())
                    .collect();
                return Some((name_offset(&row, title), title_cell, cells));
            }
        }
        None
    };
    fn name_offset(row: &str, needle: &str) -> usize {
        row.find(needle)
            .map(|byte| row[..byte].chars().count())
            .unwrap_or(0)
    }

    let capture = harness.app.render();
    let (_, playing, playing_row) = row_cells(&capture, "Song 1").unwrap();
    let (_, selected, selected_row) = row_cells(&capture, "Song 2").unwrap();
    assert!(
        playing.attributes.contains(Attributes::INVERSE)
            && selected.attributes.contains(Attributes::INVERSE),
        "both playing and selected rows should use inverse highlight"
    );
    assert!(playing.attributes.contains(Attributes::BOLD));
    assert!(!selected.attributes.contains(Attributes::BOLD));
    assert!(!playing.attributes.contains(Attributes::UNDERLINE));
    assert!(
        !selected_row.iter().any(|cell| cell.symbol == "▶"),
        "only the playing row should show the state icon"
    );
    let play_index = playing_row
        .iter()
        .position(|cell| cell.symbol == "▶")
        .expect("playing row should show the play icon before its duration");
    assert!(
        playing_row[play_index]
            .attributes
            .contains(Attributes::INVERSE),
        "state icon should inherit the inverse row highlight"
    );
    let duration_index = playing_row
        .iter()
        .enumerate()
        .skip(play_index + 1)
        .find(|(_, cell)| cell.symbol == "0")
        .map(|(index, _)| index)
        .unwrap_or(play_index + 2);
    assert!(
        play_index < duration_index,
        "state icon should precede the duration"
    );

    // Pausing swaps the icon to pause, still highlighted on the same row.
    harness.app.press("space");
    let capture = harness.app.render();
    let (_, _, paused_row) = row_cells(&capture, "Song 1").unwrap();
    let pause_index = paused_row
        .iter()
        .position(|cell| cell.symbol == "‖")
        .expect("paused row should show the pause icon");
    assert!(
        paused_row[pause_index]
            .attributes
            .contains(Attributes::INVERSE)
    );
}

#[test]
fn cover_gutters_drop_only_when_the_sidebar_exceeds_two_fifths() {
    // Hidden sidebar: gutters depend only on terminal height.
    assert_eq!(cover_padding_for(120, 30, false), (4, 4));
    assert_eq!(cover_padding_for(100, 24, false), (4, 2));
    assert_eq!(cover_padding_for(56, 18, false), (4, 1));

    // Visible sidebar at or below 2/5 of the terminal width keeps the gutters.
    assert_eq!(cover_padding_for(100, 30, true), (4, 4));
    assert_eq!(cover_padding_for(80, 24, true), (4, 2));
    assert_eq!(cover_padding_for(70, 24, true), (4, 2));

    // Above 2/5, the cover uses the whole stage without extra gutters.
    assert_eq!(cover_padding_for(69, 24, true), (0, 0));
    assert_eq!(cover_padding_for(56, 18, true), (0, 0));
}

#[test]
fn rapid_resizes_are_applied_once_after_settling() {
    let harness = Harness::new(100, 30, 4);
    assert_eq!(harness.ui.sidebar_width.get(), 38);
    assert_eq!(harness.ui.cover_padding.get(), (4, 4));

    harness.app.resize(120, 30);
    harness.app.resize(121, 30);
    // Layout-affecting values wait for the resize to settle.
    assert_eq!(harness.ui.sidebar_width.get(), 38);
    harness
        .app
        .advance(Duration::from_millis(RESIZE_SETTLE_MS + 10));
    assert_eq!(harness.ui.sidebar_width.get(), 42);
    assert_eq!(harness.ui.cover_padding.get(), (4, 4));
}

#[test]
fn sidebar_width_scales_with_terminal_width() {
    for (width, expected) in [
        (56u16, 24u16),
        (66, 28),
        (79, 28),
        (80, 32),
        (95, 32),
        (96, 38),
        (119, 38),
        (120, 42),
        (160, 42),
    ] {
        assert_eq!(sidebar_width_for(width), expected);
    }
    let harness = Harness::new(100, 30, 4);
    let _ = harness.screen();
    let rect = harness.ui.sidebar.rect();
    assert_eq!(rect.width.round() as u16, 38);
}

#[test]
fn tall_list_gets_thumbnail_overlays_for_every_visible_row() {
    let mut tracks: Vec<Track> = (0..35)
        .map(|index| {
            let mut track = sample_tracks(1).remove(0);
            track.title = format!("Track {index}");
            track.cover = Some(CoverSource::File(
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cover.png"),
            ));
            track
        })
        .collect();
    // Let the visible tail also carry cover art when the list scrolls to the end.
    for track in tracks.iter_mut().skip(30) {
        track.cover = Some(CoverSource::File(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cover.png"),
        ));
    }
    let harness = Harness::from_tracks(100, 80, tracks);
    let _ = harness.screen();
    harness.tick();
    harness.app.press("end");
    let _ = harness.screen();
    harness.tick();
    let visible = harness
        .ui
        .library_list
        .with(|list| list.visible_items.get());
    assert!(
        visible > 24,
        "test needs more than the old overlay pool: {visible}"
    );
    harness.wait_for(|| {
        let shown = harness
            .ui
            .thumb_overlays
            .iter()
            .filter(|overlay| overlay.is_visible())
            .count();
        shown == visible
    });
    assert_eq!(
        harness
            .ui
            .thumb_overlays
            .iter()
            .filter(|overlay| overlay.is_visible())
            .count(),
        visible
    );
}

#[test]
fn large_library_search_debounces_until_typing_settles() {
    let mut tracks = sample_tracks(130);
    tracks[0].title = "Unique Target".to_string();
    let harness = Harness::from_tracks(100, 30, tracks);
    harness.app.press("/");
    harness.app.type_text("unique");
    // Filtering has not run yet while the debounce timer is pending.
    assert_eq!(harness.ui.model.borrow().view.len(), 130);
    harness
        .app
        .advance(Duration::from_millis(SEARCH_DEBOUNCE_MS + 10));
    assert_eq!(harness.ui.model.borrow().query, "unique");
    assert_eq!(harness.ui.model.borrow().view, vec![0]);
}

#[test]
fn background_track_scan_updates_placeholders_and_preserves_playback() {
    let mut placeholders = sample_tracks(3);
    for track in &mut placeholders {
        track.duration = None;
        track.artist = None;
    }
    let harness = Harness::from_tracks(100, 30, placeholders.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    harness.ui.attach_track_scan(rx);
    harness.app.press("enter");
    assert_eq!(harness.current(), Some(0));

    let mut scanned = placeholders;
    scanned[0].title = "Tagged Title".to_string();
    scanned[0].artist = Some("Tagged Artist".to_string());
    scanned[0].duration = Some(Duration::from_secs(180));
    tx.send(scanned).unwrap();
    harness.tick();

    {
        let model = harness.ui.model.borrow();
        assert_eq!(model.tracks[0].title, "Tagged Title");
        assert_eq!(model.tracks[0].artist.as_deref(), Some("Tagged Artist"));
        assert_eq!(model.current, Some(0));
        assert!((model.duration - 180.0).abs() < 0.01);
    }
    let screen = harness.screen();
    assert!(screen.contains("Tagged Title"));
    assert!(screen.contains("Tagged Artist"));
}

#[test]
fn session_preferences_restore_modes_sidebar_track_and_resume_position() {
    let path = std::env::temp_dir().join(format!(
        "melodic-ui-session-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let tracks = sample_tracks(3);
    let prefs = SessionPrefs::from_path(Some(path.clone()));
    let harness = Harness::from_tracks_with_all_prefs(
        100,
        30,
        tracks.clone(),
        false,
        VolumePrefs::disabled(),
        prefs,
    );
    harness.app.press("s");
    harness.app.press("r");
    harness.app.press("tab");
    harness.app.press("enter");
    harness.fake.set_state(|state| {
        state.position = 42.0;
        state.duration = 245.0;
    });
    harness.tick();
    assert!((harness.ui.model.borrow().position - 42.0).abs() < 0.01);
    harness.app.press("space");
    assert_eq!(harness.ui.model.borrow().status, Status::Paused);
    drop(harness);

    let reloaded = SessionPrefs::from_path(Some(path.clone()));
    assert_eq!(reloaded.initial().shuffle, Some(true));
    assert_eq!(reloaded.initial().repeat.as_deref(), Some("all"));
    assert_eq!(reloaded.initial().sidebar_visible, Some(false));
    assert_eq!(reloaded.initial().track_path, Some(tracks[0].path.clone()));
    assert!((reloaded.initial().position_secs - 42.0).abs() < 0.01);

    let restored = Harness::from_tracks_with_all_prefs(
        100,
        30,
        tracks,
        false,
        VolumePrefs::disabled(),
        reloaded,
    );
    {
        let model = restored.ui.model.borrow();
        assert!(model.shuffle);
        assert_eq!(model.repeat, Repeat::All);
        assert_eq!(model.current, Some(0));
        assert_eq!(model.resume_position, Some(42.0));
        assert!((model.position - 42.0).abs() < 0.01);
    }
    assert!(!restored.ui.sidebar.is_visible());

    // Starting the restored stopped track resumes at the remembered position.
    restored.app.press("space");
    let commands = restored.commands();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, PlayerCommand::Play { .. })),
        "expected a Play command: {commands:?}"
    );
    assert!(
        commands.iter().any(
            |command| matches!(command, PlayerCommand::SeekAbsolute(seconds) if (*seconds - 42.0).abs() < 1e-6)
        ),
        "expected resume seek: {commands:?}"
    );
    assert_eq!(restored.ui.model.borrow().status, Status::Playing);
    assert!((restored.ui.model.borrow().position - 42.0).abs() < 0.01);

    drop(restored);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("json.tmp"));
}

#[test]
fn narrow_control_bar_uses_compact_clickable_badges() {
    let harness = Harness::new(80, 24, 4);
    let _ = harness.screen();
    let screen = harness.screen();
    assert!(
        screen.contains("SHF  OFF"),
        "compact shuffle badge missing:\n{screen}"
    );
    assert!(
        screen.contains("RPT  OFF"),
        "compact repeat badge missing:\n{screen}"
    );
    let actions: Vec<ControlAction> = harness
        .ui
        .control_bar
        .with(|bar| bar.hits.borrow().iter().map(|hit| hit.action).collect());
    assert!(actions.contains(&ControlAction::ToggleShuffle));
    assert!(actions.contains(&ControlAction::CycleRepeat));
}

fn fixture_track() -> Track {
    crate::library::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tagged_with_cover.mp3"),
    )
    .unwrap()
    .tracks
    .into_iter()
    .next()
    .unwrap()
}

#[test]
fn song_list_rows_show_full_cover_thumbnails() {
    let mut tracks = vec![fixture_track()];
    tracks.extend(sample_tracks(15));
    let harness = Harness::from_tracks(100, 30, tracks);

    // Hiding the sidebar hides every overlay and draws no image cells.
    harness.app.press("tab");
    let hidden = harness.screen();
    assert!(
        harness
            .ui
            .thumb_overlays
            .iter()
            .all(|overlay| !overlay.is_visible()),
        "thumbnail overlays should be hidden with the sidebar"
    );
    assert!(
        !hidden.contains('▀'),
        "unexpected image cells with the list hidden:\n{hidden}"
    );

    // Showing the sidebar paints the list and mounts overlays for the visible rows.
    harness.app.press("tab");
    let _ = harness.screen();
    harness.tick();
    harness.wait_for(|| harness.ui.thumb_overlays[0].is_visible());
    assert!(
        harness.ui.thumb_overlays[0].is_visible(),
        "the cover track should get a thumbnail overlay"
    );
    assert!(
        harness.ui.thumb_overlays[1..]
            .iter()
            .all(|overlay| !overlay.is_visible()),
        "only the first track has cover art"
    );
    let shown = harness.screen();
    assert!(shown.contains("Embedded Song"), "track missing:\n{shown}");
    assert!(
        shown.contains("Tag Artist"),
        "artist line missing:\n{shown}"
    );
    // The overlay paints image cells (half blocks when the terminal has no graphics protocol).
    assert!(
        shown.contains('▀') || shown.contains('▄'),
        "list thumbnail should paint image cells:\n{shown}"
    );
    // Tracks without cover art keep their dim note placeholder and no overlay.
    assert!(shown.contains("Song 1"), "track missing:\n{shown}");

    // Playing keeps the overlay attached to the row.
    harness.app.press("enter");
    harness.tick();
    let _ = harness.screen();
    assert!(harness.ui.thumb_overlays[0].is_visible());

    // Selecting a row without a cover does not move thumbnails; the cover stays in slot 0.
    harness.app.press("down");
    harness.tick();
    let _ = harness.screen();
    assert!(harness.ui.thumb_overlays[0].is_visible());
    assert!(!harness.ui.thumb_overlays[1].is_visible());

    // Scrolling the cover track out of view hides its overlay, and scrolling back restores it.
    harness.app.press("end");
    harness.tick();
    let _ = harness.screen();
    assert!(
        harness
            .ui
            .thumb_overlays
            .iter()
            .all(|overlay| !overlay.is_visible()),
        "an overlay must not linger after its row scrolls out of view"
    );
    harness.app.press("home");
    harness.tick();
    let _ = harness.screen();
    harness.wait_for(|| harness.ui.thumb_overlays[0].is_visible());
    assert!(
        harness.ui.thumb_overlays[0].is_visible(),
        "scrolling back should restore the cover thumbnail"
    );

    // Hiding the sidebar hides all overlays as well.
    harness.app.press("tab");
    harness.tick();
    let _ = harness.screen();
    assert!(
        harness
            .ui
            .thumb_overlays
            .iter()
            .all(|overlay| !overlay.is_visible()),
        "thumbnail overlays should hide with the sidebar"
    );
}

#[test]
fn embedded_cover_is_displayed_and_published_as_mpris_art() {
    let mut tracks = vec![fixture_track()];
    tracks.extend(sample_tracks(1));
    let harness = Harness::from_tracks(100, 30, tracks);
    assert!(harness.ui.cover_placeholder.is_visible());
    assert!(!harness.ui.cover_view.is_visible());
    harness.mpris_updates();

    harness.app.press("enter");
    assert_eq!(harness.ui.loaded_cover_index.get(), Some(0));
    harness.wait_for_main_cover();
    assert!(harness.ui.cover_view.is_visible());
    assert!(!harness.ui.cover_placeholder.is_visible());

    let art_url = harness
        .ui
        .cover_url
        .borrow()
        .clone()
        .expect("a cover file URL should be published");
    assert!(
        art_url.starts_with("file:///"),
        "unexpected art URL: {art_url}"
    );
    let cover_path = harness.ui.cover_file.borrow().clone().expect("cover file");
    assert!(cover_path.exists());
    let bytes = std::fs::read(&cover_path).unwrap();
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));

    let state = harness.last_mpris_state().expect("mpris state");
    assert_eq!(state.metadata.title(), Some("Embedded Song"));
    assert_eq!(state.metadata.album(), Some("Tag Album"));
    assert_eq!(state.metadata.art_url().as_deref(), Some(art_url.as_str()));
    assert_eq!(
        state.metadata.trackid().map(|id| id.to_string()).as_deref(),
        Some("/com/melodic/track/0")
    );
    assert!(state.metadata.url().unwrap().starts_with("file:///"));
    assert!(
        state
            .metadata
            .url()
            .unwrap()
            .contains("tagged_with_cover.mp3")
    );

    // The image view paints half blocks for the cover somewhere in the rendered frame.
    let screen = harness.screen();
    assert!(
        screen.contains('▀') || screen.contains('▄') || screen.contains('█'),
        "no image cells in:\n{screen}"
    );
    assert!(
        !screen.contains("NO COVER ART"),
        "placeholder should be hidden:\n{screen}"
    );

    // Switching to a track without cover restores the placeholder and drops the art URL.
    harness.app.press("n");
    assert!(harness.ui.cover_placeholder.is_visible());
    assert!(!harness.ui.cover_view.is_visible());
    assert!(!cover_path.exists(), "old cover file should be cleaned up");
    assert!(harness.ui.cover_url.borrow().is_none());
    let state = harness.last_mpris_state().expect("mpris state");
    assert!(state.metadata.art_url().is_none());
    assert_eq!(state.metadata.title(), Some("Song 1"));
    assert!(harness.screen().contains("NO COVER ART"));

    // Dropping the UI removes the temporary file for the active track as well.
    harness.app.press("p");
    // p at the start of a track goes to the previous (cover) track.
    harness.wait_for_main_cover();
    let path = harness.ui.cover_file.borrow().clone();
    assert!(path.is_some());
    drop(harness);
    assert!(!path.unwrap().exists());
}

#[test]
fn mpris_publishes_state_and_applies_remote_controls() {
    let harness = Harness::new(100, 30, 4);
    let initial = harness.last_mpris_state().expect("initial MPRIS state");
    assert_eq!(initial.playback_status, MprisPlaybackStatus::Stopped);
    assert_eq!(initial.loop_status, MprisLoopStatus::None);
    assert!(!initial.shuffle);
    assert!((initial.volume - 0.8).abs() < 1e-9);
    assert_eq!(
        initial
            .metadata
            .trackid()
            .map(|id| id.to_string())
            .as_deref(),
        Some("/org/mpris/MediaPlayer2/TrackList/NoTrack")
    );

    harness.app.press("enter");
    let state = harness.last_mpris_state().expect("playing state");
    assert_eq!(state.playback_status, MprisPlaybackStatus::Playing);
    assert_eq!(state.metadata.title(), Some("Song 1"));
    assert_eq!(state.metadata.artist(), Some(vec!["M83".to_string()]));
    assert_eq!(state.metadata.album(), Some("Album"));
    assert_eq!(
        state.metadata.length(),
        Some(MprisTime::from_micros(245_000_000))
    );
    assert_eq!(state.metadata.track_number(), Some(1));
    assert_eq!(
        state.metadata.trackid().map(|id| id.to_string()).as_deref(),
        Some("/com/melodic/track/0")
    );
    assert_eq!(
        state.metadata.url().as_deref(),
        Some("file:///music/Album/01%20-%20Song%201.flac")
    );
    assert_eq!(state.position_us, 0);

    // While playing, position is published without re-announcing unchanged properties.
    harness.mpris_updates();
    harness.fake.set_state(|snapshot| {
        snapshot.position = 30.4;
        snapshot.duration = 245.0;
    });
    // Position updates are throttled to 5 Hz (every fourth 50 ms tick).
    for _ in 0..MPRIS_POSITION_TICKS {
        harness.tick();
    }
    let updates = harness.mpris_updates();
    assert!(updates.iter().any(|update| matches!(
        update,
        MprisUpdate::Position { micros, seeked: false } if *micros == 30_400_000
    )));
    assert!(
        !updates
            .iter()
            .any(|update| matches!(update, MprisUpdate::State(_)))
    );

    harness.commands();
    harness.send_mpris(MprisControl::PlayPause);
    assert_eq!(harness.commands(), vec![PlayerCommand::Pause]);
    let state = harness.last_mpris_state().expect("paused state");
    assert_eq!(state.playback_status, MprisPlaybackStatus::Paused);
    assert_eq!(state.position_us, 30_400_000);

    harness.send_mpris(MprisControl::PlayPause);
    assert_eq!(harness.commands(), vec![PlayerCommand::Resume]);
    assert_eq!(
        harness.last_mpris_state().unwrap().playback_status,
        MprisPlaybackStatus::Playing
    );

    harness.send_mpris(MprisControl::SetVolume(0.5));
    assert_eq!(harness.commands(), vec![PlayerCommand::SetVolume(50.0)]);
    let state = harness.last_mpris_state().unwrap();
    assert!((state.volume - 0.5).abs() < 1e-9);
    assert!((harness.ui.model.borrow().volume - 50.0).abs() < 0.01);
    assert!(harness.screen().contains("50%"));

    harness.send_mpris(MprisControl::SetLoopStatus(MprisLoopStatus::Track));
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::One);
    assert_eq!(
        harness.last_mpris_state().unwrap().loop_status,
        MprisLoopStatus::Track
    );
    harness.send_mpris(MprisControl::SetLoopStatus(MprisLoopStatus::Playlist));
    assert_eq!(harness.ui.model.borrow().repeat, Repeat::All);
    assert_eq!(
        harness.last_mpris_state().unwrap().loop_status,
        MprisLoopStatus::Playlist
    );

    harness.send_mpris(MprisControl::SetShuffle(true));
    assert!(harness.ui.model.borrow().shuffle);
    assert!(harness.last_mpris_state().unwrap().shuffle);

    // Shuffle is on, so Next moves to whichever track the shuffle bag picked, never the current one.
    harness.commands();
    harness.send_mpris(MprisControl::Next);
    let next_index = harness.ui.model.borrow().current.unwrap();
    assert_ne!(next_index, 0);
    assert_eq!(
        harness.last_play(),
        Some((
            2,
            format!("{:02} - Song {}.flac", next_index + 1, next_index + 1)
        ))
    );
    let state = harness.last_mpris_state().unwrap();
    assert_eq!(
        state.metadata.title(),
        Some(format!("Song {}", next_index + 1).as_str())
    );
    assert_eq!(state.metadata.track_number(), Some(next_index as i32 + 1));

    // SetPosition only applies when the track id names the current track.
    harness.commands();
    harness.send_mpris(MprisControl::SetPosition {
        track_id: "/com/melodic/track/0".to_string(),
        micros: 5_000_000,
    });
    assert!(harness.commands().is_empty());
    harness.send_mpris(MprisControl::SetPosition {
        track_id: mpris::track_object_path(next_index),
        micros: 42_000_000,
    });
    assert_eq!(harness.commands(), vec![PlayerCommand::SeekAbsolute(42.0)]);
    assert!(harness.mpris_updates().iter().any(|update| matches!(
        update,
        MprisUpdate::Position {
            micros: 42_000_000,
            seeked: true
        }
    )));

    harness.send_mpris(MprisControl::SeekByMicros(3_000_000));
    assert_eq!(harness.commands(), vec![PlayerCommand::SeekAbsolute(45.0)]);
    assert!((harness.ui.model.borrow().position - 45.0).abs() < 0.01);

    harness.send_mpris(MprisControl::Pause);
    assert_eq!(harness.commands(), vec![PlayerCommand::Pause]);
    harness.send_mpris(MprisControl::Pause);
    assert!(harness.commands().is_empty());
    harness.send_mpris(MprisControl::Play);
    assert_eq!(harness.commands(), vec![PlayerCommand::Resume]);

    harness.send_mpris(MprisControl::Stop);
    assert_eq!(harness.commands(), vec![PlayerCommand::Stop]);
    {
        let model = harness.ui.model.borrow();
        assert_eq!(model.status, Status::Stopped);
        assert_eq!(model.position, 0.0);
        assert_eq!(model.current, Some(next_index));
    }
    let state = harness.last_mpris_state().unwrap();
    assert_eq!(state.playback_status, MprisPlaybackStatus::Stopped);
    assert_eq!(state.position_us, 0);

    harness.commands();
    harness.send_mpris(MprisControl::Play);
    assert_eq!(
        harness.last_play().map(|(_, name)| name),
        Some(format!(
            "{:02} - Song {}.flac",
            next_index + 1,
            next_index + 1
        ))
    );
    assert_eq!(harness.ui.model.borrow().status, Status::Playing);

    harness.send_mpris(MprisControl::Quit);
    assert!(harness.app.is_quitting());
}

#[test]
fn mpris_shuffle_and_repeat_updates_from_the_ui_are_announced() {
    let harness = Harness::new(100, 30, 4);
    harness.mpris_updates();
    harness.app.press("s");
    let state = harness.last_mpris_state().expect("shuffle state");
    assert!(state.shuffle);
    harness.app.press("r");
    assert_eq!(
        harness.last_mpris_state().unwrap().loop_status,
        MprisLoopStatus::Playlist
    );
    harness.app.press("r");
    assert_eq!(
        harness.last_mpris_state().unwrap().loop_status,
        MprisLoopStatus::Track
    );
    harness.app.press("+");
    assert!((harness.last_mpris_state().unwrap().volume - 0.85).abs() < 1e-9);
    harness.app.press("m");
    // Muting is local to melodic/mpv, so it does not announce an MPRIS property change.
    assert!(harness.ui.model.borrow().muted);
    assert!(
        !harness
            .mpris_updates()
            .iter()
            .any(|update| matches!(update, MprisUpdate::State(_)))
    );
}

#[test]
fn control_bar_title_color_follows_the_cover_dominant_color() {
    let mut tracks = vec![fixture_track()];
    tracks.extend(sample_tracks(1));
    let harness = Harness::from_tracks(100, 30, tracks);
    assert_eq!(harness.ui.title_color.get(), FG);

    harness.app.press("enter");
    harness.wait_for_main_cover();
    let art = {
        let model = harness.ui.model.borrow();
        load_cover(&model.tracks[0]).expect("fixture has a cover")
    };
    let [red, green, blue] = dominant_cover_color(&art.bytes).expect("fixture color");
    let color = harness.ui.title_color.get();
    assert_eq!((color.r, color.g, color.b), (red, green, blue));
    assert_ne!(
        color, FG,
        "the title should take the cover color, not the default foreground"
    );

    // A track without cover art falls back to the default title color.
    harness.app.press("n");
    assert_eq!(harness.ui.title_color.get(), FG);
}

#[test]
fn progress_bar_supports_mouse_click_and_drag_seeking() {
    let harness = Harness::new(100, 30, 4);
    harness.app.press("enter");
    harness.commands();
    let _ = harness.screen();

    // Control bar geometry is local to ControlBar; derive its absolute origin from the
    // rendered layout so the test does not depend on the surrounding frame sizes.
    let bar_rect = harness.ui.control_bar.rect();
    let (content_x, content_y) = (
        bar_rect.screen_x.round() as usize,
        bar_rect.screen_y.round() as usize,
    );
    let (bar_x, bar_y, bar_width) = harness
        .ui
        .control_bar
        .with(|bar| bar.progress_bar.get())
        .expect("progress bar geometry after paint");
    assert!(bar_width >= 8);
    assert_eq!(bar_y, 1);
    let bar_abs_x = content_x + bar_x;
    let bar_abs_y = content_y + bar_y;
    let fraction_to_seconds = |offset: usize| offset as f64 / (bar_width - 1) as f64 * 245.0;

    // Clicking the middle of the bar seeks there and updates the model position.
    let middle = (bar_width - 1) / 2;
    harness
        .app
        .click((bar_abs_x + middle) as u16, bar_abs_y as u16);
    let expected = fraction_to_seconds(middle);
    match harness.commands().as_slice() {
        [PlayerCommand::SeekAbsolute(seconds)] => {
            assert!(
                (seconds - expected).abs() < 1e-6,
                "seeked to {seconds}, expected {expected}"
            );
        }
        other => panic!("expected one SeekAbsolute, got {other:?}"),
    }
    assert!((harness.ui.model.borrow().position - expected).abs() < 0.01);

    // Dragging from the first to the last cell seeks through the whole track.
    harness.app.mouse(
        MouseEventKind::Down(MouseButton::Left),
        bar_abs_x as u16,
        bar_abs_y as u16,
    );
    harness.app.mouse(
        MouseEventKind::Drag(MouseButton::Left),
        (bar_abs_x + middle / 2) as u16,
        bar_abs_y as u16,
    );
    harness.app.mouse(
        MouseEventKind::Drag(MouseButton::Left),
        (bar_abs_x + bar_width - 1) as u16,
        bar_abs_y as u16,
    );
    harness.app.mouse(
        MouseEventKind::Up(MouseButton::Left),
        (bar_abs_x + bar_width - 1) as u16,
        bar_abs_y as u16,
    );
    let seeks: Vec<f64> = harness
        .commands()
        .into_iter()
        .filter_map(|command| match command {
            PlayerCommand::SeekAbsolute(seconds) => Some(seconds),
            _ => None,
        })
        .collect();
    assert_eq!(
        seeks.len(),
        3,
        "down + two drags should each seek: {seeks:?}"
    );
    assert!(seeks[0] < seeks[1] && seeks[1] < seeks[2]);
    assert!((seeks[2] - 245.0).abs() < 1e-6);

    // Clicks outside the progress bar (title row, time text before the bar) are ignored.
    harness.commands();
    harness
        .app
        .click((bar_abs_x + middle) as u16, (content_y) as u16);
    harness
        .app
        .click((bar_abs_x.saturating_sub(1)) as u16, bar_abs_y as u16);
    assert!(
        harness.commands().is_empty(),
        "clicks outside the progress bar must not seek"
    );

    // Seeking also works while paused and keeps the paused state.
    harness.app.press("space");
    harness.commands();
    let quarter = (bar_width - 1) / 4;
    harness
        .app
        .click((bar_abs_x + quarter) as u16, bar_abs_y as u16);
    let expected = fraction_to_seconds(quarter);
    match harness.commands().as_slice() {
        [PlayerCommand::SeekAbsolute(seconds)] => {
            assert!(
                (seconds - expected).abs() < 1e-6,
                "seeked to {seconds}, expected {expected}"
            );
        }
        other => panic!("expected one SeekAbsolute while paused, got {other:?}"),
    }
    assert_eq!(harness.ui.model.borrow().status, Status::Paused);
    assert!((harness.ui.model.borrow().position - expected).abs() < 0.01);
}

#[test]
fn volume_bar_supports_mouse_click_and_drag() {
    let harness = Harness::new(100, 30, 4);
    let _ = harness.screen();

    // Control bar geometry is local to ControlBar; derive its absolute origin from layout.
    let bar_rect = harness.ui.control_bar.rect();
    let (content_x, content_y) = (
        bar_rect.screen_x.round() as usize,
        bar_rect.screen_y.round() as usize,
    );
    let (vol_x, vol_y, vol_width) = harness
        .ui
        .control_bar
        .with(|bar| bar.volume_bar.get())
        .expect("volume bar geometry after paint");
    assert_eq!(vol_width, 10);
    assert_eq!(vol_y, 1);
    let abs_x = content_x + vol_x;
    let abs_y = content_y + vol_y;
    let volume_for = |offset: usize| offset as f64 / (vol_width - 1) as f64 * 100.0;

    // Clicking the middle of the volume bar sets that volume and updates the player.
    let middle = (vol_width - 1) / 2;
    harness.app.click((abs_x + middle) as u16, abs_y as u16);
    let expected = volume_for(middle);
    assert!((harness.ui.model.borrow().volume - expected).abs() < 0.01);
    assert!(
        matches!(
            harness.commands().last(),
            Some(PlayerCommand::SetVolume(volume)) if (volume - expected).abs() < 1e-6
        ),
        "expected SetVolume({expected})"
    );
    assert!(harness.screen().contains(&format!("{:.0}%", expected)));

    // Dragging across the whole bar sets 0 -> 100 and clamps beyond either edge.
    harness.commands();
    harness.app.mouse(
        MouseEventKind::Down(MouseButton::Left),
        abs_x as u16,
        abs_y as u16,
    );
    harness.app.mouse(
        MouseEventKind::Drag(MouseButton::Left),
        (abs_x + middle) as u16,
        abs_y as u16,
    );
    harness.app.mouse(
        MouseEventKind::Drag(MouseButton::Left),
        (abs_x + vol_width + 5) as u16,
        abs_y as u16,
    );
    harness.app.mouse(
        MouseEventKind::Up(MouseButton::Left),
        (abs_x + vol_width + 5) as u16,
        abs_y as u16,
    );
    let volumes: Vec<f64> = harness
        .commands()
        .into_iter()
        .filter_map(|command| match command {
            PlayerCommand::SetVolume(volume) => Some(volume),
            _ => None,
        })
        .collect();
    assert_eq!(
        volumes.len(),
        3,
        "down + two drags should set volume: {volumes:?}"
    );
    assert!(volumes[0].abs() < 1e-6);
    assert!((volumes[1] - expected).abs() < 1e-6);
    assert!((volumes[2] - 100.0).abs() < 1e-6);
    assert!((harness.ui.model.borrow().volume - 100.0).abs() < 0.01);

    // Clicking the volume bar while muted unmutes and applies the clicked level.
    harness.app.press("m");
    assert!(harness.ui.model.borrow().muted);
    harness.commands();
    let quarter = (vol_width - 1) / 4;
    harness.app.click((abs_x + quarter) as u16, abs_y as u16);
    let expected = volume_for(quarter);
    assert!(!harness.ui.model.borrow().muted);
    assert!((harness.ui.model.borrow().volume - expected).abs() < 0.01);
    let commands = harness.commands();
    assert!(commands.iter().any(
        |command| matches!(command, PlayerCommand::SetVolume(volume) if (volume - expected).abs() < 1e-6)
    ));
    assert!(commands.contains(&PlayerCommand::SetMuted(false)));

    // Clicking the VOL label toggles mute; the title row is ignored.
    harness.commands();
    assert!(!harness.ui.model.borrow().muted);
    harness.app.click((abs_x - 4) as u16, abs_y as u16);
    assert!(harness.ui.model.borrow().muted);
    assert!(harness.commands().contains(&PlayerCommand::SetMuted(true)));
    harness.commands();
    harness.app.click((abs_x + middle) as u16, content_y as u16);
    assert!(harness.commands().is_empty());
    assert!((harness.ui.model.borrow().volume - expected).abs() < 0.01);
}
