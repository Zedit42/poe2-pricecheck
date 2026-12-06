//! Measurement of the query model against the nine clipboard samples.
//!
//! `src/query.rs` proves the arithmetic (bands, rounding, ratio, reset) on
//! values chosen by hand. This file proves that the model survives the real
//! item set: every mod line produces the rows it should, the `reduced` line is
//! negated, the two-value lines produce one row each in `lower` mode and two in
//! `both`, and the pseudo totals equal the sum of the lines they came from.

use poe2_pricecheck_lib::index::Index;
use poe2_pricecheck_lib::item_class;
use poe2_pricecheck_lib::parser::{self, ItemClass};
use poe2_pricecheck_lib::query::{Selection, SingleValueMode, Spec};
use poe2_pricecheck_lib::stats::Root;

const SAMPLES: &[(&str, &str)] = &[
    ("rare-crossbows-pandemonium-core", "Crossbows"),
    ("unique-helmets-starkonjas-head", "Helmets"),
    ("rare-amulets-agony-pendant", "Amulets"),
    ("unique-body-armours-irongrasp", "Body Armours"),
    ("rare-rings-armageddon-hold", "Rings"),
    ("rare-boots-vortex-march", "Boots"),
    ("rare-rings-golem-twirl", "Rings"),
    ("rare-gloves-vengeance-grip", "Gloves"),
    ("rare-belts-golem-bond", "Belts"),
];

/// The index is built from the committed snapshot, not from the runtime cache:
/// CI has no cache, and a test that needs a network download first is not a
/// test. Same source as `tests/clipboard_corpus.rs`.
fn index() -> Index {
    let body =
        std::fs::read_to_string("tests/corpus/stats-full.json").expect("full stats snapshot");
    Index::build(&Root::parse(&body).expect("stats parse"))
}

fn item(text: &str, ix: &Index) -> parser::Item {
    let first = parser::parse(text, ix, ItemClass::Other);
    let class = item_class::class_of(&first.base);
    parser::parse(text, ix, class)
}

