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
    /// Panel opacity as a percentage, set from the settings window. `None`
    /// means "whatever `config.toml` says", so a user who never opened the
    /// settings window keeps the file's value.
    pub opacity: Option<u8>,
    /// Hotkey chosen in the settings window, and its modifiers. `None` means
    /// "from `config.toml`". Kept apart from the config file because the config
    /// belongs to the user and the application never rewrites it.
    pub hotkey: Option<String>,
    pub hotkey_modifiers: Option<Vec<String>>,
    /// League chosen in the settings window. `None` means "from `config.toml`".
    pub league: Option<String>,
    /// Category window: is it open. `None` means "as it was in the last
    /// release", i.e. closed: a new window must not appear uninvited.
    pub categories_open: Option<bool>,
    /// The category the window was last showing.
    pub category: Option<String>,
    /// Where the category window was dragged to.
    pub category_at: Option<(f32, f32)>,
    /// Seconds between refreshes in the category window.
    pub category_refresh_secs: Option<u64>,
    /// Category groups hidden from the picker, by `static.json` id. `None`
    /// means "none hidden", which is every group: a first launch shows all
    /// fourteen, and the user removes the ones they do not play.
    pub category_hidden: Option<Vec<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            show_tip: true,
            panel_at: None,
            opacity: None,
            hotkey: None,
            hotkey_modifiers: None,
            league: None,
            categories_open: None,
            category: None,
            category_at: None,
            category_refresh_secs: None,
            category_hidden: None,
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
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("opacity"))
                .and_then(|v| v.as_integer())
            {
                // A value outside the clamp is a broken file, not a request
                // for an invisible panel: fall back to the file default.
                if (1..=100).contains(&v) {
                    s.opacity = Some(v as u8);
                }
            }
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("hotkey"))
                .and_then(|v| v.as_str())
            {
                if !v.trim().is_empty() {
                    s.hotkey = Some(v.to_string());
                }
            }
            if let Some(v) = get_modifiers(&doc) {
                s.hotkey_modifiers = Some(v);
            }
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("league"))
                .and_then(|v| v.as_str())
            {
                if !v.trim().is_empty() {
                    s.league = Some(v.to_string());
                }
            }
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("categories_open"))
                .and_then(|v| v.as_bool())
            {
                s.categories_open = Some(v);
            }
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("category"))
                .and_then(|v| v.as_str())
            {
                if !v.trim().is_empty() {
                    s.category = Some(v.to_string());
                }
            }
            let cx = doc
                .get("ui")
                .and_then(|u| u.get("category_x"))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
            let cy = doc
                .get("ui")
                .and_then(|u| u.get("category_y"))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
            if let (Some(x), Some(y)) = (cx, cy) {
                if x.is_finite() && y.is_finite() {
                    s.category_at = Some((x as f32, y as f32));
                }
            }
            if let Some(arr) = doc
                .get("ui")
                .and_then(|u| u.get("category_hidden"))
                .and_then(|v| v.as_array())
            {
                // A list with a non-string in it is a broken file: the whole
                // field is dropped rather than half-read, so the picker shows
                // everything instead of an unpredictable subset.
                let mut ids = Vec::with_capacity(arr.len());
                let mut ok = true;
                for v in arr {
                    match v.as_str() {
                        Some(s) if !s.trim().is_empty() => ids.push(s.to_string()),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    s.category_hidden = Some(ids);
                }
            }
            if let Some(v) = doc
                .get("ui")
                .and_then(|u| u.get("category_refresh_secs"))
                .and_then(|v| v.as_integer())
            {
                // Below the minimum is a broken file rather than a request: the
                // exchange policy would lock the user out within half a minute.
                if v >= crate::category_panel::MIN_REFRESH_SECS as i64 {
                    s.category_refresh_secs = Some(v as u64);
                }
            }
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
        if let Some(v) = self.opacity {
            out.push_str(&format!("opacity = {v}\n"));
        }
        if let Some(v) = &self.hotkey {
            out.push_str(&format!("hotkey = {}\n", toml_string(v)));
        }
        if let Some(v) = &self.hotkey_modifiers {
            let items: Vec<String> = v.iter().map(|m| toml_string(m)).collect();
            out.push_str(&format!("hotkey_modifiers = [{}]\n", items.join(", ")));
        }
        if let Some(v) = &self.league {
            out.push_str(&format!("league = {}\n", toml_string(v)));
        }
        if let Some(v) = self.categories_open {
            out.push_str(&format!("categories_open = {v}\n"));
        }
        if let Some(v) = &self.category {
            out.push_str(&format!("category = {}\n", toml_string(v)));
        }
        if let Some((x, y)) = self.category_at {
            out.push_str(&format!("category_x = {x:.0}\ncategory_y = {y:.0}\n"));
        }
        if let Some(v) = self.category_refresh_secs {
            out.push_str(&format!("category_refresh_secs = {v}\n"));
        }
        if let Some(v) = &self.category_hidden {
            let items: Vec<String> = v.iter().map(|m| toml_string(m)).collect();
            out.push_str(&format!("category_hidden = [{}]\n", items.join(", ")));
        }
        out
    }
}

