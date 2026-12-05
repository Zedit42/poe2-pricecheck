//! Lookup locks against mod lines taken from real trade2 responses.
//!
//! The corpus is measured data: 89 unique (description, hash) pairs extracted
//! from `/api/trade2/fetch` responses on 2026-12-06. No invented lines.
//!
//! Each test here measures how many items of "normalize a clipboard line and
//! find it in stats.json" hold on real data.

use poe2_pricecheck_lib::index::{extract_numbers, Index};
use poe2_pricecheck_lib::normalize;
use poe2_pricecheck_lib::parser::ItemClass;
use poe2_pricecheck_lib::stats::Root;

const STAT_FILE: &str = "tests/corpus/stat-sample.json";
const MOD_FILE: &str = "tests/corpus/trade-mods.json";

fn index() -> Index {
    let body = std::fs::read_to_string(STAT_FILE).expect("corpus: stat-sample.json");
    let root = Root::parse(&body).expect("corpus parses");
    Index::build(&root)
}

#[derive(Debug)]
struct Mod {
    description: String,
    hash: String,
    block: String,
    base: String,
}

fn mods() -> Vec<Mod> {
    let body = std::fs::read_to_string(MOD_FILE).expect("corpus: trade-mods.json");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    v["mods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| Mod {
            description: m["description"].as_str().unwrap().to_string(),
            hash: m["hash"].as_str().unwrap().to_string(),
            block: m["block"].as_str().unwrap().to_string(),
            base: m["base_type"].as_str().unwrap_or("").to_string(),
        })
        .collect()
}

/// Item class of the corpus base types, from the trade2/data/items measurement.
fn class(base: &str) -> ItemClass {
    match base {
        "Felt Cap" => ItemClass::Armour,
        "Crude Bow" => ItemClass::Weapon,
        "Gold Amulet" => ItemClass::Accessory,
        _ => ItemClass::Other,
    }
}

fn block_preference(block: &str) -> &'static [&'static str] {
    match block {
        "implicitMods" => &["implicit"],
        "runeMods" => &["rune"],
        "enchantMods" => &["enchant"],
        "desecratedMods" => &["desecrated"],
        _ => &["explicit", "fractured", "crafted"],
    }
}

/// LOCK: every mod line in the corpus resolves to the correct stat id.
#[test]
fn every_corpus_mod_resolves_to_the_right_id() {
    let ix = index();
    let mods = mods();
    assert!(mods.len() >= 85, "corpus too small: {}", mods.len());

    let mut errors = Vec::new();
    for m in &mods {
        match ix.lookup(
            &m.description,
            block_preference(&m.block),
            class(&m.base).uses_local(),
        ) {
            Some(hit) => {
                // The `hash` field reads "stat.explicit.stat_123"; a stats id
                // reads "explicit.stat_123". Both forms are accepted.
                let expected = m.hash.replace("stat.", "");
                if hit.stat_id != expected && hit.stat_id != m.hash {
                    errors.push(format!(
                        "{} => found {} (expected {})",
                        m.description, hit.stat_id, m.hash
                    ));
                }
            }
            None => errors.push(format!("{} => UNMATCHED", m.description)),
        }
    }
    assert!(
        errors.is_empty(),
        "{}/{} errors: {:#?}",
        errors.len(),
        mods.len(),
        errors
    );
}

/// LOCK: the local/global distinction is mandatory. Some lines can only be
/// found with the `(Local)` suffix; this test measures that set and proves the
/// distinction has not been lost.
#[test]
fn at_least_one_line_requires_the_local_suffix() {
    let ix = index();
    let mut local_count = 0;
    for m in mods() {
        let hit = ix.lookup(
            &m.description,
            block_preference(&m.block),
            class(&m.base).uses_local(),
        );
        if let Some(hit) = hit {
            if hit.local {
                local_count += 1;
            }
        }
    }
    assert!(
        local_count >= 1,
        "no corpus line needs (Local); the distinction is untested"
    );
}

/// LOCK: markup cleanup. In bracketed lines the left side of `|` is dropped.
#[test]
fn bracketed_mods_are_cleaned() {
    assert_eq!(
        normalize::strip_markup("+74 to [Accuracy|Accuracy] Rating"),
        "+74 to Accuracy Rating"
    );
    assert_eq!(
        normalize::strip_markup("+26% to all [ElementalDamage|Elemental] [Resistances]"),
        "+26% to all Elemental Resistances"
    );
}

/// LOCK: variant generation. The signed and unsigned forms are tried together;
/// without this, 11 of 105 lines were missed (measured).
#[test]
fn the_signed_variant_is_not_lost() {
    let ix = index();
    // stats.json spells this template as "+#% Monster Elemental Resistances".
    let hit = ix
        .lookup("+30% Monster Elemental Resistances", &["explicit"], false)
        .expect("the signed template must be found");
    assert_eq!(hit.stat_id, "explicit.stat_1054098949");
    assert_eq!(hit.values, vec![30.0]);
}

#[test]
fn values_are_extracted_with_sign() {
    assert_eq!(extract_numbers("+68 to maximum Life"), vec![68.0]);
    assert_eq!(
        extract_numbers("Adds 5 to 9 Physical Damage"),
        vec![5.0, 9.0]
    );
    assert_eq!(extract_numbers("-10% to Fire Resistance"), vec![-10.0]);
}

#[test]
fn multiline_mod_lookup_holds() {
    let ix = index();
    let line = "When a Party Member in your Presence Casts a Spell, you\nSacrifice 5% of Mana and they Leech that Mana";
    let hit = ix
        .lookup(line, &["explicit"], false)
        .expect("multiline template");
    assert_eq!(hit.stat_id, "explicit.stat_603021645");
    assert_eq!(hit.values, vec![5.0]);
}

/// MEASUREMENT REPORT: match rate over the whole corpus. Not an assertion in
/// spirit; read the number with `cargo test -- --nocapture`.
#[test]
fn corpus_match_rate_report() {
    let ix = index();
    let mods = mods();
    let mut matched = 0;
    let mut local = 0;
    for m in &mods {
        if let Some(hit) = ix.lookup(
            &m.description,
            block_preference(&m.block),
            class(&m.base).uses_local(),
        ) {
            matched += 1;
            if hit.local {
                local += 1;
            }
        }
    }
    println!(
        "CORPUS: {}/{} = {:.1}% - requiring (Local): {} - index: {} templates / {} entries",
        matched,
        mods.len(),
        100.0 * matched as f64 / mods.len() as f64,
        local,
        ix.template_count(),
        ix.entry_count()
    );
    assert_eq!(matched, mods.len(), "the whole corpus must match");
}
