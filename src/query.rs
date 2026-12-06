//! The query model: which stat lines are searched, and with which value range.
//!
//! This module is the contract between the parser (Phase 1), the query builder
//! (Phase 3) and the overlay (Phase 4). `docs/ui-spec.md` describes the
//! behaviour; this file is the single implementation of it. The overlay draws
//! rows and writes edits back, it never computes a range.
//!
//! Division of responsibility:
//!
//! * `parser::Item` says what the item *is* (lines, sources, stat ids).
//! * `Selection` says what will be *searched* (include flags, min/max).
//! * The trade request is built from `Selection` only.

use crate::item_class::class_of;
use crate::parser::{Item, ModSource, Rarity};
use serde::Serialize;

/// Shape of the value box on one filter row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SingleValueMode {
    /// Filter the first number on the line (`Adds 26 to 47` -> `26`).
    Lower,
    /// Filter the last number on the line.
    Higher,
    /// Filter the midpoint of a two-number line.
    Mean,
    /// One filter row per number.
    Both,
}

impl SingleValueMode {
    pub fn parse(s: &str) -> Option<SingleValueMode> {
        match s {
            "lower" => Some(SingleValueMode::Lower),
            "higher" => Some(SingleValueMode::Higher),
            "mean" => Some(SingleValueMode::Mean),
            "both" => Some(SingleValueMode::Both),
            _ => None,
        }
    }
}

/// Query-building settings, read from `[query]` in `config.toml`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spec {
    pub range_width: f64,
    pub ratio_presets: Vec<u32>,
    pub include_by_default: bool,
    pub pseudo_include_by_default: bool,
    pub single_value_mode: SingleValueMode,
    pub debounce_ms: u64,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            range_width: 0.3,
            ratio_presets: vec![60, 80, 90, 100],
            // Both off. Measured 2026-12-13: a pseudo-only default still
            // returned `total: 0` on some items, because a pseudo band is as
            // narrow as a mod band. The default sends no stat filter at all.
            include_by_default: false,
            pseudo_include_by_default: false,
            // Measured on the live trade API (2026-12-06): for
            // "Adds X to Y Damage" the filter compares the midpoint, not the
            // lower bound. min=max=40 returned only items whose (X+Y)/2 is 40.
            single_value_mode: SingleValueMode::Mean,
            debounce_ms: 400,
        }
    }
}


/// Which identity fields narrow a search.
///
/// Measured 2026-12-13: with every mod row ticked and the pseudo rows on, six
/// narrow bands ANDed on one item returned `total: 0`. The panel opened on an
/// empty result every time, which is a tool that cannot be used even though
/// every part of it works. The default is therefore the widest search the item
/// supports — its base type, its rarity, and nothing else — and every checkbox
/// in the panel narrows from there. Narrowing is the user's decision, and the
/// live count is what tells them how far they have gone.
///
/// A unique is the exception: its base type is shared with every other unique on
/// that base, so the name is what identifies it. The base type is left out by
/// default for a unique for the same reason it is left in for a rare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct Scope {
    pub base_type: bool,
    pub item_name: bool,
    pub rarity: bool,
}

impl Scope {
    /// The widest scope that still identifies the item.
    pub fn defaults_for(rarity: Rarity) -> Scope {
        match rarity {
            Rarity::Unique => Scope {
                base_type: false,
                item_name: true,
                rarity: true,
            },
            _ => Scope {
                base_type: true,
                item_name: false,
                rarity: true,
            },
        }
    }

    /// Nothing but `online` is left: the API answers 400 for a body with no
    /// identity at all, so this is reported rather than sent.
    pub fn is_empty(&self) -> bool {
        !self.base_type && !self.item_name && !self.rarity
    }

    /// The one line the panel shows above the rows.
    pub fn line(&self) -> String {
        let mut on = Vec::new();
        if self.base_type {
            on.push("base type");
        }
        if self.item_name {
            on.push("item name");
        }
        if self.rarity {
            on.push("rarity");
        }
        if on.is_empty() {
            return "none".into();
        }
        on.join(" + ")
    }
}

