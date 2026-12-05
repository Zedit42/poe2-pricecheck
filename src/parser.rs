//! Turns clipboard text into an item: header, rarity, base type, mod lines.
//!
//! **STATUS: MEASURED** against nine real advanced-format Ctrl+Alt+C samples
//! (`tests/corpus/clipboard/`, 2026-12-07). Measured result: 62 of 62 mod lines
//! resolve to a stats.json id (`tests/clipboard_corpus.rs`). The block
//! structure below is taken from those samples, not inferred:
//!
//! * Header block: `Item Class:` / `Rarity:` / name / base type.
//! * Each mod is preceded by a brace block on the line above it:
//!   `{ Prefix Modifier "Annealed" (Tier: 4) — Damage, Physical, Attack }`.
//!   There is no `Implicit Modifiers:` section heading, unlike PoE1.
//! * Rune mods carry no brace block; the marker is the `(rune)` suffix.
//! * `— Unscalable Value` marks a mod whose text is a name, not a number.
//! * Unique items have a flavour-text block: plain lines, no brace block.
//! * `Corrupted` / `Twice Corrupted` are single trailing lines.
//! * Information blocks carry a `Key: value` prefix and `(augmented)` markers.
//!
//! The only claim still measured elsewhere is the stat-id resolution itself:
//! `tests/corpus_locks.rs` (real trade data) and `tests/clipboard_corpus.rs`
//! (these nine samples).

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
    pub fn as_str(self) -> &'static str {
        match self {
            Rarity::Normal => "Normal",
            Rarity::Magic => "Magic",
            Rarity::Rare => "Rare",
            Rarity::Unique => "Unique",
            Rarity::Currency => "Currency",
            Rarity::Unknown => "Unknown",
        }
    }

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
/// Measured (2026-12-06, trade2/data/items): the corpus base types map as
/// Leatherbound Hood -> armour, Siege Crossbow -> weapon, Linen Belt ->
/// accessory. The class is not printed in any usable form: `Item Class:
/// Helmets` is a slot name, not a trade category, so the mapping goes through
/// the base type.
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

    pub fn as_str(self) -> &'static str {
        match self {
            ItemClass::Armour => "armour",
            ItemClass::Weapon => "weapon",
            ItemClass::Accessory => "accessory",
            ItemClass::Other => "other",
        }
    }
}

/// Where a mod line came from, read from the brace header above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ModSource {
    Implicit,
    Explicit,
    Unique,
    Rune,
    Enchant,
    Desecrated,
    Fractured,
    Crafted,
    Corruption,
    Enhancement,
}

