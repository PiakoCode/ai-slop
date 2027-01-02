//! Command-line parsing for `melodic [folder/file]`.

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq)]
pub struct RunOptions {
    pub path: PathBuf,
    /// Whether `PATH` was given explicitly instead of defaulting to the current directory (or a
    /// remembered library source).
    pub path_explicit: bool,
    /// `Some(true)` forces Nerd Font icons, `Some(false)` forces the Unicode fallback, and `None`
    /// lets the environment / automatic font detection decide.
    pub nerd_font: Option<bool>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run(RunOptions),
    Help,
    Version,
}

pub const USAGE: &str = "Usage: melodic [OPTIONS] [PATH]";

pub fn help_text() -> String {
    format!(
        "\
melodic {version}
A terminal music player built with Rust and OpenTUI.

{USAGE}

Arguments:
  [PATH]  Audio file or folder to play. Folders are scanned recursively.
          Defaults to the last opened source, or the current directory on the
          first run.

Options:
  -h, --help       Show this help
  -V, --version    Show the version
      --nerd-font  Force Nerd Font playback icons
      --no-nerd-font
                   Force the Unicode playback icon fallback

Nerd Font icons:
  By default melodic checks whether a Nerd Font is installed (fontconfig and
  common font directories). Set MELODIC_NERD_FONT=1/0 (or auto) to override
  that check; --nerd-font / --no-nerd-font take precedence over the environment.

Controls:
  j/k, Up/Down       Move selection         Enter        Play selected track
  Space              Play / pause           n / p        Next / previous track
  Left/Right, h/l    Seek 5 seconds         + / -        Volume up / down
  m                  Mute                   s            Toggle shuffle
  r                  Cycle repeat mode      /            Search the library
  Tab                Toggle song list       Esc          Clear search / close list
  ?                  Toggle help            q, Ctrl+C    Quit

Playback:
  Audio is decoded and played by mpv. Install mpv and make sure it is on PATH,
  or point MELODIC_MPV at the executable. When a D-Bus session bus is available,
  melodic is also controllable through MPRIS2 as org.mpris.MediaPlayer2.melodic
  (for example with playerctl). Volume changes are remembered between runs in
  $XDG_CONFIG_HOME/melodic/volume (or ~/.config/melodic/volume); set
  MELODIC_CONFIG_DIR to use another directory.
",
        version = env!("CARGO_PKG_VERSION"),
        USAGE = USAGE
    )
}

pub fn parse_args<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut path: Option<PathBuf> = None;
    let mut nerd_font = None;
    let mut flags_done = false;

    for argument in args {
        if !flags_done {
            match argument.to_str() {
                Some("-h" | "--help") => return Ok(Command::Help),
                Some("-V" | "--version") => return Ok(Command::Version),
                Some("--nerd-font") => {
                    nerd_font = Some(true);
                    continue;
                }
                Some("--no-nerd-font") => {
                    nerd_font = Some(false);
                    continue;
                }
                Some("--") => {
                    flags_done = true;
                    continue;
                }
                Some(option) if option.starts_with('-') && option != "-" => {
                    return Err(format!("unknown option '{option}'\n{USAGE}"));
                }
                _ => {}
            }
        }
        if path.is_some() {
            return Err(format!("expected at most one path\n{USAGE}"));
        }
        path = Some(PathBuf::from(argument));
    }

    let (path, path_explicit) = match path {
        Some(path) => (path, true),
        None => (
            std::env::current_dir()
                .map_err(|error| format!("cannot read the current directory: {error}"))?,
            false,
        ),
    };
    Ok(Command::Run(RunOptions {
        path,
        path_explicit,
        nerd_font,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        parse_args(args.iter().map(OsString::from))
    }

    #[test]
    fn accepts_help_version_and_paths() {
        assert_eq!(parse(&["--help"]), Ok(Command::Help));
        assert_eq!(parse(&["-h"]), Ok(Command::Help));
        assert_eq!(parse(&["-V"]), Ok(Command::Version));
        assert_eq!(
            parse(&["/music"]),
            Ok(Command::Run(RunOptions {
                path: PathBuf::from("/music"),
                path_explicit: true,
                nerd_font: None,
            }))
        );
        assert_eq!(
            parse(&["song.flac"]),
            Ok(Command::Run(RunOptions {
                path: PathBuf::from("song.flac"),
                path_explicit: true,
                nerd_font: None,
            }))
        );
        assert_eq!(
            parse(&["--", "-odd-name.mp3"]),
            Ok(Command::Run(RunOptions {
                path: PathBuf::from("-odd-name.mp3"),
                path_explicit: true,
                nerd_font: None,
            }))
        );
    }

    #[test]
    fn accepts_nerd_font_overrides() {
        assert_eq!(
            parse(&["--nerd-font", "/music"]),
            Ok(Command::Run(RunOptions {
                path: PathBuf::from("/music"),
                path_explicit: true,
                nerd_font: Some(true),
            }))
        );
        assert_eq!(
            parse(&["/music", "--no-nerd-font"]),
            Ok(Command::Run(RunOptions {
                path: PathBuf::from("/music"),
                path_explicit: true,
                nerd_font: Some(false),
            }))
        );
        // The last flag wins, and `--` still protects paths starting with a dash.
        assert_eq!(
            parse(&["--nerd-font", "--no-nerd-font", "/music"]),
            Ok(Command::Run(RunOptions {
                path: PathBuf::from("/music"),
                path_explicit: true,
                nerd_font: Some(false),
            }))
        );
    }

    #[test]
    fn rejects_unknown_options_and_extra_paths() {
        assert!(parse(&["--bogus"]).unwrap_err().contains("unknown option"));
        assert!(parse(&["a", "b"]).unwrap_err().contains("at most one path"));
    }

    #[test]
    fn no_arguments_defaults_to_the_current_directory() {
        match parse(&[]).unwrap() {
            Command::Run(options) => {
                assert_eq!(options.path, std::env::current_dir().unwrap());
                assert!(!options.path_explicit);
                assert_eq!(options.nerd_font, None);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