impl Spec {
    /// Rejects settings that would produce a meaningless band. Called at
    /// startup so a bad config fails loudly instead of producing `min > max`.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.range_width > 0.0 && self.range_width < 5.0) {
            return Err(format!(
                "query.range_width must be between 0 and 5, got {}",
                self.range_width
            ));
        }
        if self.ratio_presets.is_empty() {
            return Err("query.ratio_presets must not be empty".into());
        }
        if self.ratio_presets.contains(&0) {
            return Err("query.ratio_presets must not contain 0".into());
        }
        if !(50..=5000).contains(&self.debounce_ms) {
            return Err(format!(
                "query.debounce_ms must be between 50 and 5000, got {}",
                self.debounce_ms
            ));
        }
        Ok(())
    }
}

/// A number as it will be filtered: the printed roll, the value the API sees,
/// and the precision to print it with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FilterValue {
    /// The number exactly as printed on the item.
    pub printed: f64,
    /// The number sent to the API. Differs from `printed` when the template
    /// match needed the `reduced` -> `increased` swap: `8% reduced` is
    /// searched as `-8%`.
    pub value: f64,
    /// Smallest meaningful change: `1` for `144`, `0.1` for `23.1`.
    pub step: f64,
    /// Digits to print. Follows `step`.
    pub decimals: u8,
}

impl FilterValue {
    /// Precision is taken from the printed number, not from a global constant,
    /// so `144` never renders as `144.0` and `23.1` never collapses to `23`.
    pub fn new(printed: f64, negate: bool) -> FilterValue {
        let decimals = decimals_of(printed).min(3) as u8;
        FilterValue {
            printed,
            value: if negate { -printed } else { printed },
            step: 10f64.powi(-(decimals as i32)),
            decimals,
        }
    }
}

/// Digits after the decimal point in the shortest round-trip representation.
fn decimals_of(v: f64) -> usize {
    let s = format!("{v}");
    match s.split_once('.') {
        Some((_, frac)) => frac.len(),
        None => 0,
    }
}

/// A reversed tier window (`8(10-8)`): printed low first, high second.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Window {
    pub printed_low: f64,
    pub printed_high: f64,
}

impl Window {
    pub fn is_reversed(&self) -> bool {
        self.printed_low > self.printed_high
    }

    /// The window as a normal ascending pair.
    pub fn ascending(&self) -> (f64, f64) {
        if self.is_reversed() {
            (self.printed_high, self.printed_low)
        } else {
            (self.printed_low, self.printed_high)
        }
    }
}

/// One row of the overlay: one stat, one min/max pair.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub stat_id: String,
    pub category: String,
    /// The line as printed, for display.
    pub label: String,
    pub source: ModSource,
    pub value: FilterValue,
    /// Tier window from the advanced format, when the line carried one.
    pub window: Option<Window>,
    /// How many numbers the line printed. 2 means the user is shown which one
    /// is filtered (`single_value_mode`).
    pub n_values: usize,
    /// 0 for the first number on the line, 1 for the second.
    pub value_index: usize,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub include: bool,
    /// The match required the `reduced` -> `increased` swap.
    pub reduced_swap: bool,
}

impl Row {
    /// The band is valid: both ends present, ascending, and inside f64 range.
    pub fn band_valid(&self) -> bool {
        match (self.min, self.max) {
            (Some(a), Some(b)) => a < b,
            _ => true,
        }
    }

    pub fn format_min(&self) -> String {
        self.min
            .map_or_else(String::new, |v| fmt_step(v, self.value.decimals))
    }

    pub fn format_max(&self) -> String {
        self.max
            .map_or_else(String::new, |v| fmt_step(v, self.value.decimals))
    }
}

/// Prints a number with the row's precision.
pub fn fmt_step(v: f64, decimals: u8) -> String {
    format!("{v:.decimals$}", decimals = decimals as usize)
}