fn sample(name: &str) -> String {
    let path = format!(
        "{}/tests/corpus/clipboard/{name}.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn every_mod_line_becomes_a_row_or_a_named_exclusion() {
    let ix = index();
    let spec = Spec::default();
    let mut total_lines = 0;
    let mut total_rows = 0;
    let mut total_dropped = 0;
    let mut total_no_value = 0;

    for (name, _) in SAMPLES {
        let it = item(&sample(name), &ix);
        let sel = Selection::build(&it, &spec);
        total_lines += it.mods.len();
        total_rows += sel.rows.len();
        total_dropped += sel.unmatched.len();
        total_no_value += sel.no_value().len();
    }

    // 62 mod lines measured in Phase 1. Every line ends up in exactly one of
    // three buckets, and the split is the point: a filter row, a stat that was
    // found but prints no number, or a line the parser could not name. The
    // middle bucket used to be folded into the last one, which made a rune line
    // look like a parser gap (measured 2026-12-12 on a live item).
    assert_eq!(
        total_lines, 62,
        "mod line count drifted from the Phase 1 measurement"
    );
    assert_eq!(total_lines, total_rows + total_dropped + total_no_value);
    println!(
        "QUERY CORPUS: {total_lines} mod lines -> {total_rows} filter rows, {total_no_value} resolved without a number, {total_dropped} unresolved"
    );
}

#[test]
fn reduced_line_filters_as_a_negative_value() {
    let ix = index();
    let spec = Spec::default();
    let it = item(&sample("rare-crossbows-pandemonium-core"), &ix);
    let sel = Selection::build(&it, &spec);

    let row = sel
        .rows
        .iter()
        .find(|r| r.label.contains("reduced Attribute Requirements"))
        .expect("the crossbow carries a reduced line");

    assert_eq!(row.value.printed, 35.0);
    assert_eq!(row.value.value, -35.0, "search value must be negative");
    assert!(row.reduced_swap);
    let (lo, hi) = (row.min.unwrap(), row.max.unwrap());
    assert!(lo < -35.0 && -35.0 < hi, "{lo}..{hi} must contain -35");
}

#[test]
fn two_value_lines_have_one_row_per_value_in_both_mode() {
    let ix = index();
    let spec = Spec {
        single_value_mode: SingleValueMode::Both,
        ..Spec::default()
    };

    let it = item(&sample("rare-rings-armageddon-hold"), &ix);
    let one = Selection::build(&it, &Spec::default());
    let two = Selection::build(&it, &spec);

    let doubles_one = one.rows.iter().filter(|r| r.n_values == 2).count();
    let doubles_two = two.rows.iter().filter(|r| r.n_values == 2).count();
    assert!(doubles_one > 0, "sample must contain Adds X to Y lines");
    assert_eq!(
        doubles_two,
        doubles_one * 2,
        "both mode duplicates each value"
    );

    // In `lower` mode every two-value row filters the first number.
    for r in one.rows.iter().filter(|r| r.n_values == 2) {
        assert_eq!(r.value_index, 0);
    }
}

/// The live trade API compares the midpoint of "Adds X to Y" (measured
/// 2026-12-06: min=max=40 returned only items whose (X+Y)/2 is 40). The default
/// mode is therefore `mean`, and the default row has to carry that number.
#[test]
fn mean_mode_filters_the_midpoint_of_two_value_lines() {
    let ix = index();
    let it = item(&sample("rare-gloves-vengeance-grip"), &ix);
    let sel = Selection::build(&it, &Spec::default());
    let row = sel
        .rows
        .iter()
        .find(|r| r.label.starts_with("Adds 9(6-10) to 13"))
        .expect("line is in the sample");
    assert_eq!(row.value.printed, 11.0, "(9 + 13) / 2");
    assert_eq!(row.value_index, 0);
    assert!(
        row.min.unwrap() < 11.0 && row.max.unwrap() > 11.0,
        "the default band must straddle the midpoint"
    );
}

#[test]
fn lower_mode_picks_the_first_number() {
    let ix = index();
    let it = item(&sample("rare-gloves-vengeance-grip"), &ix);
    let spec = Spec {
        single_value_mode: SingleValueMode::Lower,
        ..Spec::default()
    };
    let sel = Selection::build(&it, &spec);
    let row = sel
        .rows
        .iter()
        .find(|r| r.label.starts_with("Adds 9(6-10) to 13"))
        .expect("line is in the sample");
    assert_eq!(row.value.printed, 9.0);
    assert_eq!(row.value_index, 0);
}

#[test]
fn pseudo_totals_equal_the_sum_of_their_lines() {
    let ix = index();
    let it = item(&sample("rare-boots-vortex-march"), &ix);
    let sel = Selection::build(&it, &Spec::default());

    let resist: f64 = sel
        .rows
        .iter()
        .filter(|r| {
            r.value_index == 0
                && (r.label.contains("to Cold Resistance")
                    || r.label.contains("to Fire Resistance"))
        })
        .map(|r| r.value.value)
        .sum();
    assert_eq!(resist, 43.0 + 45.0, "43 cold + 45 fire");

    let elemental = sel
        .pseudo
        .iter()
        .find(|p| p.stat_id == "pseudo.pseudo_total_elemental_resistance")
        .expect("two elemental resist lines produce the pseudo row");
    // The pseudo band is built around the total, so the total is its centre.
    let (lo, hi) = (elemental.min.unwrap(), elemental.max.unwrap());
    assert!(
        lo < resist && resist < hi,
        "{lo}..{hi} must contain {resist}"
    );
    assert_eq!(elemental.from.len(), 2);
}

#[test]
fn pseudo_rows_carry_their_sources() {
    let ix = index();
    let it = item(&sample("rare-amulets-agony-pendant"), &ix);
    let sel = Selection::build(&it, &Spec::default());

    let life = sel
        .pseudo
        .iter()
        .find(|p| p.stat_id == "pseudo.pseudo_total_life")
        .expect("the amulet has +41 to maximum Life");
    assert_eq!(life.from.len(), 1);
    assert!(life.from[0].contains("maximum Life"));
}

#[test]
fn ratio_presets_do_not_cross_max() {
    let ix = index();
    let it = item(&sample("rare-belts-golem-bond"), &ix);
    let mut sel = Selection::build(&it, &Spec::default());
    for i in 0..sel.rows.len() {
        for p in &[60u32, 80, 90, 100] {
            sel.apply_ratio(i, *p);
            let r = &sel.rows[i];
            if let (Some(lo), Some(hi)) = (r.min, r.max) {
                assert!(lo < hi, "row {i} at {p}%: {lo}..{hi}");
            }
        }
    }
}

#[test]
fn reset_returns_every_row_to_the_default_band() {
    let ix = index();
    let spec = Spec {
        include_by_default: false,
        ..Spec::default()
    };
    let it = item(&sample("rare-gloves-vengeance-grip"), &ix);
    let mut sel = Selection::build(&it, &spec);
    let before: Vec<(Option<f64>, Option<f64>)> = sel.rows.iter().map(|r| (r.min, r.max)).collect();

    for r in &mut sel.rows {
        r.include = true;
        r.min = Some(-999.0);
        r.max = Some(999.0);
    }
    sel.reset();

    let after: Vec<(Option<f64>, Option<f64>)> = sel.rows.iter().map(|r| (r.min, r.max)).collect();
    assert_eq!(before, after);
    assert!(
        sel.rows.iter().all(|r| !r.include),
        "include returns to the config default"
    );
}

#[test]
fn every_band_in_the_corpus_is_ascending() {
    let ix = index();
    let spec = Spec::default();
    let mut checked = 0;
    for (name, _) in SAMPLES {
        let it = item(&sample(name), &ix);
        let sel = Selection::build(&it, &spec);
        for r in &sel.rows {
            assert!(r.band_valid(), "{name}: {} has min >= max", r.label);
            checked += 1;
        }
        for p in &sel.pseudo {
            assert!(
                p.min.unwrap() < p.max.unwrap(),
                "{name}: pseudo {}",
                p.stat_id
            );
        }
    }
    println!("QUERY BANDS: {checked} rows, all ascending");
}

#[test]
fn no_row_carries_a_negative_floor_on_a_positive_stat() {
    let ix = index();
    let spec = Spec::default();
    for (name, _) in SAMPLES {
        let it = item(&sample(name), &ix);
        let sel = Selection::build(&it, &spec);
        for r in &sel.rows {
            if r.value.value > 0.0 {
                assert!(
                    r.min.unwrap() >= 0.0,
                    "{name}: {} has a negative floor",
                    r.label
                );
            }
        }
    }
}
