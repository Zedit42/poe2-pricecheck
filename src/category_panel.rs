//! The category window's state, apart from its drawing.
//!
//! One window, not one per category. Measured reasoning, not a preference: every
//! viewport is another native window that has to be painted when it changes, and
//! the whole point of this tool is that it does less than the one it replaces.
//! Five categories as five windows would mean five windows' worth of frames for
//! one number each.
//!
//! What keeps it cheap:
//!
//! - the thread that fetches prices only exists while the window is open and has
//!   a category chosen. Closed window, no thread, no requests;
//! - a fetch only happens on a category change, on an explicit refresh, or when
//!   the configured interval has run out — never on a timer that ticks while
//!   nothing is happening;
//! - a frame is asked for when the data changes or the user touches something,
//!   which is what the caller checks with [`Panel::take_redraw`].

use crate::category::{self, Group};
use crate::exchange::Quote;

/// How often a shown category is priced again, from `config.toml`.
pub const DEFAULT_REFRESH_SECS: u64 = 300;

/// An interval below this would spend the exchange budget: measured policy is
/// `5:15:60,10:90:300,30:300:1800`, so 30 requests per five minutes is all there
/// is. A user asking for a one-second refresh would be locked out in half a
/// minute.
pub const MIN_REFRESH_SECS: u64 = 30;

/// What the window is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Opened, nothing asked for yet.
    Idle,
    /// Requesting, with how many batches are done of how many in total.
    Working { done: usize, total: usize },
    /// Priced, at this Unix second.
    Ready { at: i64 },
    /// The endpoint refused. Kept as text so the window can say what happened.
    Failed(String),
}

impl Status {
    pub fn label(&self) -> String {
        match self {
            Status::Idle => "not priced yet".to_string(),
            Status::Working { done, total } => {
                if *total <= 1 {
                    "pricing...".to_string()
                } else {
                    // A large group takes 22 requests; without this the window
                    // looks frozen for a minute on end.
                    format!("pricing... {done} of {total}")
                }
            }
            Status::Ready { .. } => "priced".to_string(),
            Status::Failed(e) => format!("failed: {e}"),
        }
    }
}

/// The window.
#[derive(Debug, Clone)]
pub struct Panel {
    pub open: bool,
    /// The groups the user can pick from, from `static.json`.
    pub groups: Vec<Group>,
    /// Which group is shown. `None` before anything is chosen.
    pub chosen: Option<String>,
    /// Prices for the chosen group.
    pub quotes: Vec<Quote>,
    pub status: Status,
    /// When the current data was fetched, in Unix seconds. `None` means "never".
    pub fetched_at: Option<i64>,
    /// Where the window was last dragged to.
    pub at: Option<(f32, f32)>,
    /// Seconds between refreshes.
    pub refresh_secs: u64,
    /// Which batches of the current group have been answered, so a refresh can
    /// carry on where a previous one stopped instead of starting over (Runes is
    /// 22 requests).
    pub plan: Vec<Vec<String>>,
    /// How many batches of `plan` are done.
    pub done: usize,
    /// Group ids the settings window hid. Empty means "show everything", which
    /// is what a first launch does.
    pub hidden: Vec<String>,
    /// Set when the caller should draw a frame: data arrived, or the user did
    /// something. Reading it clears it.
    redraw: bool,
    /// Frames drawn between the start and the end of the last drag, and how
    /// many times the position was written down for it.
    ///
    /// Kept because the window used to shake while being dragged and the cause
    /// was a position write per frame. A number that is not 1 is the bug.
    pub drag_frames: u32,
    /// Position writes made during the last drag.
    pub drag_writes: u32,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            open: false,
            groups: Vec::new(),
            chosen: None,
            quotes: Vec::new(),
            status: Status::Idle,
            fetched_at: None,
            at: None,
            refresh_secs: DEFAULT_REFRESH_SECS,
            plan: Vec::new(),
            done: 0,
            hidden: Vec::new(),
            redraw: false,
            drag_frames: 0,
            drag_writes: 0,
        }
    }
}

/// What a frame of dragging the window asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drag {
    /// Not dragging.
    None,
    /// Ask the window manager to move the window. Never a position of our own.
    Move,
    /// The drag ended: the position is final and worth writing down.
    Finish,
}