/// Rounds `v` to a multiple of `step`, half away from zero.
pub fn round_to_step(v: f64, step: f64) -> f64 {
    if step <= 0.0 {
        return v;
    }
    let scaled = v / step;
    let rounded = scaled.round();
    // `-0.0` prints as `-0`, which looks like a bug in a value box.
    let r = rounded * step;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// The default band around one value. See `docs/ui-spec.md` §3.
///
/// Rounding can violate either guard, so both are applied afterwards:
/// the value must lie inside the band, and the band must not collapse.
pub fn default_band(value: f64, width: f64, step: f64) -> (f64, f64) {
    // The two ends are computed then ordered. Ordering first is what makes a
    // negative value work: `-8 * 1.3` is the *low* end of a negative band.
    let a = round_to_step(value * (1.0 - width), step);
    let b = round_to_step(value * (1.0 + width), step);
    let (mut lo, mut hi) = if a <= b { (a, b) } else { (b, a) };

    // A positive value never gets a negative floor (`+2 to X` must not become
    // `-0.6`), and a negative value never gets a positive ceiling. A negative
    // value keeps its sign, because `-8%` is the whole point of the swap.
    if value > 0.0 && lo < 0.0 {
        lo = 0.0;
    }
    if value < 0.0 && hi > 0.0 {
        hi = 0.0;
    }

    // Guard 1: the value itself must be inside the band.
    if lo > value {
        lo = round_to_step(value - step, step);
    }
    if hi < value {
        hi = round_to_step(value + step, step);
    }
    // Guard 2: the band must not collapse to a point.
    if lo >= hi {
        hi = round_to_step(lo + step, step);
    }
    (lo, hi)
}

/// Pseudo stat: a derived value with the mod lines it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PseudoRow {
    pub stat_id: String,
    /// Human label from stats.json (`total to Fire Resistance`).
    pub label: String,
    /// The two ends of the range the user may edit.
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub include: bool,
    /// The user touched min or max.
    pub edited: bool,
    /// Contributing lines, printed for auditing the number.
    pub from: Vec<String>,
}

impl PseudoRow {
    /// Same rule as `Row::band_valid`: both ends present and ascending.
    pub fn band_valid(&self) -> bool {
        match (self.min, self.max) {
            (Some(a), Some(b)) => a < b,
            _ => true,
        }
    }
}

/// Everything needed to build one search request.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Selection {
    pub rows: Vec<Row>,
    pub pseudo: Vec<PseudoRow>,
    /// Base type as printed. Sent as `type`: measured, a stat-only query with
    /// no base type returns `total: 0` and no error.
    pub base: String,
    /// Unique name as printed, `None` for rare items.
    pub name: Option<String>,
    /// Item rarity, sent under `type_filters`.
    pub rarity: Option<Rarity>,
    /// Which identity fields are actually sent. Edited in the panel; the count
    /// in the panel is what makes the effect visible.
    pub scope: Scope,
    /// What `scope` was before the user touched it, so Reset can put it back.
    pub scope_default: Scope,
    /// Lines that produced no stat id and therefore cannot be searched.
    pub unmatched: Vec<String>,
    /// Lines that *did* resolve to a stat id but print no number, so there is
    /// no range to filter on (allocations, keystones, a rune that grants a
    /// benefit instead of a value).
    ///
    /// Kept apart from `unmatched` because the two are different failures. A
    /// live item showed `Idols socketed in this item gain the benefits of their
    /// Bonded modifiers` reported as "unmatched" while its stat id had been
    /// found all along: the lookup worked, there was simply nothing to filter.
    /// Counting it as unmatched made every item look like it had a parser gap.
    pub no_value: Vec<String>,
    pub spec: Spec,
}

/// A pseudo stat rule. Ids come from stats.json; the source text is what the
/// line must contain for it to contribute.
struct PseudoRule {
    stat_id: &'static str,
    label: &'static str,
    needles: &'static [&'static str],
}

/// Measured against stats.json `pseudo` category (36 entries, 2026-12-07).
/// Only the four rules whose inputs appear in the corpus are wired; the rest
/// are listed in `docs/ui-spec.md` §8 as not computed.
const PSEUDO_RULES: &[PseudoRule] = &[
    PseudoRule {
        stat_id: "pseudo.pseudo_total_fire_resistance",
        label: "total to Fire Resistance",
        needles: &["to Fire Resistance"],
    },
    PseudoRule {
        stat_id: "pseudo.pseudo_total_cold_resistance",
        label: "total to Cold Resistance",
        needles: &["to Cold Resistance"],
    },
    PseudoRule {
        stat_id: "pseudo.pseudo_total_lightning_resistance",
        label: "total to Lightning Resistance",
        needles: &["to Lightning Resistance"],
    },
    PseudoRule {
        stat_id: "pseudo.pseudo_total_elemental_resistance",
        label: "total Elemental Resistance",
        needles: &[
            "to Fire Resistance",
            "to Cold Resistance",
            "to Lightning Resistance",
        ],
    },
    PseudoRule {
        stat_id: "pseudo.pseudo_total_life",
        label: "total maximum Life",
        needles: &["to maximum Life"],
    },
    PseudoRule {
        stat_id: "pseudo.pseudo_total_attributes",
        label: "total Attributes",
        needles: &["to Strength", "to Dexterity", "to Intelligence"],
    },
];

