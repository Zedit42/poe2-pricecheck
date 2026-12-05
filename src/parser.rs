//! Turns clipboard text into an item: header block, rarity, base type, mods.
//!
//! **STATUS: EXPECTATION.** No real Ctrl+Alt+C clipboard sample exists yet.
//! The block structure and section headings below (`"Implicit Modifiers:"`
//! and friends) are inferred from the PoE1 clipboard format and the trade2
//! data fields. They are not measured. Once real samples land in
//! `tests/corpus/clipboard/`, this file will be corrected against that data
//! and the tests will run on real text. The only measured claim lives in
//! `tests/corpus_locks.rs`: that mod lines normalize and resolve to a
//! stats.json id (89/89).

use crate::index::{Hit, Index};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Currency,
    Unknown,
}

impl Rarity {
    pub fn parse(s: &str) -> Rarity {
        match s.trim() {
            "Normal" => Rarity::Normal,
            "Magic" => Rarity::Magic,
            "Rare" => Rarity::Rare,
            "Unique" => Rarity::Unique,
            "Currency" => Rarity::Currency,
            _ => Rarity::Unknown,
        }
    }
}

/// Item class. `(Local)` templates are only meaningful for armour and weapon.
///
/// Measured (2026-12-06, trade2/data/items): corpus base types map as
/// Felt Cap -> armour, Crude Bow -> weapon, Gold Amulet -> accessory,
/// Waystone (Tier 1) -> map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ItemClass {
    Armour,
    Weapon,
    Accessory,
    Other,
}

impl ItemClass {
    pub fn uses_local(self) -> bool {
        matches!(self, ItemClass::Armour | ItemClass::Weapon)
    }

    pub fn from_category(category: &str) -> ItemClass {
        match category {
            "armour" => ItemClass::Armour,
            "weapon" => ItemClass::Weapon,
            "accessory" => ItemClass::Accessory,
            _ => ItemClass::Other,
        }
    }
}

/// Where a mod line came from; determines the category preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ModSource {
    Implicit,
    Explicit,
    Rune,
    Enchant,
    Desecrated,
    Fractured,
    Crafted,
}