/// A TOML basic string. The only characters that matter here are the quote and
/// the backslash; a league named `Standard` needs neither, but a hotkey of `\\`
/// or a name with a quote would otherwise write a file that cannot be read back.
fn toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Reads `hotkey_modifiers` as a string array. Anything else is ignored rather
/// than guessed at, like every other field in this file.
fn get_modifiers(doc: &toml::Value) -> Option<Vec<String>> {
    let arr = doc
        .get("ui")
        .and_then(|u| u.get("hotkey_modifiers"))
        .and_then(|v| v.as_array())?;
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        out.push(v.as_str()?.to_string());
    }
    Some(out)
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
            opacity: None,
            hotkey: None,
            hotkey_modifiers: None,
            league: None,
            categories_open: None,
            category: None,
            category_at: None,
            category_refresh_secs: None,
            category_hidden: None,
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
        let s = Settings {
            show_tip: true,
            panel_at: Some((640.0, 480.0)),
            opacity: None,
            hotkey: None,
            hotkey_modifiers: None,
            league: None,
            categories_open: None,
            category: None,
            category_at: None,
            category_refresh_secs: None,
            category_hidden: None,
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
        // A negative position is a real position: the left monitor.
        let s = Settings {
            show_tip: true,
            panel_at: Some((-1500.0, 200.0)),
            opacity: None,
            hotkey: None,
            hotkey_modifiers: None,
            league: None,
            categories_open: None,
            category: None,
            category_at: None,
            category_refresh_secs: None,
            category_hidden: None,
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
            opacity: None,
            hotkey: None,
            hotkey_modifiers: None,
            league: None,
            categories_open: None,
            category: None,
            category_at: None,
            category_refresh_secs: None,
            category_hidden: None,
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

    /// Everything the settings window can change has to survive a restart:
    /// that window is the only way to set an opacity, a hotkey or a league
    /// without editing a file by hand.
    #[test]
    fn the_settings_window_choices_round_trip() {
        let s = Settings {
            opacity: Some(65),
            hotkey: Some("F5".into()),
            hotkey_modifiers: Some(vec!["ctrl".into(), "alt".into()]),
            league: Some("HC Runes of Aldur".into()),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    /// `None` is not the same as a value: it means "the config file decides",
    /// so a user who never opened the settings window keeps `config.toml`.
    #[test]
    fn an_unset_choice_stays_unset() {
        let s = Settings {
            show_tip: true,
            panel_at: None,
            opacity: None,
            hotkey: None,
            hotkey_modifiers: None,
            league: None,
            categories_open: None,
            category: None,
            category_at: None,
            category_refresh_secs: None,
            category_hidden: None,
        };
        let back = Settings::parse(&s.to_toml());
        assert_eq!(back.opacity, None);
        assert_eq!(back.hotkey, None);
        assert_eq!(back.hotkey_modifiers, None);
        assert_eq!(back.league, None);
    }

    /// A hotkey of `\\` or a league with a quote would write a file that could
    /// not be read back. The writer escapes them.
    #[test]
    fn awkward_characters_survive_the_file() {
        let s = Settings {
            opacity: Some(80),
            hotkey: Some("\\".into()),
            league: Some(r#"The "hard" league"#.into()),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    /// 0 would make the panel invisible and 200 would silently wrap. Neither is
    /// a request; both are a file somebody edited by hand.
    #[test]
    fn an_impossible_opacity_is_ignored() {
        assert_eq!(Settings::parse("[ui]\nopacity = 0\n").opacity, None);
        assert_eq!(Settings::parse("[ui]\nopacity = 200\n").opacity, None);
        assert_eq!(Settings::parse("[ui]\nopacity = 80\n").opacity, Some(80));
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
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!load_from(&p).show_tip);
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod category_tests {
    use super::*;

    #[test]
    fn a_category_window_position_survives_a_round_trip() {
        let s = Settings {
            categories_open: Some(true),
            category: Some("Breach".into()),
            category_at: Some((120.0, 340.0)),
            category_refresh_secs: Some(300),
            ..Default::default()
        };
        let back = Settings::parse(&s.to_toml());
        assert_eq!(back.categories_open, Some(true));
        assert_eq!(back.category.as_deref(), Some("Breach"));
        assert_eq!(back.category_at, Some((120.0, 340.0)));
        assert_eq!(back.category_refresh_secs, Some(300));
    }

    #[test]
    fn a_refresh_below_the_measured_minimum_is_ignored() {
        // 5 s would spend the exchange budget (5 per 15 s) within a minute.
        let s = Settings::parse("[ui]\ncategory_refresh_secs = 5\n");
        assert!(s.category_refresh_secs.is_none());
    }

    #[test]
    fn an_absent_file_does_not_open_the_category_window() {
        // A first launch must not put a new window on screen unasked.
        assert!(Settings::parse("").categories_open.is_none());
    }
}

#[cfg(test)]
mod category_hidden_tests {
    use super::*;

    /// A first launch hides nothing: all fourteen groups show in the picker.
    #[test]
    fn nothing_is_hidden_by_default() {
        assert_eq!(Settings::default().category_hidden, None);
    }

    #[test]
    fn a_hidden_list_survives_a_round_trip() {
        let s = Settings {
            category_hidden: Some(vec!["Ritual".into(), "Vaal".into()]),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    /// A broken entry must not be half-read: the field is dropped whole, so the
    /// picker shows everything rather than an arbitrary subset.
    #[test]
    fn a_list_with_a_non_string_is_dropped_whole() {
        let s = Settings::parse("[ui]\ncategory_hidden = [\"Ritual\", 3]\n");
        assert_eq!(s.category_hidden, None);
    }

    #[test]
    fn an_empty_list_round_trips_as_empty() {
        let s = Settings {
            category_hidden: Some(Vec::new()),
            ..Default::default()
        };
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }
}