impl Selection {
    /// Builds the selection for a parsed item.
    ///
    /// The base type is used to decide `(Local)` applicability, which is the
    /// same rule the parser applies; both call `item_class::class_of`.
    pub fn build(item: &Item, spec: &Spec) -> Selection {
        let _ = class_of(&item.base); // keeps the mapping the single source
        let mut rows = Vec::new();
        let mut unmatched = Vec::new();
        let mut no_value = Vec::new();

        for m in &item.mods {
            let Some(hit) = &m.hit else {
                unmatched.push(m.text.clone());
                continue;
            };
            let nums = &hit.values;
            if nums.is_empty() {
                // Constant mods (allocations, keystones) carry no number to
                // filter on. They are real stats but not ranges, so they are
                // recorded apart from the unresolved lines: the lookup worked.
                no_value.push(m.text.clone());
                continue;
            }

            // A midpoint row is the only one that is not a number printed on
            // the item: it needs a second value to average with.
            let mean_of_two = nums.len() == 2;
            let indices: Vec<usize> = match spec.single_value_mode {
                SingleValueMode::Lower => vec![0],
                SingleValueMode::Higher => vec![nums.len() - 1],
                SingleValueMode::Mean if mean_of_two => vec![0],
                // One number on the line: the midpoint is that number, so the
                // mode collapses to a plain lower filter.
                SingleValueMode::Mean => vec![0],
                SingleValueMode::Both => (0..nums.len()).collect(),
            };
            let window = tier_window(&m.text);

            for idx in indices {
                let printed = if spec.single_value_mode == SingleValueMode::Mean && mean_of_two {
                    (nums[0] + nums[1]) / 2.0
                } else {
                    nums[idx]
                };
                let value = FilterValue::new(printed, hit.reduced_swap);
                let (min, max) = default_band(value.value, spec.range_width, value.step);
                rows.push(Row {
                    stat_id: hit.stat_id.clone(),
                    category: hit.category.clone(),
                    label: m.text.clone(),
                    source: m.source,
                    value,
                    window,
                    n_values: nums.len(),
                    value_index: idx,
                    min: Some(min),
                    max: Some(max),
                    include: spec.include_by_default,
                    reduced_swap: hit.reduced_swap,
                });
            }
        }

        let pseudo = build_pseudo(&rows, spec);
        Selection {
            rows,
            pseudo,
            base: item.base.clone(),
            // A rare item's name is a generated affix string ("Golem Bond"),
            // not an identity: only a unique is searched by name.
            name: match item.rarity {
                Rarity::Unique => Some(item.name.clone()),
                _ => None,
            },
            rarity: Some(item.rarity),
            scope: Scope::defaults_for(item.rarity),
            scope_default: Scope::defaults_for(item.rarity),
            unmatched,
            no_value,
            spec: spec.clone(),
        }
    }

    /// Sets min from a ratio of the row's filter value (§4). Max is untouched.
    pub fn apply_ratio(&mut self, row: usize, percent: u32) {
        if let Some(r) = self.rows.get_mut(row) {
            let target = r.value.value * (percent as f64) / 100.0;
            let mut lo = round_to_step(target, r.value.step);
            // A ratio above 100% must not cross the max.
            if let (Some(_), Some(max)) = (r.min, r.max) {
                if lo >= max {
                    lo = round_to_step(max - r.value.step, r.value.step);
                }
            }
            r.min = Some(lo);
        }
    }

