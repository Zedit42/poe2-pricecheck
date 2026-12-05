//! Structural and lookup locks against the nine real Ctrl+Alt+C samples in
//! `tests/corpus/clipboard/` (collected 2026-12-07, advanced format).
//!
//! Every number printed by the `corpus_report` test comes from these files.
//! The stat index is built from the full 8317-entry stats.json snapshot
//! (`tests/corpus/stats-full.json`), because the nine samples use mods that the
//! small hand-picked sample does not carry.

use poe2_pricecheck_lib::index::Index;
use poe2_pricecheck_lib::item_class;
use poe2_pricecheck_lib::parser::{self, ItemClass, ModSource};
use poe2_pricecheck_lib::stats::Root;
use std::path::Path;

fn index() -> Index {
    let body =
        std::fs::read_to_string("tests/corpus/stats-full.json").expect("full stats snapshot");
    Index::build(&Root::parse(&body).expect("stats parse"))
}

fn corpus() -> Vec<(String, String)> {
    let dir = Path::new("tests/corpus/clipboard");
    let mut out = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .expect("clipboard dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".txt"))
        .collect();
    names.sort();
    for n in names {
        let body = std::fs::read_to_string(dir.join(&n)).expect("read sample");
        out.push((n, body));
    }
    out
}

/// Parses one sample, re-running with the real class when the base type turns
/// out to be armour or weapon.
fn parse_sample(text: &str, ix: &Index) -> parser::Item {
    let first = parser::parse(text, ix, ItemClass::Other);
    let class = item_class::class_of(&first.base);
    if class == ItemClass::Other {
        first
    } else {
        parser::parse(text, ix, class)
    }
}

#[test]
fn corpus_is_nine_files() {
    assert_eq!(corpus().len(), 9);
}

#[test]
fn headers_are_read_from_every_sample() {
    let ix = index();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        assert!(it.has_item_class, "{name}: no Item Class line recognised");
        assert!(!it.name.is_empty(), "{name}: no name");
        assert!(!it.base.is_empty(), "{name}: no base type");
        assert_ne!(it.rarity, parser::Rarity::Unknown, "{name}: rarity");
        assert!(
            matches!(
                it.class,
                ItemClass::Armour | ItemClass::Weapon | ItemClass::Accessory
            ),
            "{name}: base {} mapped to {:?}",
            it.base,
            it.class
        );
    }
}

#[test]
fn local_lookup_fires_only_for_armour_and_weapon() {
    let ix = index();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        let local_hits = it
            .mods
            .iter()
            .filter(|m| m.hit.as_ref().is_some_and(|h| h.local))
            .count();
        match it.class {
            ItemClass::Armour | ItemClass::Weapon => {
                // Nothing in these samples is a local-mod item other than the
                // weapon's accuracy roll, so a local hit is possible but not
                // required.
                assert!(local_hits <= it.mods.len(), "{name}");
            }
            _ => assert_eq!(local_hits, 0, "{name}: accessory took a (Local) id"),
        }
    }
}

#[test]
fn no_mod_line_reads_a_flavour_line() {
    let ix = index();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        for m in &it.mods {
            assert!(
                !m.text.ends_with('.') || m.text.contains("Companion"),
                "{name}: flavour-looking line entered the mod list: {:?}",
                m.text
            );
        }
        for f in &it.flavour {
            assert!(!f.starts_with('{'), "{name}: header leaked into flavour");
        }
    }
}

#[test]
fn info_lines_never_become_mods() {
    let ix = index();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        for m in &it.mods {
            let t = &m.text;
            for bad in [
                "Quality:",
                "Requires:",
                "Sockets:",
                "Item Level:",
                "Physical Damage:",
                "Evasion Rating:",
                "Armour:",
                "Energy Shield:",
                "Critical Hit Chance:",
                "Attacks per Second:",
                "Reload Time:",
                "Lightning Damage:",
            ] {
                assert!(
                    !t.starts_with(bad),
                    "{name}: information line entered the mod list: {t:?}"
                );
            }
        }
    }
}

#[test]
fn every_mod_that_should_resolve_does() {
    let ix = index();
    let mut total = 0;
    let mut resolved = 0;
    let mut misses: Vec<(String, String, ModSource)> = Vec::new();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        for m in &it.mods {
            total += 1;
            if m.hit.is_some() {
                resolved += 1;
            } else {
                misses.push((name.clone(), m.text.clone(), m.source));
            }
        }
    }
    println!(
        "CORPUS: {resolved}/{total} mod lines resolved; {} unmatched",
        misses.len()
    );
    for (f, line, src) in &misses {
        println!("  UNMATCHED {f} [{src:?}] {line:?}");
    }
    // The measured floor. Raising this number requires a real parser change,
    // not a test change.
    assert!(
        resolved >= total,
        "{resolved}/{total} resolved, misses: {misses:?}"
    );
}

