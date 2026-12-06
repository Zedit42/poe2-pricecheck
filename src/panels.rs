//! The two panels that are not the price check: the first-run tip and a
//! failure.
//!
//! There is no main window. The application is a tray icon plus whatever panel
//! the user asked for, so both of these are viewports that appear on their own
//! and vanish again. Keeping the decision of *when* they appear here, apart
//! from the drawing, is what makes them testable: "no window survives a
//! download" is a rule about state, not about pixels.

use crate::app::Stage;

/// Which of the two panels should be on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panels {
    pub tip: bool,
    pub problem: bool,
}

impl Panels {
    /// `show_tip` comes from the settings file: the tip is shown once and the
    /// user can turn it off for good.
    pub fn new(show_tip: bool) -> Panels {
        Panels {
            tip: show_tip,
            problem: false,
        }
    }

    pub fn any_open(&self) -> bool {
        self.tip || self.problem
    }

    /// Follows the launch sequence.
    ///
    /// A failure replaces the tip: one panel at a time, and the failure is the
    /// one that has to be read. A retry clears the failure, and the tip does
    /// not come back with it: it was already seen.
    pub fn on_stage(&mut self, stage: &Stage) {
        match stage {
            Stage::Failed(_) => {
                self.problem = true;
                self.tip = false;
            }
            Stage::Starting => {
                self.problem = false;
            }
            Stage::Downloading { .. } | Stage::Ready => {}
        }
    }

    /// The user pressed the hotkey, so any panel on screen is in the way.
    pub fn dismiss_all(&mut self) {
        self.tip = false;
        self.problem = false;
    }

    /// The user closed the tip. Returns whether the choice should be saved.
    pub fn dismiss_tip(&mut self, dont_show_again: bool) -> bool {
        self.tip = false;
        dont_show_again
    }

    pub fn dismiss_problem(&mut self) {
        self.problem = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Problem;

    #[test]
    fn nothing_is_open_when_the_tip_is_switched_off() {
        let p = Panels::new(false);
        assert!(!p.any_open());
    }

    #[test]
    fn the_tip_stays_through_the_download() {
        let mut p = Panels::new(true);
        p.on_stage(&Stage::Downloading { done: 0, of: 3 });
        assert!(p.tip, "a first launch must not lose the instructions");
        p.on_stage(&Stage::Ready);
        assert!(
            p.tip,
            "the tip leaves when the user says so, not when the data lands"
        );
    }

    #[test]
    fn a_failure_replaces_the_tip_and_a_retry_does_not_bring_it_back() {
        let mut p = Panels::new(true);
        p.on_stage(&Stage::Failed(Problem::NoNetwork));
        assert!(p.problem);
        assert!(
            !p.tip,
            "one panel at a time, and the failure is the one to read"
        );

        p.on_stage(&Stage::Starting);
        assert!(!p.problem);
        assert!(!p.tip, "the tip was already shown; it does not come back");
    }

    #[test]
    fn the_hotkey_clears_whatever_was_open() {
        let mut p = Panels::new(true);
        p.on_stage(&Stage::Failed(Problem::NoNetwork));
        p.dismiss_all();
        assert!(!p.any_open());
    }

    /// The panel has to close when the user asks. `draw_tip` only reports the
    /// dismissal and leaves `tip` set, so without `dismiss_tip` the panel was
    /// drawn again on the very next frame: "Got it" did nothing.
    #[test]
    fn closing_the_tip_closes_it() {
        let mut p = Panels::new(true);
        assert!(p.tip);
        assert!(!p.dismiss_tip(false), "no tick: nothing is remembered");
        assert!(!p.tip, "the panel must not be drawn again");
        assert!(!p.any_open());

        let mut p = Panels::new(true);
        assert!(p.dismiss_tip(true), "tick: the answer is remembered");
        assert!(!p.tip);
    }

    #[test]
    fn closing_the_tip_reports_the_saved_preference() {
        let mut p = Panels::new(true);
        assert!(!p.dismiss_tip(false));
        assert!(!p.tip);

        let mut p = Panels::new(true);
        assert!(p.dismiss_tip(true), "ticked: the choice is remembered");
    }
}
