//! What the overlay costs before it can draw.
//!
//! The 80 ms budget covers four things: the hotkey, the clipboard round trip
//! through the game, the parse, and the first frame. Only the parse is pure
//! Rust and only the parse can be measured here. The other three need Windows
//! and the game, so this test deliberately does not claim them.
//!
//! Run with:
//!   cargo test --test overlay_cost -- --ignored --nocapture

use poe2_pricecheck_lib::index::Index;
use poe2_pricecheck_lib::item_class;
use poe2_pricecheck_lib::parser::{self, ItemClass};
use poe2_pricecheck_lib::query::{Selection, Spec};
use poe2_pricecheck_lib::stats::Root;
use std::time::Instant;

#[test]
#[ignore = "a measurement, not an assertion"]
fn the_parse_and_the_selection_fit_inside_the_open_budget() {
    let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
    let t = Instant::now();
    let ix = Index::build(&Root::parse(&body).unwrap());
    println!(
        "index build (once per launch): {} ms",
        t.elapsed().as_millis()
    );

    let mut dir: Vec<_> = std::fs::read_dir("tests/corpus/clipboard")
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    dir.sort();

    let mut total = 0u128;
    let mut worst = 0u128;
    for path in &dir {
        let text = std::fs::read_to_string(path).unwrap();
        let t = Instant::now();
        let first = parser::parse(&text, &ix, ItemClass::Other);
        let item = parser::parse(&text, &ix, item_class::class_of(&first.base));
        let sel = Selection::build(&item, &Spec::default());
        let ms = t.elapsed().as_micros();
        total += ms;
        worst = worst.max(ms);
        let name = path.file_name().unwrap().to_string_lossy();
        println!(
            "  {:<44} {:>6.2} ms  {} rows, {} pseudo, {} unmatched",
            name,
            ms as f64 / 1000.0,
            sel.rows.len(),
            sel.pseudo.len(),
            sel.unmatched.len()
        );
    }
    println!(
        "\nparse + selection over {} items: mean {:.2} ms, worst {:.2} ms",
        dir.len(),
        (total as f64 / dir.len() as f64) / 1000.0,
        worst as f64 / 1000.0
    );
    println!("(macOS, this machine; the hotkey and clipboard halves of the budget are not measured here)");
}