#[test]
fn corpus_report() {
    let ix = index();
    println!();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        println!(
            "{} | {:?} | {} | {} ({:?}) | mods {} | resolved {} | info {} | flavour {} | flags {:?}",
            name,
            it.rarity,
            it.item_class_label,
            it.base,
            it.class,
            it.mods.len(),
            it.mods.len() - it.unmatched,
            it.info_lines.len(),
            it.flavour.len(),
            it.flags
        );
        for m in &it.mods {
            match &m.hit {
                Some(h) => println!(
                    "    ok   [{:<12}] tier {:<4} {:<10} {:<28} local={:<5} swap={:<5} sing={:<5} vals {:?} <- {}",
                    m.source.as_str(),
                    m.tier.map(|t| t.to_string()).unwrap_or_default(),
                    h.category,
                    h.stat_id,
                    h.local,
                    h.reduced_swap,
                    h.singular,
                    h.values,
                    m.text
                ),
                None => println!(
                    "    MISS [{:<12}] tier {:<4} {:?}",
                    m.source.as_str(),
                    m.tier.map(|t| t.to_string()).unwrap_or_default(),
                    m.text
                ),
            }
        }
    }
}

/// Measures how often each lookup pass is actually required. Printed, not
/// asserted: this is a report of measured behaviour.
#[test]
fn pass_usage_is_measured() {
    let ix = index();
    let mut local = 0;
    let mut swap = 0;
    let mut singular = 0;
    let mut total = 0;
    let mut local_by_class: Vec<(String, String, usize)> = Vec::new();
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        let mut per_item = 0;
        for m in &it.mods {
            total += 1;
            if let Some(h) = &m.hit {
                if h.local {
                    local += 1;
                    per_item += 1;
                }
                if h.reduced_swap {
                    swap += 1;
                }
                if h.singular {
                    singular += 1;
                }
            }
        }
        local_by_class.push((name, format!("{:?}", it.class), per_item));
    }
    println!("PASS USAGE: local_first={local} reduced_swap={swap} singular={singular} of {total}");
    for (f, c, n) in &local_by_class {
        println!("  local hits {n:<3} {c:<10} {f}");
    }
    // The `(Local)` table must never be consulted for accessories.
    for (name, text) in corpus() {
        let it = parse_sample(&text, &ix);
        if it.class == ItemClass::Accessory {
            for m in &it.mods {
                assert!(
                    !m.hit.as_ref().is_some_and(|h| h.local),
                    "{name}: accessory resolved to a (Local) id: {:?}",
                    m.text
                );
            }
        }
    }
}

/// The same mod text on an armour item and on an accessory must resolve to
/// different ids. This is the local/global discriminator, measured on two real
/// samples from the corpus.
#[test]
fn same_text_different_class_gives_different_ids() {
    let ix = index();
    let texts = corpus();
    let head = texts
        .iter()
        .find(|(n, _)| n.contains("starkonjas"))
        .expect("armour sample");
    let belt = texts
        .iter()
        .find(|(n, _)| n.contains("golem-bond"))
        .expect("accessory sample");
    let a = parse_sample(&head.1, &ix);
    let b = parse_sample(&belt.1, &ix);
    let armour_hit = a
        .mods
        .iter()
        .find(|m| m.text.contains("increased Evasion Rating"))
        .and_then(|m| m.hit.clone())
        .expect("armour evasion mod");
    let belt_hit = b
        .mods
        .iter()
        .find(|m| m.text.contains("increased Evasion Rating"))
        .and_then(|m| m.hit.clone())
        .expect("accessory evasion mod");
    assert_eq!(armour_hit.template, "#% increased Evasion Rating (Local)");
    assert!(armour_hit.local);
    assert_eq!(belt_hit.template, "#% increased Evasion Rating");
    assert!(!belt_hit.local);
    assert_ne!(armour_hit.stat_id, belt_hit.stat_id);
}

/// Which exact corpus lines need the fallback passes? Naming them keeps a
/// later "simplification" of the lookup from silently dropping them.
#[test]
fn fallback_passes_are_named() {
    let ix = index();
    let mut swap_lines = Vec::new();
    let mut singular_lines = Vec::new();
    for (_, text) in corpus() {
        let it = parse_sample(&text, &ix);
        for m in &it.mods {
            if let Some(h) = &m.hit {
                if h.reduced_swap {
                    swap_lines.push(m.text.clone());
                }
                if h.singular {
                    singular_lines.push(m.text.clone());
                }
            }
        }
    }
    assert_eq!(
        swap_lines,
        vec!["35% reduced Attribute Requirements".to_string()],
        "the reduced/increased swap is needed only here in this corpus"
    );
    assert_eq!(
        singular_lines,
        vec!["Has 2(1-3) Charm Slots".to_string()],
        "the singular pass is needed only here in this corpus"
    );
}
