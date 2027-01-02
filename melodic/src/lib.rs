//! melodic: a terminal music player built on Rust and OpenTUI.

pub mod cli;
pub mod covers;
pub mod library;
pub mod model;
pub mod mpris;
pub mod nerd;
pub mod player;
pub mod prefs;
pub mod ui;

use opentui::prelude::*;
use std::ffi::OsString;
use std::path::Path;

/// Entry point shared by the binary and the tests.
pub fn run<I>(args: I) -> Result<(), Box<dyn std::error::Error>>
where
    I: IntoIterator<Item = OsString>,
{
    match cli::parse_args(args).map_err(invalid_input)? {
        cli::Command::Help => {
            print!("{}", cli::help_text());
            Ok(())
        }
        cli::Command::Version => {
            println!("melodic {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        cli::Command::Run(options) => play(&options.path, options.nerd_font, options.path_explicit),
    }
}

fn invalid_input(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
}

fn play(
    path: &Path,
    nerd_font: Option<bool>,
    path_explicit: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let session_prefs = prefs::SessionPrefs::load();
    let source = if !path_explicit
        && let Some(saved) = session_prefs.initial().source.as_ref()
        && saved.exists()
    {
        saved.clone()
    } else {
        path.to_path_buf()
    };
    let prepared = library::prepare(&source)?;
    let session_source = std::fs::canonicalize(&source).unwrap_or(source);
    let initial_tracks = library::placeholder_tracks(&prepared);
    let (track_tx, track_rx) = std::sync::mpsc::channel();
    let worker_tx = track_tx.clone();
    let worker_prepared = prepared.clone();
    if std::thread::Builder::new()
        .name("melodic-scan".to_string())
        .spawn(move || {
            let tracks = library::load_prepared(worker_prepared);
            let _ = worker_tx.send(tracks);
        })
        .is_err()
    {
        // Extremely unlikely fallback: finish loading synchronously if the thread cannot spawn.
        let tracks = library::load_prepared(prepared);
        let _ = track_tx.send(tracks);
    }

    let nerd_font = nerd::resolve(nerd_font);
    let volume_prefs = prefs::VolumePrefs::load();
    let initial_volume = volume_prefs
        .initial_volume()
        .unwrap_or(prefs::DEFAULT_VOLUME);
    let player = player::Player::spawn_with_volume(initial_volume)?;
    let mpris = mpris::MprisService::spawn();

    let options = AppOptions::default()
        .with_theme(Theme::terminal())
        .with_title("melodic");
    let app = App::new(options)?;
    let ui = ui::build_ui(
        &app,
        initial_tracks,
        player,
        mpris,
        nerd_font,
        volume_prefs,
        session_prefs,
    );
    ui.set_session_source(session_source);
    ui.attach_track_scan(track_rx);
    app.run()?;
    drop(ui);
    Ok(())
}
