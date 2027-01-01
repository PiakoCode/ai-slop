//! Nerd Font icon support.
//!
//! Terminals cannot reliably report the font they render, so melodic checks for an installed Nerd
//! Font (via fontconfig and the common font directories) and accepts explicit overrides through
//! `--nerd-font` / `--no-nerd-font` or the `MELODIC_NERD_FONT` environment variable. When no Nerd
//! Font is detected, the UI keeps its existing Unicode playback symbols.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Auto,
    Enabled,
    Disabled,
}

/// Decide whether to use Nerd Font playback icons. CLI flags win over the environment, which wins
/// over automatic detection.
pub fn resolve(cli_override: Option<bool>) -> bool {
    let env_value = env::var("MELODIC_NERD_FONT").ok();
    resolve_with(
        cli_override,
        env_value.as_deref(),
        detect_installed_nerd_font,
    )
}

fn resolve_with(
    cli_override: Option<bool>,
    env_value: Option<&str>,
    detect: impl FnOnce() -> bool,
) -> bool {
    if let Some(forced) = cli_override {
        return forced;
    }
    match parse_mode(env_value) {
        Mode::Enabled => true,
        Mode::Disabled => false,
        Mode::Auto => detect(),
    }
}

fn parse_mode(value: Option<&str>) -> Mode {
    let normalized = value.map(|text| text.trim().to_ascii_lowercase());
    match normalized.as_deref() {
        Some("1" | "true" | "on" | "yes" | "nerd" | "nerd-font") => Mode::Enabled,
        Some("0" | "false" | "off" | "no" | "fallback" | "unicode") => Mode::Disabled,
        _ => Mode::Auto,
    }
}

fn detect_installed_nerd_font() -> bool {
    detect_with_fontconfig().unwrap_or(false)
        || font_dirs().iter().any(|dir| dir_has_nerd_font(dir, 0))
}

fn detect_with_fontconfig() -> Option<bool> {
    let output = Command::new("fc-list")
        .arg("--format=%{family}\n")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(font_list_has_nerd_font(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

fn font_list_has_nerd_font(text: &str) -> bool {
    text.lines().any(is_nerd_font_name)
}

fn is_nerd_font_name(name: &str) -> bool {
    name.to_ascii_lowercase().contains("nerd")
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
        dirs.push(home.join("Library/Fonts"));
    }
    dirs.push(PathBuf::from("/usr/share/fonts"));
    dirs.push(PathBuf::from("/usr/local/share/fonts"));
    dirs.push(PathBuf::from("/Library/Fonts"));
    dirs.push(PathBuf::from("/System/Library/Fonts"));
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft/Windows/Fonts"));
    }
    dirs
}

fn dir_has_nerd_font(dir: &Path, depth: u8) -> bool {
    const MAX_DEPTH: u8 = 3;
    if depth > MAX_DEPTH {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_nerd_font_name)
        {
            return true;
        }
        if depth < MAX_DEPTH
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && dir_has_nerd_font(&path, depth + 1)
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_and_environment_override_detection() {
        let never = || false;
        let always = || true;
        assert!(!resolve_with(None, None, never));
        assert!(resolve_with(None, Some("auto"), always));
        assert!(resolve_with(None, Some("1"), never));
        assert!(resolve_with(None, Some("true"), never));
        assert!(!resolve_with(None, Some("0"), always));
        assert!(!resolve_with(None, Some("fallback"), always));
        // CLI flags take precedence over the environment.
        assert!(resolve_with(Some(true), Some("0"), never));
        assert!(!resolve_with(Some(false), Some("1"), always));
        // Unknown or missing values fall back to auto detection.
        assert!(resolve_with(None, Some("bogus"), always));
        assert!(!resolve_with(None, Some("bogus"), never));
    }

    #[test]
    fn recognizes_nerd_font_family_names() {
        assert!(is_nerd_font_name("JetBrainsMono Nerd Font"));
        assert!(is_nerd_font_name("SymbolsNerdFontMono-Regular.ttf"));
        assert!(is_nerd_font_name("FiraCode Nerd Font Mono"));
        assert!(!is_nerd_font_name("DejaVu Sans"));
        assert!(!is_nerd_font_name("Noto Sans CJK"));
        assert!(font_list_has_nerd_font(
            "DejaVu Sans\nJetBrainsMono Nerd Font\nNoto Sans\n"
        ));
        assert!(!font_list_has_nerd_font("DejaVu Sans\nNoto Sans\n"));
    }
}
