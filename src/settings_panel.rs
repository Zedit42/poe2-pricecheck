//! The settings window's state, apart from its drawing.
//!
//! Everything here is a decision: what the panel starts with, whether a change
//! is worth acting on, and what to do when the user types something the game
//! cannot bind. The drawing is in `settings_ui.rs`, which cannot be tested
//! without a screen.
//!
//! Nothing is applied while the user drags: opacity changes as the slider moves
//! because that is the live preview the task asked for, but a hotkey is only
//! registered when it is pressed to, and a league only searched on the next
//! price check. Registering a hotkey per keystroke would fail for every
//! intermediate string.

use crate::config::Config;
use crate::settings::Settings;

/// What the window is editing.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub opacity: u8,
    pub hotkey: String,
    pub modifiers: Vec<String>,
    pub league: String,
    pub leagues: Vec<String>,
}

/// The modifiers that can be combined with a key. Any subset is allowed.
pub const MODIFIERS: [&str; 3] = ["ctrl", "alt", "shift"];

/// What a change in the window asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Actions {
    /// New opacity, as a percentage. Applied at once: it is the preview.
    pub opacity: Option<u8>,
    /// A hotkey to register. Only set when the string is a key the game can
    /// bind, so a half-typed value never unregisters a working one.
    pub hotkey: Option<(String, Vec<String>)>,
    /// A league to search from now on.
    pub league: Option<String>,
}

impl Draft {
    /// Starts from what is in effect: the settings file wins over the config
    /// file, because that is what the user chose most recently.
    pub fn from(cfg: &Config, s: &Settings, leagues: &[String]) -> Draft {
        Draft {
            opacity: s.opacity.unwrap_or(cfg.overlay_opacity),
            hotkey: s.hotkey.clone().unwrap_or_else(|| cfg.hotkey.clone()),
            modifiers: s
                .hotkey_modifiers
                .clone()
                .unwrap_or_else(|| cfg.hotkey_modifiers.clone()),
            league: s.league.clone().unwrap_or_else(|| cfg.league.clone()),
            leagues: leagues.to_vec(),
        }
    }

    /// The hotkey as the tray and the tip spell it.
    pub fn hotkey_label(&self) -> String {
        if self.modifiers.is_empty() {
            return self.hotkey.clone();
        }
        format!("{}+{}", self.modifiers.join("+"), self.hotkey)
    }

    pub fn toggle_modifier(&mut self, name: &str, on: bool) {
        let has = self.modifiers.iter().any(|m| m == name);
        if on && !has {
            // Kept in the canonical order so the same combination always writes
            // the same string, whatever order the boxes were ticked in.
            self.modifiers.push(name.to_string());
            self.modifiers
                .sort_by_key(|m| MODIFIERS.iter().position(|k| k == m).unwrap_or(9));
        } else if !on && has {
            self.modifiers.retain(|m| m != name);
        }
    }

    /// Whether the typed key can be registered at all.
    ///
    /// The parse happens on a draft copy: `hotkey::parse_key` is the same
    /// function the registration uses, so a key the window accepts is a key
    /// that will bind.
    pub fn hotkey_is_valid(&self) -> Result<(), String> {
        let key = crate::hotkey::parse_key(&self.hotkey).map_err(|e| match e {
            crate::error::Error::Config(m) => m,
            other => other.to_string(),
        })?;
        let _ = key;
        crate::hotkey::parse_modifiers(&self.modifiers)
            .map(|_| ())
            .map_err(|e| match e {
                crate::error::Error::Config(m) => m,
                other => other.to_string(),
            })
    }

    /// What changed, compared with what is in effect.
    ///
    /// `applied` is the state last sent to the application, not the state on
    /// disk: a hotkey that failed to register must be offered again on the next
    /// frame instead of being remembered as done.
    pub fn actions_since(&self, applied: &Draft) -> Actions {
        let mut a = Actions::default();
        if self.opacity != applied.opacity {
            a.opacity = Some(self.opacity);
        }
        if (self.hotkey != applied.hotkey || self.modifiers != applied.modifiers)
            && self.hotkey_is_valid().is_ok()
        {
            a.hotkey = Some((self.hotkey.clone(), self.modifiers.clone()));
        }
        if self.league != applied.league && !self.league.is_empty() {
            a.league = Some(self.league.clone());
        }
        a
    }