impl Panel {
    /// Fills in the groups from a cached `static.json`, once they are available.
    ///
    /// Called on every frame that has the window open: the download may finish
    /// after the window opens, and a window that stayed empty for ever would
    /// look broken.
    pub fn set_groups(&mut self, groups: Vec<Group>) {
        if groups == self.groups {
            return;
        }
        self.groups = groups;
        self.redraw = true;
        // A chosen group that no longer exists (a new league, a changed static
        // file) would leave the window showing prices for something it can no
        // longer name.
        if let Some(c) = &self.chosen {
            if !self.groups.iter().any(|g| &g.id == c) {
                self.chosen = None;
                self.quotes.clear();
                self.status = Status::Idle;
                self.fetched_at = None;
                self.plan.clear();
                self.done = 0;
            }
        }
    }

    /// The groups the window offers, in the file's order.
    /// Hides groups the settings window unticked.
    ///
    /// The groups themselves are kept: `static.json` is read once, and hiding a
    /// category has to be reversible without re-reading the file. What changes
    /// is which ones [`selectable`] offers.
    pub fn set_hidden(&mut self, hidden: &[String]) {
        if self.hidden == hidden {
            return;
        }
        self.hidden = hidden.to_vec();
        self.redraw = true;
        // A hidden group that is still chosen would keep fetching prices for a
        // window the user cannot reach. Moved to the first visible group.
        if let Some(c) = &self.chosen {
            if self.hidden.iter().any(|h| h == c) {
                let next = self.selectable().first().map(|g| g.id.clone());
                match next {
                    Some(id) => self.choose(&id),
                    None => {
                        self.chosen = None;
                        self.quotes.clear();
                        self.status = Status::Idle;
                        self.plan.clear();
                        self.done = 0;
                    }
                }
            }
        }
    }

    /// The groups the picker offers, in `static.json` order. Hiding a group
    /// removes it from here, not from `groups`.
    pub fn selectable(&self) -> Vec<&Group> {
        self.groups
            .iter()
            .filter(|g| !self.hidden.iter().any(|h| h == &g.id))
            .collect()
    }

    pub fn selected(&self) -> Option<&Group> {
        let c = self.chosen.as_ref()?;
        self.groups.iter().find(|g| &g.id == c)
    }

    /// Whether a group is offered. Used by the drawing, which must not offer a
    /// category the user hid.
    pub fn is_visible(&self, id: &str) -> bool {
        self.groups.iter().any(|g| g.id == id) && !self.hidden.iter().any(|h| h == id)
    }

