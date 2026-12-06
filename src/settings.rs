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
    /// Where the price panel was last dragged, in the same units the window
    /// position uses. `None` until the user moves it, which is what makes the
    /// default position a default rather than a stored value.
    pub panel_at: Option<(f32, f32)>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            show_tip: true,
            panel_at: None,
        }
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
            let x = doc
                .get("ui")
                .and_then(|u| u.get("panel_x"))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
            let y = doc
                .get("ui")
                .and_then(|u| u.get("panel_y"))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
            if let (Some(x), Some(y)) = (x, y) {
                // A position that is not a number is not a position. NaN would
                // poison every comparison downstream.
                if x.is_finite() && y.is_finite() {
                    s.panel_at = Some((x as f32, y as f32));
                }
            }
        }
        s
    }

    pub fn to_toml(&self) -> String {
        let mut out = format!(
            "# Written by poe2-pricecheck. Safe to delete: defaults come back.\n\
             [ui]\n\
             show_tip = {}\n",
            self.show_tip
        );
        if let Some((x, y)) = self.panel_at {
            out.push_str(&format!("panel_x = {x:.0}\npanel_y = {y:.0}\n"));
        }
        out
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
        let s = Settings {
            show_tip: false,
            panel_at: None,
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
        let s = Settings {
            show_tip: true,
            panel_at: Some((640.0, 480.0)),
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
        // A negative position is a real position: the left monitor.
        let s = Settings {
            show_tip: true,
            panel_at: Some((-1500.0, 200.0)),
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    /// A missing or broken coordinate must not invent one: the default position
    /// is chosen by `placement`, not by the settings file.
    #[test]
    fn half_a_position_is_no_position() {
        let s = Settings::parse("[ui]\nshow_tip = true\npanel_x = 100\n");
        assert_eq!(s.panel_at, None);
        let s = Settings::parse("[ui]\npanel_x = 100\npanel_y = 200\n");
        assert_eq!(s.panel_at, Some((100.0, 200.0)));
        let s = Settings::parse("[ui]\npanel_x = \"left\"\npanel_y = 200\n");
        assert_eq!(s.panel_at, None);
    }

    /// The file is written from the whole struct, so a save must not lose an
    /// unrelated preference: setting the panel position used to overwrite
    /// `show_tip` with a hard-coded value.
    #[test]
    fn saving_one_preference_keeps_the_other() {
        let mut p = std::env::temp_dir();
        p.push(format!("poe2pc-state-both-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let first = Settings {
            show_tip: false,
            panel_at: None,
        };
        save_to(&p, &first).unwrap();
        let mut again = load_from(&p);
        again.panel_at = Some((300.0, 400.0));
        save_to(&p, &again).unwrap();
        let back = load_from(&p);
        assert!(!back.show_tip, "show_tip was lost");
        assert_eq!(back.panel_at, Some((300.0, 400.0)));
        let _ = std::fs::remove_file(&p);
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
        save_to(
            &p,
            &Settings {
                show_tip: false,
                panel_at: None,
            },
        )
        .unwrap();
        assert!(!load_from(&p).show_tip);
        let _ = std::fs::remove_file(&p);
    }
}
