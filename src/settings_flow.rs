//! The settings window's sequence of decisions, gathered where it can be tested.
//!
//! `settings_panel.rs` owns what a draft *means* — how a value is read, what a
//! valid key is, what counts as a change. This owns the *order*: a draft starts
//! from what is in effect, every change is applied as it happens (the opacity
//! is the live preview the user asked for), a change that fails is offered
//! again on the next frame instead of being remembered as done, and the file is
//! written only when the window is closed.
//!
//! The split matters because the failure it prevents is invisible on screen: a
//! hotkey that could not be registered must not be recorded as applied, or the
//! box keeps showing a key that does nothing and the error is gone for good.

use crate::config::Config;
use crate::settings::Settings;
use crate::settings_panel::{Actions, Draft};

pub struct Flow {
    /// What the controls hold now.
    pub draft: Draft,
    /// What the application is actually using. Compared with the draft on
    /// every frame; only the difference becomes an action.
    pub applied: Draft,
    /// Shown under the hotkey box when a registration failed. Cleared as soon
    /// as one succeeds: a stale error next to a working key is worse than no
    /// message at all.
    pub hotkey_note: String,
}

impl Flow {
    /// Fills the category list once `static.json` has been read. Same rule as
    /// the league list: only an empty list is filled, so a tick the user just
    /// made is never undone by a late answer.
    pub fn refresh_categories(&mut self, groups: &[crate::category::Group], hidden: &[String]) {
        self.draft.refresh_categories(groups, hidden);
    }

    /// The category window button was handled. Cleared here rather than in the
    /// window so the click cannot repeat on the next frame.
    pub fn take_open_categories(&mut self) -> bool {
        let was = self.draft.open_categories;
        self.draft.open_categories = false;
        was
    }

    pub fn begin(cfg: &Config, settings: &Settings, leagues: &[String]) -> Flow {
        let d = Draft::from(cfg, settings, leagues);
        Flow {
            draft: d.clone(),
            applied: d,
            hotkey_note: String::new(),
        }
    }

    /// The league list arrives on a thread of its own, possibly after the
    /// window was opened. Only the list is touched: filling it in must not
    /// undo a league the user has already picked.
    pub fn refresh_leagues(&mut self, leagues: &[String]) {
        if self.draft.leagues.is_empty() && !leagues.is_empty() {
            self.draft.leagues = leagues.to_vec();
        }
    }

    /// What differs from what is in effect, for this frame.
    pub fn take_actions(&self) -> Actions {
        self.draft.actions_since(&self.applied)
    }

    /// The platform took the new opacity. Recorded as applied, so the same
    /// value is not sent again on the next frame.
    pub fn mark_opacity(&mut self, opacity: u8) {
        self.applied.opacity = opacity;
    }

    /// The hotkey bound. Both the key and its modifiers are recorded, because
    /// the draft considers the pair.
    pub fn mark_hotkey(&mut self, key: &str, modifiers: &[String]) {
        self.applied.hotkey = key.to_string();
        self.applied.modifiers = modifiers.to_vec();
        self.hotkey_note.clear();
    }

    /// The hotkey did not bind. The draft keeps the typed value and the applied
    /// state keeps the old one, which is what makes the same request come back
    /// on the next frame instead of being lost.
    pub fn mark_hotkey_failed(&mut self, why: String) {
        self.hotkey_note = why;
    }

    pub fn mark_league(&mut self, league: &str) {
        self.applied.league = league.to_string();
    }

    /// The category selection was recorded. Without this the same list would be
    /// sent on every frame, and the picker would rebuild itself continuously.
    pub fn mark_categories(&mut self) {
        self.applied.categories = self.draft.categories.clone();
    }

    pub fn mark_refresh(&mut self, secs: u64) {
        self.applied.refresh_secs = secs;
    }

    /// Writes the choices into the settings file. Only values that differ from
    /// `config.toml` are stored; `save_into` makes that decision.
    pub fn finish(&self, settings: &mut Settings, cfg: &Config) {
        self.draft.save_into(settings, cfg);
    }
}

