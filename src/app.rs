//! The application state machine, kept apart from the window.
//!
//! Everything the window shows is derived from `App`. That keeps the launch
//! sequence testable without a display server, and it means the window is a
//! renderer rather than a place where decisions are made.
//!
//! Launch sequence:
//!   1. single instance guard
//!   2. configuration file (created on first launch, no questions asked)
//!   3. data files: present and fresh -> Ready, otherwise Downloading
//!   4. hotkey registration
//!
//! A failure at any step sets `Stage::Failed`, and the window shows the
//! sentence for that problem while the log gets the technical detail.

use crate::config::Config;
use crate::diag::Problem;
use crate::tray::State as TrayState;
use std::time::Instant;

/// Name of the three data files, in the order they are fetched.
pub const DATA_FILES: [&str; 3] = ["stats", "items", "static"];

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    /// First window, before the guard and the data check have run.
    Starting,
    Downloading {
        done: usize,
        of: usize,
    },
    Ready,
    Failed(Problem),
}

/// First-run help. Shown once unless the user ticks the box.
#[derive(Debug, Clone, PartialEq)]
pub struct Tip {
    pub visible: bool,
    pub dont_show_again: bool,
}

impl Tip {
    pub fn new(show: bool) -> Tip {
        Tip {
            visible: show,
            dont_show_again: false,
        }
    }

    /// Turns the tip off and reports whether the preference should be saved.
    pub fn dismiss(&mut self) -> bool {
        self.visible = false;
        self.dont_show_again
    }
}

pub struct App {
    pub stage: Stage,
    pub tip: Tip,
    pub hotkey_label: String,
    /// One line per capture. Read by the status screen, which is the only
    /// place a result is shown now that there is no main window. Kept short and
    /// newest first.
    pub recent: Vec<String>,
    pub started: Instant,
    pub capturing: bool,
}

/// How many capture results are kept on screen.
pub const RECENT_LIMIT: usize = 8;

impl App {
    pub fn new(cfg: &Config, tip_visible: bool) -> App {
        App {
            stage: Stage::Starting,
            tip: Tip::new(tip_visible),
            hotkey_label: cfg.hotkey_label(),
            recent: Vec::new(),
            started: Instant::now(),
            capturing: false,
        }
    }

    /// Tray icon colour for the current stage.
    pub fn tray_state(&self) -> TrayState {
        match self.stage {
            Stage::Starting | Stage::Downloading { .. } => TrayState::Loading,
            Stage::Ready => TrayState::Ready,
            Stage::Failed(_) => TrayState::Error,
        }
    }

    /// Which data files still have to be fetched: missing or stale.
    pub fn missing_data(&self, fresh: [bool; 3]) -> Vec<&'static str> {
        DATA_FILES
            .iter()
            .enumerate()
            .filter(|(i, _)| !fresh[*i])
            .map(|(_, n)| *n)
            .collect()
    }

    /// Advance after the freshness check.
    pub fn begin_data(&mut self, fresh: [bool; 3]) {
        let missing = self.missing_data(fresh);
        self.stage = if missing.is_empty() {
            Stage::Ready
        } else {
            Stage::Downloading {
                done: 0,
                of: missing.len(),
            }
        };
    }

    /// One data file finished.
    pub fn data_file_done(&mut self) {
        if let Stage::Downloading { done, of } = self.stage {
            let next = done + 1;
            self.stage = if next >= of {
                Stage::Ready
            } else {
                Stage::Downloading { done: next, of }
            };
        }
    }

    pub fn fail(&mut self, problem: Problem) {
        self.stage = Stage::Failed(problem);
    }

    pub fn retry(&mut self) {
        if matches!(self.stage, Stage::Failed(_)) {
            self.stage = Stage::Starting;
        }
    }

    /// A captured item, summarised on one line.
    pub fn push_capture(&mut self, line: String) {
        self.recent.insert(0, line);
        self.recent.truncate(RECENT_LIMIT);
    }

    /// Short text for the window title.
    pub fn status_line(&self) -> String {
        match &self.stage {
            Stage::Starting => "starting".into(),
            Stage::Downloading { done, of } => {
                format!("downloading game data ({done}/{of})")
            }
            Stage::Ready => format!(
                "ready - press {} with an item under the cursor",
                self.hotkey_label
            ),
            Stage::Failed(p) => p.message().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default()
    }

    #[test]
    fn everything_fresh_means_ready_without_downloading() {
        let mut a = App::new(&cfg(), false);
        a.begin_data([true, true, true]);
        assert_eq!(a.stage, Stage::Ready);
        assert_eq!(a.tray_state(), TrayState::Ready);
    }

    #[test]
    fn one_missing_file_downloads_exactly_one() {
        let mut a = App::new(&cfg(), false);
        a.begin_data([true, false, true]);
        assert_eq!(a.stage, Stage::Downloading { done: 0, of: 1 });
        a.data_file_done();
        assert_eq!(a.stage, Stage::Ready);
    }

    #[test]
    fn three_missing_files_count_up() {
        let mut a = App::new(&cfg(), false);
        a.begin_data([false, false, false]);
        assert_eq!(a.stage, Stage::Downloading { done: 0, of: 3 });
        a.data_file_done();
        assert_eq!(a.stage, Stage::Downloading { done: 1, of: 3 });
        a.data_file_done();
        a.data_file_done();
        assert_eq!(a.stage, Stage::Ready, "the count must stop at Ready");
    }

    #[test]
    fn failure_then_retry_returns_to_starting() {
        let mut a = App::new(&cfg(), false);
        a.fail(Problem::NoNetwork);
        assert_eq!(a.tray_state(), TrayState::Error);
        assert_eq!(a.status_line(), Problem::NoNetwork.message());
        a.retry();
        assert_eq!(a.stage, Stage::Starting);
    }

    #[test]
    fn retry_does_nothing_when_not_failed() {
        let mut a = App::new(&cfg(), false);
        a.begin_data([true, true, true]);
        a.retry();
        assert_eq!(a.stage, Stage::Ready);
    }

    #[test]
    fn recent_captures_are_newest_first_and_capped() {
        let mut a = App::new(&cfg(), false);
        for i in 0..RECENT_LIMIT + 5 {
            a.push_capture(format!("item {i}"));
        }
        assert_eq!(a.recent.len(), RECENT_LIMIT);
        assert!(a.recent[0].contains(&format!("item {}", RECENT_LIMIT + 4)));
    }

    #[test]
    fn dismiss_returns_the_preference() {
        let mut t = Tip::new(true);
        assert!(!t.dismiss(), "not ticked: preference is not saved");
        let mut t = Tip::new(true);
        t.dont_show_again = true;
        assert!(t.dismiss(), "ticked: preference must be saved");
        assert!(!t.visible);
    }
}
