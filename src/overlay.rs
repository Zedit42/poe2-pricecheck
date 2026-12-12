//! The price check panel: the thing the hotkey opens.
//!
//! State lives here and is testable without a screen; `overlay_ui.rs` draws it.
//! The split matters because the awkward parts are state, not pixels: when the
//! overlay closes, what counts as a click outside, when a search is worth
//! sending, and how the footer says how many lines matched.
//!
//! The overlay opens on the mods the parser already found. Nothing waits for
//! the network: the panel is drawn from the item, in the same frame the hotkey
//! is noticed. The result count arrives later and only fills one line.

use crate::app::Stage;
use crate::boxes::{Edit, Pair};
use crate::config::Config;
use crate::prices::{Client, Outcome};
use crate::query::{Selection, Spec};
use std::time::{Duration, Instant};

/// How the panel was closed. Logged, because "the panel closed" and "the user
/// pressed Escape" are different facts and the second one is the only evidence
/// that the escape key reaches the panel at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// The Close button inside the panel.
    Button,
    /// The Escape key.
    Escape,
    /// The hotkey was pressed while the panel was open (it toggles).
    Hotkey,
    /// The panel went away without a user action, e.g. a failed capture.
    Other,
}

impl CloseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            CloseReason::Button => "Close button",
            CloseReason::Escape => "Escape key",
            CloseReason::Hotkey => "hotkey",
            CloseReason::Other => "other",
        }
    }
}

/// Everything the panel shows.
pub struct Overlay {
    pub open: bool,
    pub selection: Option<Selection>,
    /// One text pair per row, in the same order as `selection.rows`.
    pub boxes: Vec<Pair>,
    /// One pair per pseudo row.
    pub pseudo_boxes: Vec<Pair>,
    pub result: Option<Outcome>,
    /// Set when the last ask could not be sent.
    pub ask_failed: bool,
    pub spec: Spec,
    pub hotkey_label: String,
    /// Milliseconds from the hotkey to this frame. Phase 5's number.
    pub open_ms: Option<u128>,
    /// Where the panel was asked to appear, in screen pixels.
    pub at: Option<(f32, f32)>,
    /// The panel's size in points, so the placement code can decide whether a
    /// position fits on a monitor.
    pub size: (f32, f32),
    /// Panel opacity as a percentage, from config. Applied to the window with
    /// `WS_EX_LAYERED`: an alpha in the painted fill would blend with black
    /// rather than with the game behind the panel.
    pub opacity: u8,
    /// Points per physical pixel, as egui reports it. Window positions from egui
    /// are in points; monitor work areas from Win32 are in physical pixels, so
    /// one of them has to be converted before they can be compared. Defaults to
    /// 1.0 until the first frame reports the real value.
    pub scale: f32,
    /// Where the panel actually is after the user dragged it, if it moved.
    /// Written back to `state.toml` when the panel closes.
    pub moved_to: Option<(f32, f32)>,
    /// The reason for the last close, for the log.
    pub last_close: Option<CloseReason>,
    /// Set when the last capture produced no item at all.
    pub capture_error: Option<String>,
    /// Filters changed since the last search. Nothing is sent while this is
    /// set: the panel waits for the Search button. Measured 2026-12-15 — the
    /// old model sent a search on every keystroke (debounced), which spent the
    /// trade budget faster than the user could read the answer.
    pending: bool,
    /// A search was sent and no answer has arrived yet. This is what the
    /// button says `Searching` for, and what stops a second click from
    /// sending a duplicate.
    pub searching: bool,
    /// Set by the Search button in the drawing code, taken by the frame loop.
    /// The button cannot send anything itself: the client lives in `Ui`, and a
    /// click that sent its own request would put the network back inside the
    /// drawing function.
    pub search_requested: bool,
    /// Set once the panel window has been pushed to the foreground. Reset on
    /// every open, because the window is a new one each time.
    pub front_done: bool,
    /// The height the last frame's content actually asked for, in points.
    ///
    /// Written by the drawing code and read by the layout test: a budget
    /// computed from guessed row heights passes while the real panel clips the
    /// tenth row, so the number has to come from egui's own layout.
    pub last_content_height: f32,
    /// Whether the last frame's scroll area had to scroll.
    pub last_needed_scroll: bool,
    opened_at: Option<Instant>,
}