    /// Picks a category. Starting over is deliberate: prices for the previous
    /// group would otherwise sit under the new heading.
    pub fn choose(&mut self, id: &str) {
        if self.chosen.as_deref() == Some(id) {
            return;
        }
        self.chosen = Some(id.to_string());
        self.quotes.clear();
        // Only while open: `close` empties the plan precisely so that a closed
        // window cannot have work waiting for it, and choosing a category from
        // somewhere else must not undo that.
        self.plan = if self.open {
            self.selected()
                .map(|g| category::batches(&g.tags))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.done = 0;
        self.status = Status::Idle;
        self.fetched_at = None;
        self.redraw = true;
    }

    pub fn open(&mut self) {
        self.open = true;
        self.redraw = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        // Nothing is fetched while closed, so nothing may be left running.
        self.plan.clear();
        self.done = 0;
        self.status = Status::Idle;
    }

    /// Whether the window needs a fetch now.
    ///
    /// The three ways a fetch starts: nothing priced yet, the user asked, or the
    /// interval has run out. A closed window or an empty category never starts
    /// one.
    pub fn wants_fetch(&self, now: i64) -> bool {
        if !self.open || self.chosen.is_none() || self.plan.is_empty() {
            return false;
        }
        // Already working: the worker owns the next step.
        if matches!(self.status, Status::Working { .. }) {
            return false;
        }
        match self.fetched_at {
            None => true,
            Some(at) => now.saturating_sub(at) as u64 >= self.refresh_secs,
        }
    }

    /// The batch to send next, and how many are done.
    pub fn next_batch(&self) -> Option<(usize, &Vec<String>)> {
        self.plan.get(self.done).map(|b| (self.done, b))
    }

    /// Records one batch's answer. Duplicate tags across batches are collapsed:
    /// a group can list the same tag under two headings, and two rows for one
    /// item would be a lie about how many things are priced.
    pub fn batch_done(&mut self, done_index: usize, mut got: Vec<Quote>, now: i64) {
        for q in got.drain(..) {
            self.quotes.retain(|old| old.tag != q.tag);
            self.quotes.push(q);
        }
        self.done = done_index + 1;
        self.redraw = true;
        if self.done >= self.plan.len() {
            self.quotes.sort_by(|a, b| a.tag.cmp(&b.tag));
            self.status = Status::Ready { at: now };
            self.fetched_at = Some(now);
            self.done = self.plan.len();
        } else {
            self.status = Status::Working {
                done: self.done,
                total: self.plan.len(),
            };
        }
    }

    /// Records a failure. The batch is not counted as done, so a later attempt
    /// starts from where this one stopped rather than from the beginning.
    pub fn failed(&mut self, why: String) {
        self.status = Status::Failed(why);
        // Not `fetched_at = now`: a failure is not a price. Leaving it unset
        // means the next interval check retries instead of showing an error for
        // five minutes.
        self.redraw = true;
    }

    /// Marks the start of a fetch, so `wants_fetch` stops asking for one.
    pub fn begin(&mut self) {
        if self.plan.is_empty() {
            self.plan = self
                .selected()
                .map(|g| category::batches(&g.tags))
                .unwrap_or_default();
        }
        self.status = Status::Working {
            done: self.done,
            total: self.plan.len(),
        };
        self.redraw = true;
    }

    /// Asks for one fetch from the top: the explicit Refresh button.
    pub fn restart(&mut self) {
        self.done = 0;
        self.quotes.clear();
        self.fetched_at = None;
        self.plan = self
            .selected()
            .map(|g| category::batches(&g.tags))
            .unwrap_or_default();
        self.status = Status::Idle;
        self.redraw = true;
    }

    /// Whether a frame should be drawn because something changed.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// Counts a frame painted while the window is being dragged.
    pub fn note_drag_frame(&mut self) {
        self.drag_frames = self.drag_frames.saturating_add(1);
    }

    /// Counts one write of the window's position.
    pub fn note_drag_write(&mut self) {
        self.drag_writes = self.drag_writes.saturating_add(1);
    }

    /// The line written when a drag ends, so the count can be compared with the
    /// frames the loop actually drew.
    pub fn drag_report(&self) -> String {
        format!(
            "category window dragged: {} frame(s), {} position write(s), at {:?}",
            self.drag_frames, self.drag_writes, self.at
        )
    }

    pub fn request_redraw(&mut self) {
        self.redraw = true;
    }

    /// What one frame of the drag strip should do.
    ///
    /// Split out from the drawing because the bug it fixes was invisible there:
    /// the window followed `outer_rect.min + drag_delta`, and `drag_delta` is
    /// the travel since the drag *started*, so every frame added the whole
    /// distance again and the window overshot and snapped back. The rule that
    /// replaces it is one line ("the window manager moves it"), and this is
    /// where it can be tested without a mouse.
    pub fn drag_step(&mut self, dragged: bool, stopped: bool, outer: Option<(f32, f32)>) -> Drag {
        if dragged {
            self.note_drag_frame();
            return Drag::Move;
        }
        if stopped {
            if let Some(p) = outer {
                self.at = Some(p);
                self.note_drag_write();
            }
            self.redraw = true;
            return Drag::Finish;
        }
        Drag::None
    }
}

/// The exchange URL for a league.
pub fn url(league: &str) -> String {
    format!(
        "https://www.pathofexile.com/api/trade2/exchange/poe2/{}",
        crate::config::urlencode(league)
    )
}

/// The currencies a category price is asked in, in order of preference.
///
/// Measured 2026-12-06: `have` accepts several tags at once and the answer then
/// mixes them per offer, so asking for both gives an item a price even when
/// nobody is selling it for the first. Exalted first because it is the common
/// one for the items a mechanic drops.
pub fn reference_currencies() -> Vec<String> {
    vec!["exalted".to_string(), "divine".to_string()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, n: usize) -> Group {
        Group {
            id: id.to_string(),
            label: id.to_string(),
            tags: (0..n).map(|i| format!("{id}-{i}")).collect(),
        }
    }

    fn quote(tag: &str, amount: f64) -> Quote {
        Quote {
            tag: tag.to_string(),
            amount,
            currency: "exalted".to_string(),
            offers: 1,
            newest: None,
            age: "age unknown".to_string(),
        }
    }

    fn panel() -> Panel {
        let mut p = Panel::default();
        p.set_groups(vec![group("Breach", 33), group("Ritual", 76)]);
        p.open();
        p
    }

    #[test]
    fn a_closed_window_never_asks_for_a_fetch() {
        let mut p = panel();
        p.close();
        p.choose("Breach");
        assert!(!p.wants_fetch(0));
        // And it has no plan left, so a stray call cannot send anything.
        assert!(p.plan.is_empty());
    }

    #[test]
    fn a_category_with_no_choice_is_not_fetched() {
        let p = panel();
        assert!(!p.wants_fetch(0));
    }

    #[test]
    fn choosing_a_category_starts_a_fetch_of_every_batch() {
        let mut p = panel();
        p.choose("Breach");
        assert!(p.wants_fetch(0));
        // 33 tags, ten per request.
        assert_eq!(p.plan.len(), 4);
        p.begin();
        // Once it is running the worker owns it, so nothing asks again.
        assert!(!p.wants_fetch(0));
    }

    #[test]
    fn the_interval_decides_the_next_fetch() {
        let mut p = panel();
        p.choose("Breach");
        p.begin();
        // One fetch round: every batch is stamped with the same time, which is
        // what the worker does.
        let total = p.plan.len();
        for i in 0..total {
            p.batch_done(i, Vec::new(), 1000);
        }
        assert!(matches!(p.status, Status::Ready { .. }));
        assert!(!p.wants_fetch(1000 + 299));
        assert!(p.wants_fetch(1000 + 300));
    }

    #[test]
    fn a_failure_is_not_a_price_and_is_retried() {
        let mut p = panel();
        p.choose("Breach");
        p.begin();
        p.failed("HTTP 429".into());
        assert!(p.fetched_at.is_none());
        assert!(p.wants_fetch(0));
    }

    #[test]
    fn a_duplicate_tag_is_counted_once() {
        let mut p = panel();
        p.choose("Breach");
        p.begin();
        p.batch_done(0, vec![quote("a", 1.0), quote("a", 2.0)], 10);
        assert_eq!(p.quotes.len(), 1);
        // The later answer wins: it is the more recent price.
        assert_eq!(p.quotes[0].amount, 2.0);
    }

    #[test]
    fn a_big_group_counts_its_way_up() {
        let mut p = panel();
        p.choose("Ritual");
        p.begin();
        assert_eq!(p.status, Status::Working { done: 0, total: 8 });
        p.batch_done(0, vec![quote("x", 1.0)], 5);
        assert_eq!(p.status.label(), "pricing... 1 of 8");
    }

    #[test]
    fn choosing_another_category_clears_the_old_prices() {
        let mut p = panel();
        p.choose("Breach");
        p.begin();
        p.batch_done(0, vec![quote("a", 1.0)], 10);
        p.choose("Ritual");
        assert!(p.quotes.is_empty());
        assert_eq!(p.status, Status::Idle);
        assert!(p.fetched_at.is_none());
    }

    #[test]
    fn a_group_that_disappeared_is_dropped() {
        let mut p = panel();
        p.choose("Breach");
        p.set_groups(vec![group("Ritual", 10)]);
        assert!(p.chosen.is_none());
        assert!(p.quotes.is_empty());
    }

    /// The window shook while being dragged: the position followed
    /// `outer_rect.min + drag_delta`, and `drag_delta` is the whole travel since
    /// the drag started, so each frame added it all over again. The rule now is
    /// that a drag asks the window manager to move the window and this code
    /// never computes a position of its own.
    #[test]
    fn a_drag_asks_the_window_manager_and_never_computes_a_position() {
        let mut p = Panel {
            at: Some((100.0, 100.0)),
            ..Panel::default()
        };
        // Every frame of a nine-frame drag reports the same rect, because the
        // window manager has not moved it yet in this test.
        for _ in 0..9 {
            assert_eq!(p.drag_step(true, false, Some((100.0, 100.0))), Drag::Move);
        }
        assert_eq!(p.at, Some((100.0, 100.0)), "the drag must not set `at`");
        assert_eq!(p.drag_frames, 9);
        assert_eq!(p.drag_writes, 0, "nothing is written while dragging");

        // The end of the drag reads where the window actually is, once.
        assert_eq!(p.drag_step(false, true, Some((140.0, 132.0))), Drag::Finish);
        assert_eq!(p.at, Some((140.0, 132.0)));
        assert_eq!(p.drag_writes, 1, "one write per drag, not one per frame");
    }

    #[test]
    fn a_finished_drag_asks_for_one_last_frame() {
        let mut p = Panel::default();
        let _ = p.take_redraw();
        p.drag_step(false, true, Some((10.0, 20.0)));
        assert!(p.take_redraw(), "the new position has to be drawn");
        assert!(!p.take_redraw());
    }

    #[test]
    fn a_drag_with_no_window_rect_still_ends() {
        // A drag that ends on a frame where egui has no `outer_rect` must not
        // leave the state half-way: the drag is over either way.
        let mut p = Panel {
            at: Some((5.0, 5.0)),
            ..Panel::default()
        };
        assert_eq!(p.drag_step(false, true, None), Drag::Finish);
        assert_eq!(p.at, Some((5.0, 5.0)), "the old position is kept");
        assert_eq!(p.drag_writes, 0);
    }

    #[test]
    fn a_still_window_asks_for_nothing() {
        let mut p = Panel::default();
        assert_eq!(p.drag_step(false, false, Some((1.0, 1.0))), Drag::None);
        assert_eq!(p.drag_frames, 0);
        assert_eq!(p.drag_writes, 0);
    }

    #[test]
    fn a_redraw_is_asked_for_once() {
        let mut p = panel();
        p.choose("Breach");
        assert!(p.take_redraw());
        assert!(!p.take_redraw(), "the request must not repeat");
    }

    #[test]
    fn the_url_encodes_the_league() {
        assert_eq!(
            url("HC Forbidden Rites"),
            "https://www.pathofexile.com/api/trade2/exchange/poe2/HC%20Forbidden%20Rites"
        );
    }
}

#[cfg(test)]
mod hidden_tests {
    use super::*;