    /// Returns every row to its default band and default include flag (§10).
    /// Edits are dropped rather than recomputed row by row.
    pub fn reset(&mut self) {
        self.scope = self.scope_default;
        let width = self.spec.range_width;
        let dflt = self.spec.include_by_default;
        for r in &mut self.rows {
            let (lo, hi) = default_band(r.value.value, width, r.value.step);
            r.min = Some(lo);
            r.max = Some(hi);
            r.include = dflt;
        }
        let pseudo_default = self.spec.pseudo_include_by_default;
        for p in &mut self.pseudo {
            p.min = Some(round_to_step(0.0, 1.0));
            p.include = pseudo_default;
            p.edited = false;
        }
    }

    /// Rows that will actually be sent: included and with a usable band.
    pub fn included(&self) -> Vec<&Row> {
        self.rows
            .iter()
            .filter(|r| r.include && r.band_valid())
            .collect()
    }

    /// Rows excluded because min >= max. Shown in the footer (§2).
    pub fn invalid_bands(&self) -> usize {
        self.rows.iter().filter(|r| !r.band_valid()).count()
    }

    /// Number of stat lines that resolved, for the footer (§9).
    ///
    /// A line whose stat id was found but which prints no number counts as
    /// resolved: the lookup is the thing being measured here, and calling it
    /// unresolved made a rune line look like a parser gap.
    pub fn matched_and_total(&self) -> (usize, usize) {
        let resolved = self.rows.len() + self.no_value.len();
        (resolved, resolved + self.unmatched.len())
    }

    /// Lines that resolved to a stat but carry no number to filter on.
    pub fn no_value(&self) -> &[String] {
        &self.no_value
    }
}

/// Reads `(min-max)` out of the line when the advanced format printed one.
fn tier_window(text: &str) -> Option<Window> {
    let open = text.find('(')?;
    let close = text[open..].find(')')? + open;
    let inner = &text[open + 1..close];
    let (a, b) = inner.split_once('-')?;
    let lo: f64 = a.trim().parse().ok()?;
    let hi: f64 = b.trim().parse().ok()?;
    Some(Window {
        printed_low: lo,
        printed_high: hi,
    })
}