/// The choices written into the live configuration and the settings file, and
/// the lines the log needs.
///
/// Separate from the window so the mapping is tested: the platform side of a
/// change (a translucent window, a re-registered key) cannot be exercised off
/// Windows, but which field changes, and what the log says about it, can.
pub fn record(actions: &Actions, cfg: &mut Config, settings: &mut Settings) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(percent) = actions.opacity {
        cfg.overlay_opacity = percent;
        settings.opacity = Some(percent);
        lines.push(format!("settings: opacity {percent}%"));
    }
    if let Some((key, modifiers)) = &actions.hotkey {
        let label = if modifiers.is_empty() {
            key.clone()
        } else {
            format!("{}+{}", modifiers.join("+"), key)
        };
        cfg.hotkey = key.clone();
        cfg.hotkey_modifiers = modifiers.clone();
        settings.hotkey = Some(key.clone());
        settings.hotkey_modifiers = Some(modifiers.clone());
        lines.push(format!("settings: hotkey now {label}"));
    }
    if let Some(league) = &actions.league {
        cfg.league = league.clone();
        settings.league = Some(league.clone());
        lines.push(format!("settings: league now {league}"));
    }
    if let Some(secs) = actions.refresh_secs {
        cfg.category_refresh_secs = secs;
        settings.category_refresh_secs = Some(secs);
        lines.push(format!("settings: category refresh every {secs} s"));
    }
    lines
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

    #[test]
    fn a_fresh_window_asks_for_nothing() {
        let f = Flow::begin(&cfg(), &Settings::default(), &leagues());
        assert_eq!(f.take_actions(), Actions::default());
        assert!(f.hotkey_note.is_empty());
    }

    /// The opacity is the live preview: it must be an action while the slider
    /// moves, and must not be sent a second time once it has been applied.
    #[test]
    fn an_applied_opacity_is_not_asked_for_twice() {
        let mut f = Flow::begin(&cfg(), &Settings::default(), &leagues());
        f.draft.opacity = 55;
        assert_eq!(f.take_actions().opacity, Some(55));
        f.mark_opacity(55);
        assert_eq!(f.take_actions().opacity, None);
    }

    /// This is the bug the split exists for. A key that fails to register must
    /// come back on the next frame, with the reason still beside it — otherwise
    /// the box shows a key that is not bound and the error has been swallowed.
    #[test]
    fn a_failed_hotkey_is_offered_again() {
        let mut f = Flow::begin(&cfg(), &Settings::default(), &leagues());
        f.draft.hotkey = "F7".into();
        assert!(f.take_actions().hotkey.is_some());
        f.mark_hotkey_failed("already in use".into());
        assert_eq!(f.hotkey_note, "already in use");
        assert!(
            f.take_actions().hotkey.is_some(),
            "the request must survive a failure, or the user is left holding a dead key"
        );
        // And once it works, the note goes away with it.
        f.mark_hotkey("F7", &[]);
        assert!(f.hotkey_note.is_empty());
        assert_eq!(f.take_actions().hotkey, None);
    }

    /// Only the key is recorded as applied, not the whole draft: a league
    /// change made in the same frame must still be pending afterwards.
    #[test]
    fn applying_one_field_leaves_the_others_pending() {
        let mut f = Flow::begin(&cfg(), &Settings::default(), &leagues());
        f.draft.hotkey = "F7".into();
        f.draft.league = "Runes of Aldur".into();
        f.mark_hotkey("F7", &[]);
        let a = f.take_actions();
        assert_eq!(a.hotkey, None);
        assert_eq!(a.league, Some("Runes of Aldur".to_string()));
    }

    /// A league the user picked before the list arrived must not be replaced by
    /// the default when the list finally lands.
    #[test]
    fn a_late_league_list_does_not_replace_a_choice() {
        let mut f = Flow::begin(&cfg(), &Settings::default(), &[]);
        f.draft.league = "Hardcore".into();
        f.refresh_leagues(&leagues());
        assert_eq!(f.draft.league, "Hardcore");
        assert_eq!(f.draft.leagues.len(), 3);
    }

    #[test]
    fn the_written_file_holds_what_was_chosen() {
        let c = cfg();
        let mut f = Flow::begin(&c, &Settings::default(), &leagues());
        f.draft.opacity = 65;
        f.draft.hotkey = "F6".into();
        f.draft.league = "Runes of Aldur".into();
        let mut s = Settings::default();
        f.finish(&mut s, &c);
        assert_eq!(s.opacity, Some(65));
        assert_eq!(s.hotkey, Some("F6".to_string()));
        assert_eq!(s.league, Some("Runes of Aldur".to_string()));
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    /// The league the window picked has to reach the URL the search uses: the
    /// panel would otherwise keep searching the old league and simply look
    /// empty, which is the worst way to fail.
    #[test]
    fn a_new_league_reaches_the_search_path() {
        let mut cfg = Config::default();
        let mut s = Settings::default();
        let actions = Actions {
            league: Some("Runes of Aldur".into()),
            ..Actions::default()
        };
        let lines = record(&actions, &mut cfg, &mut s);
        assert_eq!(cfg.league, "Runes of Aldur");
        assert_eq!(s.league, Some("Runes of Aldur".to_string()));
        // The URL is no longer built here. What has to hold is that the choice
        // reaches the one function that decides the league, list or no list.
        assert_eq!(
            crate::leagues::pick(s.league.as_deref(), &[], &cfg.league),
            "Runes of Aldur"
        );
        assert_eq!(
            lines,
            vec!["settings: league now Runes of Aldur".to_string()]
        );
    }

    #[test]
    fn the_opacity_and_the_key_land_in_both_places() {
        let mut cfg = Config::default();
        let mut s = Settings::default();
        let actions = Actions {
            opacity: Some(64),
            hotkey: Some(("F7".into(), vec!["ctrl".into()])),
            league: None,
            ..Default::default()
        };
        record(&actions, &mut cfg, &mut s);
        assert_eq!(cfg.overlay_opacity, 64);
        assert_eq!(cfg.hotkey_label(), "ctrl+F7");
        assert_eq!(s.opacity, Some(64));
        assert_eq!(s.hotkey, Some("F7".to_string()));
        // And it survives a round trip through the file.
        assert_eq!(Settings::parse(&s.to_toml()), s);
    }

    /// Opened and closed without touching anything: the file must not be
    /// pinned to defaults, or editing `config.toml` later would do nothing.
    #[test]
    fn closing_an_untouched_window_pins_nothing() {
        let c = cfg();
        let f = Flow::begin(&c, &Settings::default(), &leagues());
        let mut s = Settings::default();
        f.finish(&mut s, &c);
        assert_eq!(s.opacity, None);
        assert_eq!(s.hotkey, None);
        assert_eq!(s.league, None);
    }
}