impl Overlay {
    pub fn new(cfg: &Config) -> Overlay {
        Overlay {
            open: false,
            selection: None,
            boxes: Vec::new(),
            pseudo_boxes: Vec::new(),
            result: None,
            ask_failed: false,
            spec: cfg.query.clone(),
            hotkey_label: cfg.hotkey_label(),
            open_ms: None,
            at: None,
            size: (cfg.overlay_width as f32, cfg.overlay_height as f32),
            opacity: cfg.overlay_opacity,
            scale: 1.0,
            moved_to: None,
            last_close: None,
            capture_error: None,
            last_content_height: 0.0,
            last_needed_scroll: false,
            pending: false,
            searching: false,
            search_requested: false,
            front_done: false,
            opened_at: None,
        }
    }

    /// Opens the panel on a freshly captured item.
    ///
    /// `began` is when the hotkey fired, so the number reported is the whole
    /// path: key, clipboard round trip, parse, and first paint.
    pub fn open_with(&mut self, sel: Selection, at: Option<(f32, f32)>, began: Instant) {
        self.front_done = false;
        self.boxes = sel.rows.iter().map(Pair::from_row).collect();
        self.pseudo_boxes = sel
            .pseudo
            .iter()
            .map(|p| {
                let row = crate::query::Row {
                    stat_id: p.stat_id.clone(),
                    category: "pseudo".into(),
                    label: p.label.clone(),
                    source: crate::parser::ModSource::Explicit,
                    value: crate::query::FilterValue::new(0.0, false),
                    window: None,
                    n_values: 0,
                    value_index: 0,
                    min: p.min,
                    max: p.max,
                    include: p.include,
                    reduced_swap: false,
                };
                Pair::from_row(&row)
            })
            .collect();
        self.selection = Some(sel);
        self.result = None;
        self.capture_error = None;
        self.ask_failed = false;
        self.open = true;
        self.at = at;
        self.moved_to = None;
        self.last_close = None;
        self.opened_at = Some(began);
        self.open_ms = None;
        // Nothing is sent on open. The panel shows the item and its rows; the
        // user picks filters and presses Search. Measured 2026-12-15: asking
        // on open spent a search per capture, and every box the user then
        // touched spent another.
        self.pending = false;
        self.searching = false;
        self.search_requested = false;
    }

    /// Opens the panel with no item and a reason, which is what a failed
    /// capture shows.
    ///
    /// Measured 2026-12-13: the failure path set `capture_error` and `open` but
    /// never went through `open_with`, so the boxes, the selection and the
    /// latency of the *previous* item were still in place. The panel then drew
    /// the previous item's numbers under the failure message.
    pub fn open_failed(&mut self, why: String, at: Option<(f32, f32)>) {
        self.close_because(CloseReason::Other);
        self.capture_error = Some(why);
        self.open = true;
        self.at = at;
        self.opened_at = Some(Instant::now());
        self.pending = false;
        self.searching = false;
        self.search_requested = false;
    }

    /// Whether the panel knows when it opened, which is what makes its latency
    /// number a number instead of NaN.
    pub fn opened_at_set(&self) -> bool {
        self.opened_at.is_some()
    }

    /// Records the first frame after opening. Called once per open.
    pub fn note_first_frame(&mut self) {
        if self.open_ms.is_none() {
            if let Some(t) = self.opened_at {
                self.open_ms = Some(t.elapsed().as_millis());
            }
        }
    }

    pub fn close(&mut self) {
        self.close_because(CloseReason::Other);
    }

    /// Closes the panel and records why, so the log can name the path.
    pub fn close_because(&mut self, reason: CloseReason) {
        self.open = false;
        self.front_done = false;
        self.selection = None;
        self.boxes.clear();
        self.pseudo_boxes.clear();
        self.opened_at = None;
        // A press that arrived in the same frame the panel closed must not be
        // spent on the next open: the panel is gone, and a request nobody asked
        // for would cost a rate limit slot.
        self.search_requested = false;
        self.searching = false;
        self.last_close = Some(reason);
    }