    fn group(id: &str) -> Group {
        Group {
            id: id.into(),
            label: id.into(),
            tags: vec![format!("{id}-tag")],
        }
    }

    fn panel() -> Panel {
        let mut p = Panel {
            open: true,
            ..Default::default()
        };
        p.set_groups(vec![group("Breach"), group("Ritual"), group("Vaal")]);
        p
    }

    #[test]
    fn nothing_is_hidden_by_default() {
        let p = panel();
        assert_eq!(p.selectable().len(), 3);
        assert!(p.is_visible("Ritual"));
    }

    /// Hiding a group must hide it from the picker, not delete it: the file is
    /// read once and a tick has to be reversible.
    #[test]
    fn a_hidden_group_is_still_known() {
        let mut p = panel();
        p.set_hidden(&["Ritual".to_string()]);
        assert_eq!(p.selectable().len(), 2);
        assert!(!p.is_visible("Ritual"));
        assert_eq!(p.groups.len(), 3, "the group itself must stay");
        // Ticking it again brings it back with no file access.
        p.set_hidden(&[]);
        assert!(p.is_visible("Ritual"));
    }

    /// A hidden category that stayed chosen would keep fetching prices for a
    /// window nobody can reach. It moves to the first group still offered.
    #[test]
    fn hiding_the_chosen_group_moves_the_choice() {
        let mut p = panel();
        p.choose("Ritual");
        assert_eq!(p.chosen.as_deref(), Some("Ritual"));
        p.set_hidden(&["Ritual".to_string()]);
        assert_eq!(p.chosen.as_deref(), Some("Breach"));
    }

    /// Hiding every group leaves nothing chosen rather than a choice that is not
    /// on the list, and empties the plan so no request is made.
    #[test]
    fn hiding_everything_clears_the_choice_and_the_plan() {
        let mut p = panel();
        p.choose("Breach");
        assert!(!p.plan.is_empty());
        p.set_hidden(&[
            "Breach".to_string(),
            "Ritual".to_string(),
            "Vaal".to_string(),
        ]);
        assert!(p.chosen.is_none());
        assert!(p.plan.is_empty());
        assert!(p.selectable().is_empty());
    }

    /// The hidden list comes from the settings file and is compared on every
    /// frame. Re-setting the same list must not ask for a frame: that would
    /// repaint the window continuously at sixty hertz for nothing.
    #[test]
    fn setting_the_same_list_twice_asks_for_no_frame() {
        let mut p = panel();
        p.set_hidden(&["Vaal".to_string()]);
        let _ = p.take_redraw();
        p.set_hidden(&["Vaal".to_string()]);
        assert!(!p.take_redraw(), "an unchanged list must not redraw");
    }
}