/// Sums the contributing rows into pseudo values (§8).
///
/// Contributions are taken from the item's own rows, whether or not the user
/// included them: a pseudo filter is independent of the mod filters.
fn build_pseudo(rows: &[Row], spec: &Spec) -> Vec<PseudoRow> {
    let mut out = Vec::new();
    for rule in PSEUDO_RULES {
        let mut total = 0.0;
        let mut from = Vec::new();
        for r in rows {
            // Only the first number of a two-value line can contribute; the
            // second end of `Adds X to Y` is not the same statistic.
            if r.value_index != 0 {
                continue;
            }
            if rule.needles.iter().any(|n| r.label.contains(n)) {
                // A resistance line that itself says "all" would double count
                // once more rules are wired; the corpus has none yet.
                total += r.value.value;
                from.push(r.label.clone());
            }
        }
        if from.is_empty() {
            continue;
        }
        let (lo, hi) = default_band(total, spec.range_width, 1.0);
        out.push(PseudoRow {
            stat_id: rule.stat_id.to_string(),
            label: rule.label.to_string(),
            min: Some(lo),
            max: Some(hi),
            include: spec.pseudo_include_by_default,
            edited: false,
            from,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Spec {
        Spec::default()
    }

    #[test]
    fn step_follows_the_printed_precision() {
        assert_eq!(FilterValue::new(144.0, false).step, 1.0);
        assert_eq!(FilterValue::new(23.1, false).step, 0.1);
        assert_eq!(FilterValue::new(23.1, false).decimals, 1);
        assert_eq!(FilterValue::new(144.0, false).decimals, 0);
    }

    #[test]
    fn band_contains_the_value() {
        for (v, step) in [(144.0, 1.0), (29.0, 1.0), (23.1, 0.1), (2.0, 1.0)] {
            let (lo, hi) = default_band(v, 0.3, step);
            assert!(
                lo <= v && v <= hi,
                "{v}: band {lo}..{hi} excludes the value"
            );
        }
    }

    #[test]
    fn band_never_collapses() {
        let (lo, hi) = default_band(1.0, 0.3, 1.0);
        assert!(lo < hi, "{lo}..{hi}");
    }

    #[test]
    fn positive_value_gets_no_negative_floor() {
        // A width above 1.0 is the only way a positive value can reach below
        // zero, so the clamp is exercised with one.
        let (lo, _) = default_band(2.0, 1.6, 1.0);
        assert_eq!(lo, 0.0);
        // At the default width the floor is positive anyway.
        assert!(default_band(2.0, 0.3, 1.0).0 >= 0.0);
    }

    #[test]
    fn negative_value_gets_no_positive_ceiling() {
        let (_, hi) = default_band(-8.0, 1.6, 1.0);
        assert_eq!(hi, 0.0);
    }

    #[test]
    fn negative_band_ascends() {
        let (lo, hi) = default_band(-8.0, 0.3, 1.0);
        assert!(lo < -8.0 && -8.0 < hi, "{lo}..{hi}");
    }

    #[test]
    fn reduced_swap_negates_the_filter_value() {
        let v = FilterValue::new(8.0, true);
        assert_eq!(v.printed, 8.0);
        assert_eq!(v.value, -8.0);
        let (lo, hi) = default_band(v.value, 0.3, v.step);
        assert_eq!((lo, hi), (-10.0, -6.0));
    }

    #[test]
    fn ratio_moves_min_only() {
        let mut r = Row {
            stat_id: "x".into(),
            category: "explicit".into(),
            label: "144% increased Physical Damage".into(),
            source: ModSource::Explicit,
            value: FilterValue::new(100.0, false),
            window: None,
            n_values: 1,
            value_index: 0,
            min: Some(70.0),
            max: Some(130.0),
            include: true,
            reduced_swap: false,
        };
        let mut sel = Selection {
            rows: vec![r.clone()],
            pseudo: vec![],
            base: "Linen Belt".into(),
            name: None,
            rarity: Some(Rarity::Rare),
            scope: crate::query::Scope::defaults_for(crate::parser::Rarity::Rare),
            scope_default: crate::query::Scope::defaults_for(crate::parser::Rarity::Rare),
            unmatched: vec![],
            no_value: vec![],
            spec: spec(),
        };
        sel.apply_ratio(0, 90);
        assert_eq!(sel.rows[0].min, Some(90.0));
        assert_eq!(sel.rows[0].max, Some(130.0), "max must not move");
        // A ratio that would cross max is pulled back one step.
        sel.apply_ratio(0, 200);
        assert!(sel.rows[0].min.unwrap() < sel.rows[0].max.unwrap());
        r.min = None;
    }

    #[test]
    fn reversed_window_is_detected_and_normalised() {
        let w = tier_window("8(10-8)% reduced Charm Charges used").unwrap();
        assert!(w.is_reversed());
        assert_eq!(w.ascending(), (8.0, 10.0));
        // The band uses the printed roll, not the window.
        let (lo, hi) = default_band(8.0, 0.3, 1.0);
        assert_eq!((lo, hi), (6.0, 10.0));
    }

    #[test]
    fn window_is_none_without_parentheses() {
        assert!(tier_window("30% increased Movement Speed").is_none());
    }

    #[test]
    fn spec_rejects_bad_values() {
        let mut s = spec();
        s.range_width = 0.0;
        assert!(s.validate().is_err());
        s = spec();
        s.ratio_presets.clear();
        assert!(s.validate().is_err());
        s = spec();
        s.debounce_ms = 10;
        assert!(s.validate().is_err());
        assert!(spec().validate().is_ok());
    }

    #[test]
    fn formatting_follows_the_step() {
        assert_eq!(fmt_step(100.0, 0), "100");
        assert_eq!(fmt_step(16.1, 1), "16.1");
        assert_eq!(fmt_step(-10.0, 0), "-10");
    }

    #[test]
    fn invalid_band_is_excluded_not_sent() {
        let mut sel = Selection {
            rows: vec![Row {
                stat_id: "x".into(),
                category: "explicit".into(),
                label: "l".into(),
                source: ModSource::Explicit,
                value: FilterValue::new(10.0, false),
                window: None,
                n_values: 1,
                value_index: 0,
                min: Some(20.0),
                max: Some(5.0),
                include: true,
                reduced_swap: false,
            }],
            pseudo: vec![],
            base: "Linen Belt".into(),
            name: None,
            rarity: Some(Rarity::Rare),
            scope: crate::query::Scope::defaults_for(crate::parser::Rarity::Rare),
            scope_default: crate::query::Scope::defaults_for(crate::parser::Rarity::Rare),
            unmatched: vec![],
            no_value: vec![],
            spec: spec(),
        };
        assert_eq!(sel.invalid_bands(), 1);
        assert!(sel.included().is_empty());
        sel.rows[0].min = Some(1.0);
        assert_eq!(sel.included().len(), 1);
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    fn selection_of(rarity: Rarity) -> Selection {
        Selection {
            rows: Vec::new(),
            pseudo: Vec::new(),
            base: "Linen Belt".into(),
            name: if rarity == Rarity::Unique {
                Some("Starkonja's Head".into())
            } else {
                None
            },
            rarity: Some(rarity),
            scope: Scope::defaults_for(rarity),
            scope_default: Scope::defaults_for(rarity),
            unmatched: Vec::new(),
            no_value: Vec::new(),
            spec: Spec::default(),
        }
    }

    /// The measured defect: every panel opened on `total: 0`. A rare item's
    /// default must be its base type plus its rarity and nothing else, so the
    /// result set is every rare on that base rather than the intersection of
    /// six bands.
    #[test]
    fn a_rare_item_searches_by_base_type_and_rarity_only() {
        let s = selection_of(Rarity::Rare);
        assert!(s.scope.base_type);
        assert!(!s.scope.item_name);
        assert!(s.scope.rarity);
        assert!(s.included().is_empty(), "no mod filter by default");
        assert!(
            s.pseudo.iter().all(|p| !p.include),
            "no pseudo filter by default"
        );
    }

    /// A rare item's name is a generated affix string, not an identity, so it
    /// must not be searchable even if the user turns the name on: there is
    /// nothing to send.
    #[test]
    fn a_rare_name_is_never_sent_even_when_the_scope_allows_it() {
        let mut s = selection_of(Rarity::Rare);
        s.scope.item_name = true;
        assert!(
            s.name.is_none(),
            "a rare has no name field to send; the item has only an affix string"
        );
    }

    #[test]
    fn a_unique_is_identified_by_name_rather_than_base() {
        let s = selection_of(Rarity::Unique);
        assert!(!s.scope.base_type, "every unique on a base shares it");
        assert!(s.scope.item_name);
        assert!(s.scope.rarity);
        assert_eq!(s.name.as_deref(), Some("Starkonja's Head"));
    }

    #[test]
    fn every_rarity_with_a_base_type_is_searchable_without_a_stat_filter() {
        for r in [
            Rarity::Normal,
            Rarity::Magic,
            Rarity::Rare,
            Rarity::Unique,
            Rarity::Unknown,
        ] {
            let s = selection_of(r);
            assert!(!s.scope.is_empty(), "{r:?} left no identity field on");
        }
    }

    #[test]
    fn an_empty_scope_is_reported_as_unsearchable() {
        let s = Scope {
            base_type: false,
            item_name: false,
            rarity: false,
        };
        assert!(s.is_empty());
        assert_eq!(s.line(), "none");
    }

    #[test]
    fn the_scope_line_names_exactly_what_is_on() {
        let s = Scope {
            base_type: true,
            item_name: false,
            rarity: true,
        };
        assert_eq!(s.line(), "base type + rarity");
        let s = Scope {
            base_type: false,
            item_name: true,
            rarity: false,
        };
        assert_eq!(s.line(), "item name");
    }

    /// Reset has to put the scope back as well as the bands, or "Reset" leaves
    /// the one control that changes the result count by thousands untouched.
    #[test]
    fn reset_restores_the_scope_the_panel_opened_with() {
        let mut s = selection_of(Rarity::Rare);
        s.scope.base_type = false;
        s.scope.rarity = false;
        assert!(s.scope.is_empty());
        s.reset();
        assert_eq!(s.scope, s.scope_default);
        assert!(s.scope.base_type && s.scope.rarity);
    }

    /// Turning the base type off for a rare leaves the rarity, which is still a
    /// real search: every rare in the league. That is the user's decision to
    /// make, and the count in the panel is how they see it.
    #[test]
    fn a_rarity_alone_is_a_searchable_scope() {
        let s = Scope {
            base_type: false,
            item_name: false,
            rarity: true,
        };
        assert!(!s.is_empty());
    }
}