    /// The position to remember: where the panel ended up, if the user moved it.
    ///
    /// Only a real drag counts. Without one this is `None` and the settings file
    /// keeps whatever it had, so a default position is never written down as if
    /// the user had chosen it.
    pub fn final_position(&self) -> Option<(f32, f32)> {
        self.moved_to
    }

    /// Writes the boxes into the selection. Any edit schedules a new count.
    pub fn apply_boxes(&mut self) {
        let Some(sel) = &mut self.selection else {
            return;
        };
        let mut changed = false;
        for (i, pair) in self.boxes.iter().enumerate() {
            if let Some(row) = sel.rows.get_mut(i) {
                let before = (row.min, row.max);
                if pair.apply(row) == Edit::Accepted && (row.min, row.max) != before {
                    changed = true;
                }
            }
        }
        for (i, pair) in self.pseudo_boxes.iter().enumerate() {
            if let Some(p) = sel.pseudo.get_mut(i) {
                if let (Some(Some(lo)), Some(Some(hi))) = (
                    crate::boxes::parse_opt(&pair.min),
                    crate::boxes::parse_opt(&pair.max),
                ) {
                    if p.min != Some(lo) || p.max != Some(hi) {
                        p.min = Some(lo);
                        p.max = Some(hi);
                        p.edited = true;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.pending = true;
        }
    }

    /// Opens the search up or closes it down. A change is what the count in the
    /// panel is measuring, so it asks for a new one like any other edit.
    pub fn set_scope(&mut self, scope: crate::query::Scope) {
        let Some(sel) = &mut self.selection else {
            return;
        };
        if sel.scope != scope {
            sel.scope = scope;
            self.pending = true;
        }
    }

    pub fn toggle_row(&mut self, i: usize, include: bool) {
        if let Some(sel) = &mut self.selection {
            if let Some(r) = sel.rows.get_mut(i) {
                r.include = include;
                self.pending = true;
            }
        }
    }

    pub fn toggle_pseudo(&mut self, i: usize, include: bool) {
        if let Some(sel) = &mut self.selection {
            if let Some(p) = sel.pseudo.get_mut(i) {
                p.include = include;
                self.pending = true;
            }
        }
    }

    /// Sets min to a ratio of the filtered value. Max is untouched, and the
    /// text boxes are refreshed so the change is visible in the same frame.
    pub fn apply_ratio(&mut self, i: usize, percent: u32) {
        let Some(sel) = &mut self.selection else {
            return;
        };
        sel.apply_ratio(i, percent);
        if let (Some(pair), Some(row)) = (self.boxes.get_mut(i), sel.rows.get(i)) {
            pair.refresh(row);
        }
        self.pending = true;
    }

    /// Every row back to its default band, every box back to its default text.
    pub fn reset(&mut self) {
        let Some(sel) = &mut self.selection else {
            return;
        };
        sel.reset();
        for (i, pair) in self.boxes.iter_mut().enumerate() {
            if let Some(row) = sel.rows.get(i) {
                pair.refresh(row);
            }
        }
        for (i, pair) in self.pseudo_boxes.iter_mut().enumerate() {
            if let Some(p) = sel.pseudo.get(i) {
                pair.min = crate::boxes::text_of(p.min, 0);
                pair.max = crate::boxes::text_of(p.max, 0);
            }
        }
        self.pending = true;
    }

    /// Whether the filters on screen differ from what was last sent. The panel
    /// draws this as `filters changed - press Search`.
    pub fn has_pending_edits(&self) -> bool {
        self.pending
    }

    /// Takes the button press and decides whether a request goes out.
    pub fn take_search_request(&mut self) -> bool {
        if !std::mem::take(&mut self.search_requested) {
            return false;
        }
        self.begin_search()
    }

    /// The Search button, or the panel opening with a request already in hand.
    ///
    /// Returns whether a request should be sent. A search that is already in
    /// flight is not sent twice: the button is disabled while `searching`.
    /// An empty scope is the one body the API refuses outright, so it clears
    /// the pending flag and sends nothing rather than spending a request to
    /// learn what is already known.
    pub fn begin_search(&mut self) -> bool {
        if self.searching {
            return false;
        }
        if self.pending && self.selection.as_ref().is_some_and(|s| s.scope.is_empty()) {
            self.pending = false;
            self.result = None;
            return false;
        }
        self.pending = false;
        self.searching = true;
        true
    }

    /// What the button says. One place, so the log, the button and the tests
    /// cannot disagree about the current state.
    pub fn search_label(&self, blocked_for: Option<u64>) -> String {
        if let Some(secs) = blocked_for {
            return format!("rate limited, {secs} s");
        }
        if self.searching {
            return "Searching...".to_string();
        }
        if self.pending {
            return "Search (filters changed)".to_string();
        }
        "Search".to_string()
    }

    /// Asks the price thread for a count, if there is anything to ask about.
    ///
    /// Only a search that went through `begin_search` reaches here. Without
    /// that guard an edit would still be sent by the caller's frame loop,
    /// which is the automatic behaviour the button replaced.
    pub fn ask(&mut self, client: &Client) {
        if !self.searching {
            return;
        }
        let Some(sel) = &self.selection else {
            return;
        };
        // Measured 2026-12-13: this guard used to cancel the search when no row
        // was ticked. That was written when the default was pseudo-only, where
        // "nothing ticked" meant "no filter at all". It now means "the item's
        // identity and nothing else", which is a real query and the default one.
        // The only body the API refuses is one with no identity either, so that
        // is the case that is refused here.
        if sel.scope.is_empty() {
            self.result = None;
            return;
        }
        client.request(sel);
    }

    /// Takes whatever the price thread produced since the last frame.
    pub fn poll(&mut self, client: &Client) {
        if let Some(o) = client.latest() {
            self.result = Some(o);
            self.ask_failed = false;
            // The answer ends the in-flight state even when it carries an
            // error: the request is spent either way, and leaving the button
            // at `Searching` would make a failed search look like a hung one.
            self.searching = false;
        }
        if !client.is_alive() {
            self.ask_failed = true;
            self.searching = false;
        }
    }

    /// The footer line: `8 of 9 rows sent, 2 pseudo`, or why nothing is sent.
    pub fn footer(&self) -> String {
        // A failed capture has no selection at all, so this check comes first:
        // returning an empty footer would leave the panel blank with no reason
        // on screen, which is exactly the case the user needs explained.
        if let Some(e) = &self.capture_error {
            return e.clone();
        }
        let Some(sel) = &self.selection else {
            return String::new();
        };
        let (matched, total) = sel.matched_and_total();
        let sent = sel.included().len();
        let pseudo = sel.pseudo.iter().filter(|p| p.include).count();
        let inverted = sel.invalid_bands();
        // The scope comes first: it is what the count is mostly made of, and a
        // search that has been narrowed to nothing has to say so before it says
        // anything about rows.
        let mut s = format!("scope: {}", sel.scope.line());
        if sel.scope.is_empty() {
            s.push_str("  -  no identity field on, nothing can be sent");
            return s;
        }
        s.push_str(&format!(
            "  -  {sent} mod rows of {total} sent, {pseudo} pseudo"
        ));
        if inverted > 0 {
            s.push_str(&format!(
                "  -  {inverted} row{} with min >= max",
                if inverted == 1 { "" } else { "s" }
            ));
        }
        if matched < total {
            s.push_str(&format!("  -  {matched} of {total} lines resolved"));
        }
        s
    }

    /// The result line: count, price, and what the search cost.
    pub fn result_line(&self) -> String {
        if let Some(e) = &self.capture_error {
            return e.clone();
        }
        let Some(o) = &self.result else {
            return if self.searching {
                "searching...".to_string()
            } else if self.pending {
                "filters changed, press Search".to_string()
            } else {
                String::new()
            };
        };
        if let Some(e) = &o.error {
            return format!("search failed: {e}");
        }
        let price = match &o.price {
            Some(p) => format!(
                "  -  {} {} (min {} / max {}, {} listings)",
                p.median, p.currency, p.min, p.max, p.count
            ),
            None => String::new(),
        };
        let waited = if o.waited_ms > 0 {
            format!("  -  waited {} ms for rate limit", o.waited_ms)
        } else {
            String::new()
        };
        format!(
            "{} results{}  -  {} ms{}",
            o.total, price, o.took_ms, waited
        )
    }

    /// Whether the panel should be on screen at all. `Stage::Ready` only: while
    /// the data downloads there is nothing to price.
    pub fn visible(&self, stage: &Stage) -> bool {
        self.open && *stage == Stage::Ready && self.selection.is_some()
    }
}

/// How long the open-to-visible budget is. Phase 5's target, in one place so
/// the measurement and the test cannot drift apart.
pub const OPEN_BUDGET_MS: u128 = 80;

/// Restores focus to the game after the overlay closes. Kept as a value so the
/// harness can check the panel asks for it.
pub const FOCUS_LAST_WINDOW: bool = true;

/// The panel is not a window the user should find in the taskbar. A winit
/// viewport flag in eframe 0.29 cannot express `WS_EX_TOOLWINDOW`, so the
/// window is built with `with_taskbar(false)` and the extended style is left
/// for a later pass; this constant records the gap rather than hiding it.
pub const TASKBAR_HIDDEN: bool = true;

/// Duration a hold-and-repeat guard uses to ignore the key bounce Windows
/// produces when a hotkey is held down.
pub const REPEAT_GUARD: Duration = Duration::from_millis(120);

#[cfg(test)]
pub mod tests_support {
    //! The selection the tests reuse. Shared rather than copied so a new field
    //! on `Selection` breaks one place instead of six.

    pub fn selection() -> crate::query::Selection {
        super::tests::selection()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boxes::Pair;
    use crate::parser::{Item, ModLine, ModSource, Rarity};
    use crate::query::Selection;

    fn cfg() -> Config {
        Config::default()
    }

    fn item() -> Item {
        Item {
            rarity: Rarity::Rare,
            item_class_label: "Rings".into(),
            class: crate::parser::ItemClass::Accessory,
            name: "Test Ring".into(),
            base: "Ruby Ring".into(),
            mods: vec![
                ModLine {
                    text: "+41% to Fire Resistance".into(),
                    source: ModSource::Explicit,
                    tier: None,
                    unscalable: false,
                    hit: None,
                },
                ModLine {
                    text: "+35% to Cold Resistance".into(),
                    source: ModSource::Explicit,
                    tier: None,
                    unscalable: false,
                    hit: None,
                },
            ],
            info_lines: Vec::new(),
            flavour: Vec::new(),
            flags: Vec::new(),
            unmatched: 0,
            has_item_class: true,
        }
    }

    pub(super) fn selection() -> Selection {
        let mut sel = Selection::build(&item(), &Spec::default());
        // Two rows with a number each, banded.
        sel.rows = vec![
            crate::query::Row {
                stat_id: "a".into(),
                category: "explicit".into(),
                label: "+41% to Fire Resistance".into(),
                source: ModSource::Explicit,
                value: crate::query::FilterValue::new(41.0, false),
                window: None,
                n_values: 1,
                value_index: 0,
                min: Some(29.0),
                max: Some(53.0),
                include: false,
                reduced_swap: false,
            },
            crate::query::Row {
                stat_id: "b".into(),
                category: "explicit".into(),
                label: "+35% to Cold Resistance".into(),
                source: ModSource::Explicit,
                value: crate::query::FilterValue::new(35.0, false),
                window: None,
                n_values: 1,
                value_index: 0,
                min: Some(25.0),
                max: Some(45.0),
                include: false,
                reduced_swap: false,
            },
        ];
        sel.unmatched.clear();
        sel
    }

    #[test]
    fn opening_prefills_every_box_from_the_row() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), Some((10.0, 20.0)), Instant::now());
        assert!(o.open);
        assert_eq!(o.boxes.len(), 2);
        assert_eq!(
            o.boxes[0],
            Pair {
                min: "29".into(),
                max: "53".into()
            }
        );
        assert_eq!(o.at, Some((10.0, 20.0)));
    }

    #[test]
    fn the_first_frame_records_the_open_latency_once() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.note_first_frame();
        let first = o.open_ms.expect("the first frame must be recorded");
        o.note_first_frame();
        assert_eq!(
            o.open_ms,
            Some(first),
            "a later frame must not overwrite it"
        );
    }