impl ModSource {
    /// Category preference order, most likely first.
    pub fn preference(self) -> &'static [&'static str] {
        match self {
            ModSource::Implicit => &["implicit"],
            ModSource::Explicit => &["explicit", "fractured", "crafted", "desecrated"],
            ModSource::Rune => &["rune", "augment"],
            ModSource::Enchant => &["enchant"],
            ModSource::Desecrated => &["desecrated", "explicit"],
            ModSource::Fractured => &["fractured", "explicit"],
            ModSource::Crafted => &["crafted", "explicit"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModLine {
    pub text: String,
    pub source: ModSource,
    pub hit: Option<Hit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub rarity: Rarity,
    pub class: ItemClass,
    pub name: String,
    pub base: String,
    pub mods: Vec<ModLine>,
    pub unmatched: usize,
    /// Did the clipboard text contain an `Item Class:` line? If not, the class
    /// was inferred from the base type (`item_class::class_of`).
    pub has_item_class: bool,
}

/// Separator line: four or more dashes.
fn is_separator(t: &str) -> bool {
    t.len() >= 4 && t.chars().all(|c| c == '-')
}

/// Splits the text into blocks on separator lines. Empty lines are dropped.
fn blocks(text: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let t = raw.trim_end_matches('\r').trim();
        if is_separator(t) {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            continue;
        }
        if t.is_empty() {
            continue;
        }
        current.push(t.to_string());
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Maps a section heading onto a mod source. Returns `None` for anything that
/// is not a heading.
///
/// Heading shape: ends with a colon. Example (expectation):
/// "Implicit Modifiers:", "Runes:", "Desecrated Modifiers:".
fn heading_source(t: &str) -> Option<ModSource> {
    if !t.ends_with(':') || t.len() > 40 || t.contains(", ") {
        return None;
    }
    let low = t.trim_end_matches(':').to_ascii_lowercase();
    if low.contains("implicit") {
        Some(ModSource::Implicit)
    } else if low.contains("explicit") {
        Some(ModSource::Explicit)
    } else if low.contains("rune") || low.contains("augment") {
        Some(ModSource::Rune)
    } else if low.contains("enchant") {
        Some(ModSource::Enchant)
    } else if low.contains("desecrated") {
        Some(ModSource::Desecrated)
    } else if low.contains("fractured") {
        Some(ModSource::Fractured)
    } else if low.contains("crafted") {
        Some(ModSource::Crafted)
    } else {
        None
    }
}

/// Is this an informational line rather than a mod?
fn is_info_line(t: &str) -> bool {
    const PREFIXES: [&str; 16] = [
        "Item Class:",
        "Rarity:",
        "Quality:",
        "Level:",
        "Requires:",
        "Sockets:",
        "Stack Size:",
        "Item Level:",
        "Waystone Tier:",
        "Map Tier:",
        "Area Level:",
        "Note:",
        "Price:",
        "Gem Level:",
        "Corrupted",
        "Unidentified",
    ];
    if PREFIXES.iter().any(|p| t.starts_with(p)) {
        return true;
    }
    // Extra fields such as "Limited to: 1" or "Radius: Medium".
    if let Some((left, _)) = t.split_once(": ") {
        return left.len() <= 18 && left.chars().next().is_some_and(|c| c.is_uppercase());
    }
    false
}

/// Parses clipboard text. Pass the item class when it is already known;
/// otherwise start with `Other` and re-run once the base type is available.
pub fn parse(text: &str, index: &Index, class: ItemClass) -> Item {
    let blocks = blocks(text);

    let mut rarity = Rarity::Unknown;
    let mut name = String::new();
    let mut base = String::new();
    let mut has_item_class = false;
    let mut start = 0;

    // Header block: "Item Class:", "Rarity:", then name and base type.
    if let Some(first) = blocks.first() {
        let mut rest: Vec<&String> = Vec::new();
        for line in first {
            if let Some(v) = line.strip_prefix("Rarity:") {
                rarity = Rarity::parse(v);
            } else if line.strip_prefix("Item Class:").is_some() {
                has_item_class = true;
            } else {
                rest.push(line);
            }
        }
        // Remaining lines: one line means base only (normal item),
        // two or more mean name plus base.
        match rest.len() {
            0 => {}
            1 => base = rest[0].clone(),
            _ => {
                name = rest[0].clone();
                base = rest[1].clone();
            }
        }
        start = 1;
    }

    let mut mods: Vec<ModLine> = Vec::new();
    let mut source = ModSource::Explicit;

    for block in blocks.iter().skip(start) {
        // A heading line switches the source; the remaining lines are mods.
        let mut lines: &[String] = block;
        if let Some(first) = block.first() {
            if let Some(s) = heading_source(first) {
                source = s;
                lines = &block[1..];
            }
        }
        // An information block is not a mod block.
        if lines.first().is_some_and(|s| is_info_line(s)) {
            continue;
        }
        for line in lines {
            if is_info_line(line) {
                continue;
            }
            if let Some(s) = heading_source(line) {
                source = s;
                continue;
            }
            let hit = index.lookup(line, source.preference(), class.uses_local());
            mods.push(ModLine {
                text: line.clone(),
                source,
                hit,
            });
        }
    }

    let unmatched = mods.iter().filter(|m| m.hit.is_none()).count();
    Item {
        rarity,
        class,
        name,
        base,
        mods,
        unmatched,
        has_item_class,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // NOTE: The clipboard text below is SYNTHETIC. It exists to exercise the
    // parsing logic (block splitting, heading detection, info-line filtering).
    // Correctness of the resolved stat ids is measured elsewhere, against real
    // trade data, in `tests/corpus_locks.rs`.

    const SAMPLE: &str = "\
Item Class: Helmets
Rarity: Rare
Glowing Felt Cap
Felt Cap
--------
Quality: +20%
--------
Requires: Level 65, 42 Dex
--------
Sockets: S S
--------
Implicit Modifiers:
+19% increased Rarity of Items found
--------
Explicit Modifiers:
+43 to Evasion Rating
+49 to maximum Life
--------
";

    fn index() -> Index {
        let body = std::fs::read_to_string("tests/corpus/stat-sample.json").unwrap();
        Index::build(&crate::stats::Root::parse(&body).unwrap())
    }

    #[test]
    fn header_block_is_parsed() {
        let it = parse(SAMPLE, &index(), ItemClass::Armour);
        assert_eq!(it.rarity, Rarity::Rare);
        assert_eq!(it.name, "Glowing Felt Cap");
        assert_eq!(it.base, "Felt Cap");
        assert!(it.has_item_class);
    }

    #[test]
    fn info_blocks_are_not_mods() {
        let it = parse(SAMPLE, &index(), ItemClass::Armour);
        // Only 3 mods: 1 implicit plus 2 explicit. Quality, Requires and
        // Sockets are information lines and must not enter the mod list.
        assert_eq!(it.mods.len(), 3, "{:?}", it.mods);
        assert_eq!(it.unmatched, 0);
    }

    #[test]
    fn implicit_block_searches_implicit_category() {
        let it = parse(SAMPLE, &index(), ItemClass::Armour);
        let m = it
            .mods
            .iter()
            .find(|m| m.source == ModSource::Implicit)
            .unwrap();
        assert_eq!(m.hit.as_ref().unwrap().category, "implicit");
    }

    #[test]
    fn normal_item_yields_single_base_line() {
        let m = "\
Item Class: Rings
Rarity: Normal
Iron Ring
--------
";
        let it = parse(m, &index(), ItemClass::Accessory);
        assert_eq!(it.base, "Iron Ring");
        assert_eq!(it.name, "");
    }

    #[test]
    fn empty_text_does_not_panic() {
        let it = parse("", &index(), ItemClass::Other);
        assert_eq!(it.rarity, Rarity::Unknown);
        assert!(it.mods.is_empty());
    }

    #[test]
    fn separator_needs_at_least_four_dashes() {
        assert!(is_separator("--------"));
        assert!(is_separator("----"));
        assert!(!is_separator("---"));
        assert!(!is_separator("-- --"));
    }
}