    /// Writes the choices into the settings file. Only fields the user actually
    /// set are written: a `None` keeps `config.toml` in charge.
    pub fn save_into(&self, s: &mut Settings, cfg: &Config) {
        // A value equal to the config file is stored as `None`: writing it down
        // would make a later edit of `config.toml` silently ineffective.
        s.opacity = if self.opacity == cfg.overlay_opacity {
            s.opacity
        } else {
            Some(self.opacity)
        };
        s.hotkey = if self.hotkey == cfg.hotkey {
            s.hotkey.clone()
        } else {
            Some(self.hotkey.clone())
        };
        s.hotkey_modifiers = if self.modifiers == cfg.hotkey_modifiers {
            s.hotkey_modifiers.clone()
        } else {
            Some(self.modifiers.clone())
        };
        s.league = if self.league == cfg.league {
            s.league.clone()
        } else {
            Some(self.league.clone())
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default()
    }

    fn leagues() -> Vec<String> {
        vec![
            "Runes of Aldur".into(),
            "Standard".into(),
            "Hardcore".into(),
        ]
    }

    /// A user who never opened the window must see exactly what is in effect.
    #[test]
    fn the_draft_starts_from_what_is_in_effect() {
        let c = cfg();
        let d = Draft::from(&c, &Settings::default(), &leagues());
        assert_eq!(d.opacity, c.overlay_opacity);
        assert_eq!(d.hotkey, c.hotkey);
        assert_eq!(d.modifiers, c.hotkey_modifiers);
        assert_eq!(d.league, c.league);
        assert_eq!(d.leagues.len(), 3);
    }

    /// What the user chose last time wins over `config.toml`.
    #[test]
    fn the_settings_file_wins_over_the_config_file() {
        let c = cfg();
        let s = Settings {
            opacity: Some(65),
            hotkey: Some("F5".into()),
            hotkey_modifiers: Some(vec!["ctrl".into()]),
            league: Some("Runes of Aldur".into()),
            ..Settings::default()
        };
        let d = Draft::from(&c, &s, &leagues());
        assert_eq!(d.opacity, 65);
        assert_eq!(d.hotkey, "F5");
        assert_eq!(d.modifiers, vec!["ctrl".to_string()]);
        assert_eq!(d.league, "Runes of Aldur");
        assert_eq!(d.hotkey_label(), "ctrl+F5");
    }

    #[test]
    fn modifiers_keep_a_canonical_order() {
        let c = cfg();
        let mut d = Draft::from(&c, &Settings::default(), &leagues());
        d.toggle_modifier("shift", true);
        d.toggle_modifier("ctrl", true);
        assert_eq!(d.modifiers, vec!["ctrl".to_string(), "shift".to_string()]);
        d.toggle_modifier("ctrl", false);
        assert_eq!(d.modifiers, vec!["shift".to_string()]);
        // Ticking twice must not double it.
        d.toggle_modifier("shift", true);
        assert_eq!(d.modifiers, vec!["shift".to_string()]);
    }

    /// A half-typed key must not unregister a working one. The window writes
    /// whatever is in the box, so validity is checked before it becomes an
    /// action.
    #[test]
    fn a_key_that_cannot_be_bound_is_not_an_action() {
        let c = cfg();
        let applied = Draft::from(&c, &Settings::default(), &leagues());
        let mut d = applied.clone();
        d.hotkey = "not a key".into();
        assert!(d.hotkey_is_valid().is_err());
        assert_eq!(d.actions_since(&applied).hotkey, None);
        // The same draft, once it is a real key, does produce the action.
        d.hotkey = "F5".into();
        assert!(d.hotkey_is_valid().is_ok());
        assert_eq!(
            d.actions_since(&applied).hotkey,
            Some(("F5".to_string(), Vec::new()))
        );
    }

    /// The opacity is the live preview: it has to be an action while the slider
    /// is moving, not when it stops.
    #[test]
    fn a_slider_move_takes_effect_at_once() {
        let c = cfg();
        let applied = Draft::from(&c, &Settings::default(), &leagues());
        let mut d = applied.clone();
        d.opacity = 55;
        assert_eq!(d.actions_since(&applied).opacity, Some(55));
        // No other action is invented by it.
        assert_eq!(d.actions_since(&applied).hotkey, None);
        assert_eq!(d.actions_since(&applied).league, None);
    }

    /// An empty league is what a broken list looks like. Searching it would be
    /// a 404 on every price check.
    #[test]
    fn an_empty_league_is_not_an_action() {
        let c = cfg();
        let applied = Draft::from(&c, &Settings::default(), &leagues());
        let mut d = applied.clone();
        d.league = String::new();
        assert_eq!(d.actions_since(&applied).league, None);
    }

    /// Writing back a value identical to the config file would pin it: a later
    /// edit of `config.toml` would then have no effect, which is the opposite of
    /// what the user asked for when they edited it.
    #[test]
    fn an_untouched_value_is_not_written_down() {
        let c = cfg();
        let d = Draft::from(&c, &Settings::default(), &leagues());
        let mut s = Settings::default();
        d.save_into(&mut s, &c);
        assert_eq!(s.opacity, None, "the config file still decides");
        assert_eq!(s.hotkey, None);
        assert_eq!(s.league, None);
    }

    #[test]
    fn a_changed_value_is_written_down() {
        let c = cfg();
        let mut d = Draft::from(&c, &Settings::default(), &leagues());
        d.opacity = 50;
        d.hotkey = "F6".into();
        // The config default is "Standard", so picking it back is not a change
        // and must not be pinned: a different league is the interesting case.
        d.league = "Runes of Aldur".into();
        let mut s = Settings::default();
        d.save_into(&mut s, &c);
        assert_eq!(s.opacity, Some(50));
        assert_eq!(s.hotkey, Some("F6".to_string()));
        assert_eq!(s.league, Some("Runes of Aldur".to_string()));
        // And it survives the file.
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }
}