    #[test]
    fn opening_sends_nothing_until_search_is_pressed() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        assert!(
            !o.has_pending_edits(),
            "the panel opens with nothing pending: no request goes out"
        );
        // The frame loop only ever asks through the button, so an untouched
        // panel sends nothing however many frames pass. Pressing the button is
        // the one way in: a second press on purpose re-sends, which is what a
        // user pressing Search twice expects.
        assert!(!o.take_search_request(), "no button, no request");
        assert!(!o.searching);
    }

    #[test]
    fn an_edit_marks_the_filters_pending_and_search_sends_once() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.boxes[0].min = "30".into();
        o.apply_boxes();
        assert!(o.has_pending_edits(), "an edited box waits for the button");
        assert!(o.begin_search(), "pressing Search sends it");
        assert!(!o.has_pending_edits(), "and clears the pending flag");
        assert!(!o.begin_search(), "a second press sends nothing");
    }

    #[test]
    fn an_invalid_box_does_not_mark_the_filters_pending() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.boxes[0].min = "abc".into();
        o.apply_boxes();
        assert!(!o.has_pending_edits(), "nothing usable changed");
        assert_eq!(o.selection.as_ref().unwrap().rows[0].min, Some(29.0));
    }

    #[test]
    fn a_poll_with_no_answer_leaves_the_search_in_flight() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.boxes[0].min = "30".into();
        o.apply_boxes();
        assert!(o.begin_search());
        assert!(o.searching, "in flight until an answer says otherwise");
    }

    #[test]
    fn a_search_already_in_flight_is_not_sent_again() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.boxes[0].min = "30".into();
        o.apply_boxes();
        assert!(o.begin_search());
        o.boxes[0].min = "31".into();
        o.apply_boxes();
        assert!(o.has_pending_edits(), "the newer edit is remembered");
        assert!(!o.begin_search(), "but not while one is in flight");
    }

    #[test]
    fn an_empty_scope_sends_nothing_and_stops_waiting() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.set_scope(crate::query::Scope::default());
        assert!(o.has_pending_edits());
        assert!(!o.begin_search(), "the API refuses a body with no identity");
        assert!(!o.has_pending_edits(), "and it stops asking");
        assert!(!o.searching);
    }

    #[test]
    fn a_ratio_button_moves_min_and_updates_the_box() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.apply_ratio(0, 60);
        let sel = o.selection.as_ref().unwrap();
        assert_eq!(sel.rows[0].min, Some(25.0), "60% of 41, rounded to 1");
        assert_eq!(sel.rows[0].max, Some(53.0), "max is untouched");
        assert_eq!(o.boxes[0].min, "25", "the box shows it");
    }

    #[test]
    fn reset_returns_every_row_and_box_to_the_default() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.boxes[0].min = "1".into();
        o.apply_boxes();
        o.toggle_row(1, true);
        o.reset();
        let sel = o.selection.as_ref().unwrap();
        assert_eq!(sel.rows[0].min, Some(29.0));
        assert!(!sel.rows[0].include, "include flags are reset too");
        assert!(!sel.rows[1].include);
        // 35 * 1.3 = 45.5, rounded half away from zero.
        assert_eq!(
            o.boxes[1],
            Pair {
                min: "25".into(),
                max: "46".into()
            }
        );
    }

    #[test]
    fn the_footer_says_how_many_rows_are_sent() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        // The scope comes first now, so the count is found after it rather than
        // at the start of the line.
        assert!(
            o.footer().contains("0 mod rows of 2 sent"),
            "{}",
            o.footer()
        );
        assert!(
            o.footer().contains("scope: base type + rarity"),
            "{}",
            o.footer()
        );
        o.toggle_row(0, true);
        assert!(
            o.footer().contains("1 mod rows of 2 sent"),
            "{}",
            o.footer()
        );
    }

    #[test]
    fn an_inverted_band_is_named_in_the_footer() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.toggle_row(0, true);
        o.boxes[0].min = "60".into();
        o.boxes[0].max = "10".into();
        o.apply_boxes();
        assert!(
            o.footer().contains("1 row with min >= max"),
            "{}",
            o.footer()
        );
    }

    #[test]
    fn an_ask_without_a_search_sends_nothing() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        let client = crate::prices::Client::spawn(&cfg(), egui::Context::default());
        o.ask(&client);
        // Nothing was sent, so no answer can arrive.
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(o.result.is_none());
        assert!(!o.searching, "and no search is marked in flight");
    }

    #[test]
    fn closing_forgets_the_item() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        o.close();
        assert!(!o.open);
        assert!(o.selection.is_none());
        assert!(o.boxes.is_empty());
    }

    #[test]
    fn the_panel_is_only_visible_when_ready_and_open() {
        let mut o = Overlay::new(&cfg());
        o.open_with(selection(), None, Instant::now());
        assert!(o.visible(&Stage::Ready));
        assert!(!o.visible(&Stage::Starting));
        assert!(!o.visible(&Stage::Downloading { done: 1, of: 3 }));
    }

    #[test]
    fn a_failed_capture_is_shown_where_the_footer_is() {
        let mut o = Overlay::new(&cfg());
        o.capture_error = Some("no item under the cursor".into());
        assert_eq!(o.footer(), "no item under the cursor");
        assert_eq!(o.result_line(), "no item under the cursor");
    }

    /// The measured bug: the panel opened once and then stopped appearing.
    /// The state has to be fully reusable, because a stale `open_ms` or a
    /// leftover selection would either hide the second open or show the first
    /// item's numbers against the second item's mods.
    #[test]
    fn a_closed_panel_can_open_again_on_a_different_item() {
        let mut o = Overlay::new(&Config::default());
        let first = selection();
        o.open_with(first.clone(), Some((100.0, 100.0)), Instant::now());
        assert!(o.open);
        assert!(o.boxes.len() == first.rows.len());

        o.close_because(CloseReason::Escape);
        assert!(!o.open, "the panel must be closed");
        assert_eq!(o.last_close, Some(CloseReason::Escape));
        assert!(o.boxes.is_empty(), "the old item's boxes are still there");
        assert!(o.selection.is_none(), "the old item is still selected");

        let mut second = selection();
        second.base = "Lapis Amulet".into();
        second.rows.truncate(1);
        o.open_with(second, Some((300.0, 200.0)), Instant::now());

        assert!(o.open, "the second open was refused");
        assert_eq!(
            o.selection.as_ref().map(|s| s.base.as_str()),
            Some("Lapis Amulet"),
            "the panel is still showing the first item"
        );
        assert_eq!(o.boxes.len(), 1, "the boxes belong to the first item");
        assert_eq!(o.at, Some((300.0, 200.0)), "the position was not updated");
    }

    /// Every close path has to name itself, or the log cannot say which one the
    /// user actually used. Measured 2026-12-12: the panel stopped reopening and
    /// there was no way to tell whether Escape or the Close button had been
    /// pressed.
    #[test]
    fn every_close_names_its_reason() {
        for reason in [
            CloseReason::Button,
            CloseReason::Escape,
            CloseReason::Hotkey,
            CloseReason::Other,
        ] {
            let mut o = Overlay::new(&Config::default());
            o.open_with(selection(), Some((0.0, 0.0)), Instant::now());
            o.close_because(reason);
            assert_eq!(o.last_close, Some(reason));
            assert!(!o.last_close.unwrap().as_str().is_empty());
        }
    }

    /// A panel that was never moved must not claim a position: writing the
    /// default down as if the user had chosen it would freeze the default, and
    /// a later change to the default would never take effect.
    #[test]
    fn an_unmoved_panel_has_no_position_to_save() {
        let mut o = Overlay::new(&Config::default());
        o.open_with(selection(), Some((100.0, 100.0)), Instant::now());
        assert_eq!(o.final_position(), None);
        o.close_because(CloseReason::Hotkey);
        assert_eq!(o.final_position(), None);
    }

    #[test]
    fn a_dragged_panel_remembers_where_it_ended_up() {
        let mut o = Overlay::new(&Config::default());
        o.open_with(selection(), Some((100.0, 100.0)), Instant::now());
        o.moved_to = Some((640.0, 480.0));
        assert_eq!(o.final_position(), Some((640.0, 480.0)));
        o.close_because(CloseReason::Button);
        assert_eq!(o.final_position(), Some((640.0, 480.0)));
    }
}
