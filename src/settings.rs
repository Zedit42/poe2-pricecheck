//! Small persistent preferences that are not configuration.
//!
//! `config.toml` belongs to the user: the application never rewrites it. The
//! first-run tip and window position go here instead, in `state.toml` next to
//! it. Losing this file costs one extra tip, nothing more, which is why every
//! read failure falls back to defaults instead of an error.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Show the "press . with an item under the cursor" panel on launch.
    pub show_tip: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { show_tip: true }
    }
}

impl Settings {
    pub fn parse(src: &str) -> Settings {
        let mut s = Settings::default();
        if let Ok(doc) = src.parse::<toml::Value>() {
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("show_tip"))
                .and_then(|v| v.as_bool())
            {
                s.show_tip = v;
            }
        }
        s
    }

    pub fn to_toml(&self) -> String {
        format!(
            "# Written by poe2-pricecheck. Safe to delete: defaults come back.\n\
             [ui]\n\
             show_tip = {}\n",
            self.show_tip
        )
    }
}

pub fn path() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "poe2pricecheck", "poe2-pricecheck")
        .map(|p| p.config_dir().join("state.toml"))
}

pub fn load() -> Settings {
    match path() {
        Some(p) => load_from(&p),
        None => Settings::default(),
    }
}

pub fn load_from(p: &Path) -> Settings {
    match std::fs::read_to_string(p) {
        Ok(src) => Settings::parse(&src),
        Err(_) => Settings::default(),
    }
}

/// Writes the settings, creating the directory. Returns the error so a caller
/// that cares (tests) can see it; the window ignores it on purpose.
pub fn save(s: &Settings) -> std::io::Result<()> {
    let p = path().ok_or_else(|| std::io::Error::other("no configuration directory"))?;
    save_to(&p, s)
}

pub fn save_to(p: &Path, s: &Settings) -> std::io::Result<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(p, s.to_toml())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shows_the_tip() {
        assert!(Settings::default().show_tip);
    }

    #[test]
    fn round_trip() {
        let s = Settings { show_tip: false };
        assert_eq!(Settings::parse(&s.to_toml()), s);
        let s = Settings { show_tip: true };
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    #[test]
    fn broken_file_falls_back_to_defaults() {
        assert_eq!(Settings::parse("[[["), Settings::default());
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("[ui]\nshow_tip = 7"), Settings::default());
    }

    #[test]
    fn missing_file_falls_back_to_defaults() {
        let mut p = std::env::temp_dir();
        p.push(format!("poe2pc-state-{}-missing.toml", std::process::id()));
        let _ = std::fs::remove_file(&p);
        assert_eq!(load_from(&p), Settings::default());
    }

    #[test]
    fn saved_preference_is_read_back() {
        let mut p = std::env::temp_dir();
        p.push(format!("poe2pc-state-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&p);
        save_to(&p, &Settings { show_tip: false }).unwrap();
        assert!(!load_from(&p).show_tip);
        let _ = std::fs::remove_file(&p);
    }
}