impl ModSource {
    /// Category preference order, most likely first.
    pub fn preference(self) -> &'static [&'static str] {
        match self {
            ModSource::Implicit => &["implicit"],
            ModSource::Explicit => &["explicit", "fractured", "crafted", "desecrated"],
            ModSource::Unique => &["explicit", "desecrated", "fractured", "crafted"],
            ModSource::Rune => &["rune", "augment", "explicit"],
            ModSource::Enchant => &["enchant", "explicit"],
            ModSource::Desecrated => &["desecrated", "explicit"],
            ModSource::Fractured => &["fractured", "explicit"],
            ModSource::Crafted => &["crafted", "explicit"],
            ModSource::Corruption => &["implicit", "explicit", "rune"],
            ModSource::Enhancement => &["enchant", "explicit"],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ModSource::Implicit => "implicit",
            ModSource::Explicit => "explicit",
            ModSource::Unique => "unique",
            ModSource::Rune => "rune",
            ModSource::Enchant => "enchant",
            ModSource::Desecrated => "desecrated",
            ModSource::Fractured => "fractured",
            ModSource::Crafted => "crafted",
            ModSource::Corruption => "corruption",
            ModSource::Enhancement => "enhancement",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModLine {
    /// The line as printed, range stripped of nothing: kept verbatim for the
    /// report. Lookup uses the normalized form.
    pub text: String,
    pub source: ModSource,
    /// Tier from `(Tier: N)` in the header, when present.
    pub tier: Option<u32>,
    /// `— Unscalable Value` was appended.
    pub unscalable: bool,
    pub hit: Option<Hit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub rarity: Rarity,
    /// Slot name as printed, e.g. `Crossbows`.
    pub item_class_label: String,
    pub class: ItemClass,
    pub name: String,
    pub base: String,
    pub mods: Vec<ModLine>,
    /// Information lines that were recognised and skipped.
    pub info_lines: Vec<String>,
    /// Flavour-text lines of a unique (not mods, not information).
    pub flavour: Vec<String>,
    /// `Corrupted` / `Twice Corrupted` / `Unidentified`.
    pub flags: Vec<String>,
    pub unmatched: usize,
    /// Did the clipboard text contain an `Item Class:` line?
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

/// A brace header, e.g. `{ Prefix Modifier "Cruel" (Tier: 3) — Damage }`.
fn is_mod_header(t: &str) -> bool {
    t.starts_with('{') && t.ends_with('}')
}

/// Source and tier from a brace header.
fn header_source(t: &str) -> (ModSource, Option<u32>) {
    let low = t.to_ascii_lowercase();
    let source = if low.contains("desecrated") {
        ModSource::Desecrated
    } else if low.contains("corruption") {
        ModSource::Corruption
    } else if low.contains("fractured") {
        ModSource::Fractured
    } else if low.contains("crafted") {
        ModSource::Crafted
    } else if low.contains("implicit") {
        ModSource::Implicit
    } else if low.contains("unique modifier") {
        ModSource::Unique
    } else if low.contains("rune") {
        ModSource::Rune
    } else if low.contains("enchant") {
        ModSource::Enchant
    } else if low.contains("enhancement") {
        ModSource::Enhancement
    } else {
        ModSource::Explicit
    };
    let tier = low.find("(tier:").and_then(|i| {
        let rest = &low[i + 6..];
        let end = rest.find(')')?;
        rest[..end].trim().parse::<u32>().ok()
    });
    (source, tier)
}

/// Is this a `Key: value` information line rather than a mod?
///
/// Measured form the corpus: `Quality: +20% (augmented)`,
/// `Physical Damage: 161-474 (augmented)`, `Requires: Level 79, 57 Str`,
/// `Sockets: S S`, `Item Level: 79`.
///
/// A mod line never contains `: ` with a capitalised short key, and the
/// corpus has no template that ends with a period, so the flavour-text filter
/// below is safe.
fn is_info_line(t: &str) -> bool {
    if let Some((left, _)) = t.split_once(": ") {
        let ok = left.len() <= 20
            && left.chars().next().is_some_and(|c| c.is_uppercase())
            && !left.ends_with('.');
        if ok {
            return true;
        }
    }
    false
}

/// Single-line status flags.
fn is_flag(t: &str) -> bool {
    matches!(
        t,
        "Corrupted" | "Twice Corrupted" | "Unidentified" | "Mirrored"
    )
}

/// Parses clipboard text. Pass the item class when it is already known;
/// otherwise start with `Other` and re-run once the base type is available.
pub fn parse(text: &str, index: &Index, class: ItemClass) -> Item {
    let blocks = blocks(text);

    let mut rarity = Rarity::Unknown;
    let mut name = String::new();
    let mut base = String::new();
    let mut label = String::new();
    let mut has_item_class = false;
    let mut start = 0;

    if let Some(first) = blocks.first() {
        let mut rest: Vec<&String> = Vec::new();
        for line in first {
            if let Some(v) = line.strip_prefix("Rarity:") {
                rarity = Rarity::parse(v);
            } else if let Some(v) = line.strip_prefix("Item Class:") {
                has_item_class = true;
                label = v.trim().to_string();
            } else {
                rest.push(line);
            }
        }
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
    let mut info_lines: Vec<String> = Vec::new();
    let mut flavour: Vec<String> = Vec::new();
    let mut flags: Vec<String> = Vec::new();

    for block in blocks.iter().skip(start) {
        // Current header state within this block.
        let mut source: Option<ModSource> = None;
        let mut tier: Option<u32> = None;
        let mut saw_header = false;

        for line in block {
            if is_mod_header(line) {
                let (s, t) = header_source(line);
                source = Some(s);
                tier = t;
                saw_header = true;
                continue;
            }
            if is_info_line(line) {
                info_lines.push(line.clone());
                continue;
            }
            if is_flag(line) {
                flags.push(line.clone());
                continue;
            }
            let unscalable = line.ends_with("— Unscalable Value");
            let src = match source {
                Some(s) => s,
                None => {
                    // No header above this line. Either a rune mod with the
                    // `(rune)` suffix, or flavour text.
                    if line.ends_with("(rune)") {
                        ModSource::Rune
                    } else if !saw_header {
                        // Flavour text of a unique, or a status line.
                        flavour.push(line.clone());
                        continue;
                    } else {
                        ModSource::Explicit
                    }
                }
            };
            // The game appends `— Unscalable Value` to mods whose text is a
            // name rather than a number ("Iron Grip"). Strip it before lookup;
            // stats.json carries the bare name as its own template.
            let lookup_text = line
                .strip_suffix("\u{2014} Unscalable Value")
                .unwrap_or(line)
                .trim_end_matches("(rune)")
                .trim();
            let hit = index.lookup(lookup_text, src.preference(), class.uses_local());
            mods.push(ModLine {
                text: line.clone(),
                source: src,
                tier,
                unscalable,
                hit,
            });
        }
    }

    let unmatched = mods.iter().filter(|m| m.hit.is_none()).count();
    Item {
        rarity,
        item_class_label: label,
        class,
        name,
        base,
        mods,
        info_lines,
        flavour,
        flags,
        unmatched,
        has_item_class,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        let body = std::fs::read_to_string("tests/corpus/stat-sample.json").unwrap();
        Index::build(&crate::stats::Root::parse(&body).unwrap())
    }

    /// One verbatim sample from `tests/corpus/clipboard/`, inlined so the
    /// structural assertions below run without touching the file system.
    const SAMPLE: &str = "\
Item Class: Amulets
Rarity: Rare
Agony Pendant
Lapis Amulet
--------
Requires: Level 60
--------
Item Level: 81
--------
{ Enhancement }
Allocates Heavy Frost — Unscalable Value
--------
{ Implicit Modifier — Attribute }
+13(10-15) to Intelligence
--------
{ Prefix Modifier \"Focused\" (Tier: 6) — Attack }
+71(61-84) to Accuracy Rating
{ Suffix Modifier \"of Stitching\" (Tier: 3) — Life }
16(16-18)% of Damage taken Recouped as Life
";

    #[test]
    fn header_block_is_parsed() {
        let it = parse(SAMPLE, &index(), ItemClass::Accessory);
        assert_eq!(it.rarity, Rarity::Rare);
        assert_eq!(it.item_class_label, "Amulets");
        assert_eq!(it.name, "Agony Pendant");
        assert_eq!(it.base, "Lapis Amulet");
        assert!(it.has_item_class);
    }

    #[test]
    fn info_blocks_are_not_mods() {
        let it = parse(SAMPLE, &index(), ItemClass::Accessory);
        assert_eq!(it.mods.len(), 4, "{:?}", it.mods);
        assert_eq!(it.info_lines.len(), 2);
    }

    #[test]
    fn brace_header_sets_source_and_tier() {
        let it = parse(SAMPLE, &index(), ItemClass::Accessory);
        assert_eq!(it.mods[0].source, ModSource::Enhancement);
        assert_eq!(it.mods[1].source, ModSource::Implicit);
        assert_eq!(it.mods[2].source, ModSource::Explicit);
        assert_eq!(it.mods[2].tier, Some(6));
        assert_eq!(it.mods[3].tier, Some(3));
    }

    #[test]
    fn unscalable_marker_is_recognised() {
        let it = parse(SAMPLE, &index(), ItemClass::Accessory);
        assert!(it.mods[0].unscalable);
        assert!(!it.mods[2].unscalable);
    }

    #[test]
    fn flavour_text_is_kept_apart() {
        let s = "\
Item Class: Body Armours
Rarity: Unique
Irongrasp
Vagabond Armour
--------
{ Unique Modifier — Attribute }
+26(20-30) to Strength
--------
A power unknown aids your own.
";
        let it = parse(s, &index(), ItemClass::Armour);
        assert_eq!(it.mods.len(), 1);
        assert_eq!(it.flavour, vec!["A power unknown aids your own."]);
    }

    #[test]
    fn corruption_flag_is_kept() {
        let s = "\
Item Class: Rings
Rarity: Rare
Armageddon Hold
Ruby Ring
--------
{ Implicit Modifier — Attribute }
+14(10-15) to Strength
--------
Twice Corrupted
";
        let it = parse(s, &index(), ItemClass::Accessory);
        assert_eq!(it.flags, vec!["Twice Corrupted"]);
        assert_eq!(it.mods.len(), 1);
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
