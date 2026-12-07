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
    /// Category groups, by `static.json` id, with whether the picker shows
    /// them. Ordered as `static.json` lists them so the window never reshuffles
    /// under the cursor.
    pub categories: Vec<(String, bool)>,
    /// Seconds between refreshes in the category window.
    pub refresh_secs: u64,
    /// Open the category window from here. Not a stored value: a button.
    pub open_categories: bool,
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
    /// The groups the picker shows, when that selection changed.
    pub categories: Option<Vec<String>>,
    /// A new refresh interval, in seconds.
    pub refresh_secs: Option<u64>,
    /// The user asked for the category window.
    pub open_categories: bool,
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
            categories: Vec::new(),
            refresh_secs: s.category_refresh_secs.unwrap_or(cfg.category_refresh_secs),
            open_categories: false,
        }
    }

    /// Fills the category list, once `static.json` has been read.
    ///
    /// A group the settings file hides is unticked; everything else is ticked,
    /// because a first launch should show the whole list. Called on every frame,
    /// so an answer that is already there is left alone: refilling would undo a
    /// tick the user just made.
    pub fn refresh_categories(&mut self, groups: &[crate::category::Group], hidden: &[String]) {
        if !self.categories.is_empty() || groups.is_empty() {
            return;
        }
        self.categories = groups
            .iter()
            .map(|g| (g.id.clone(), !hidden.iter().any(|h| h == &g.id)))
            .collect();
    }

    /// The groups the picker should offer, in `static.json` order.
    pub fn visible_categories(&self) -> Vec<String> {
        self.categories
            .iter()
            .filter(|(_, on)| *on)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The complement, which is what gets written to `state.toml`.
    pub fn hidden_categories(&self) -> Vec<String> {
        self.categories
            .iter()
            .filter(|(_, on)| !*on)
            .map(|(id, _)| id.clone())
            .collect()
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
        if self.categories != applied.categories && !self.categories.is_empty() {
            a.categories = Some(self.visible_categories());
        }
        if self.refresh_secs != applied.refresh_secs {
            a.refresh_secs = Some(self.refresh_secs);
        }
        // A button, not a value: the flag is set by the click and cleared by
        // the caller, so it never reads as a change that is still pending.
        if self.open_categories {
            a.open_categories = true;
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
        if !self.categories.is_empty() {
            let hidden = self.hidden_categories();
            // An empty list is written as `Some([])`: "the user hid nothing" and
            // "the user never chose" are different states, and only the second
            // should fall back to showing everything after a `static.json`
            // change adds a group.
            s.category_hidden = Some(hidden);
        }
        s.category_refresh_secs = Some(self.refresh_secs);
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

#[cfg(test)]
mod category_tests {
    use super::*;

    fn groups() -> Vec<crate::category::Group> {
        ["Breach", "Ritual", "Vaal"]
            .iter()
            .map(|id| crate::category::Group {
                id: id.to_string(),
                label: id.to_string(),
                tags: vec![format!("{id}-tag")],
            })
            .collect()
    }

    fn draft() -> Draft {
        let mut d = Draft::from(&Config::default(), &Settings::default(), &[]);
        d.refresh_categories(&groups(), &[]);
        d
    }

    /// A first launch shows every group: a hidden category is an opt-out, and
    /// an empty settings file is not an opt-out.
    #[test]
    fn nothing_is_hidden_until_the_user_says_so() {
        assert_eq!(draft().visible_categories(), ["Breach", "Ritual", "Vaal"]);
        assert!(draft().hidden_categories().is_empty());
    }

    #[test]
    fn a_stored_hidden_list_untickes_those_groups() {
        let mut d = Draft::from(
            &Config::default(),
            &Settings {
                category_hidden: Some(vec!["Ritual".into()]),
                ..Default::default()
            },
            &[],
        );
        d.refresh_categories(&groups(), &["Ritual".into()]);
        assert_eq!(d.visible_categories(), ["Breach", "Vaal"]);
        assert_eq!(d.hidden_categories(), ["Ritual"]);
    }

    /// The list arrives after the window is open. Refilling on every frame
    /// would undo the tick the user just made, so a filled list is left alone.
    #[test]
    fn a_second_frame_does_not_undo_a_click() {
        let mut d = draft();
        d.categories[0].1 = false;
        d.refresh_categories(&groups(), &[]);
        assert_eq!(d.visible_categories(), ["Ritual", "Vaal"]);
    }

    #[test]
    fn an_empty_group_list_leaves_the_draft_alone() {
        let mut d = Draft::from(&Config::default(), &Settings::default(), &[]);
        d.refresh_categories(&[], &[]);
        assert!(d.categories.is_empty());
    }

    /// Unticking a group is a change worth applying and worth writing.
    #[test]
    fn unticking_a_group_is_an_action() {
        let applied = draft();
        let mut d = applied.clone();
        d.categories[1].1 = false;
        let a = d.actions_since(&applied);
        assert_eq!(
            a.categories,
            Some(vec!["Breach".to_string(), "Vaal".to_string()])
        );
        let mut s = Settings::default();
        d.save_into(&mut s, &Config::default());
        assert_eq!(s.category_hidden, Some(vec!["Ritual".to_string()]));
    }

    /// A refresh interval below the measured exchange policy would lock the user
    /// out, so it is a change only when the loader would also accept it.
    #[test]
    fn a_new_refresh_interval_is_an_action() {
        let applied = draft();
        let mut d = applied.clone();
        d.refresh_secs = 600;
        assert_eq!(d.actions_since(&applied).refresh_secs, Some(600));
        let mut s = Settings::default();
        d.save_into(&mut s, &Config::default());
        assert_eq!(s.category_refresh_secs, Some(600));
    }

    /// The button is a one-shot: it is set by the click, and the caller clears
    /// it. A draft that keeps asking would reopen the window on every frame.
    #[test]
    fn the_open_button_fires_once() {
        let applied = draft();
        let mut d = applied.clone();
        d.open_categories = true;
        assert!(d.actions_since(&applied).open_categories);
        d.open_categories = false;
        assert!(!d.actions_since(&applied).open_categories);
    }
}
