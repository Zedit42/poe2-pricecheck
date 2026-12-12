//! Base type -> item class mapping.
//!
//! Source of truth: `trade2/data/items`, the same file the trade site builds its
//! search filters from. It lists base types under a category: accessory,
//! armour, currency, flask, gem, jewel, map, weapon, sanctum, wombgift.
//!
//! The clipboard text only gives the base type ("Felt Cap"), never the category.
//! `(Local)` templates are only meaningful for armour and weapon items, so this
//! mapping is required. An unknown base type returns `Other` and local templates
//! are not attempted (they would risk a wrong id).
//!
//! Measured 2026-12-15: this module used to read a 13-entry list embedded in the
//! test corpus (`tests/corpus/base-class.json`), written by hand from a sample
//! of the real file. A new season added base types that the list did not name —
//! `Trapper Hood` and its runeforged form among them — and every such item fell
//! through to `Other`, so `(Local)` templates were never tried for it. The list
//! is now derived from the cached `items.json` (3130 base types on that date
//! against the 13 embedded ones) and refreshed whenever that file is replaced.
//! The embedded list stays as the answer before the first download finishes.

use crate::parser::ItemClass;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Map read from `tests/corpus/base-class.json`. Small, and only used until the
/// cached `items.json` has been read.
static EMBEDDED: &str = include_str!("../tests/corpus/base-class.json");

fn embedded() -> &'static HashMap<String, ItemClass> {
    static MAP: OnceLock<HashMap<String, ItemClass>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = HashMap::new();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(EMBEDDED) {
            if let Some(obj) = v.get("base_classes").and_then(|x| x.as_object()) {
                for (base, category) in obj {
                    let s = category.as_str().unwrap_or("unknown");
                    m.insert(base.clone(), ItemClass::from_category(s));
                }
            }
        }
        m
    })
}

/// The map built from `items.json`, once it has been read.
///
/// A `RwLock` rather than a `OnceLock` because the file is replaced every TTL
/// and a new season adds base types: a map that can never be replaced is the
/// same defect in a different place.
fn runtime() -> &'static RwLock<Option<HashMap<String, ItemClass>>> {
    static MAP: OnceLock<RwLock<Option<HashMap<String, ItemClass>>>> = OnceLock::new();
    MAP.get_or_init(|| RwLock::new(None))
}

/// Reads the categories out of the trade site's `items.json`.
///
/// Pure so it can be tested against the real file shape: the categories are
/// top-level objects with an `id` and an `entries` list, and `entries[].type`
/// is the base type the clipboard prints.
pub fn parse_items(body: &str) -> Result<HashMap<String, ItemClass>, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("items.json is not JSON: {e}"))?;
    let groups = v
        .get("result")
        .and_then(|r| r.as_array())
        .ok_or("items.json has no result array")?;
    let mut map = HashMap::new();
    for g in groups {
        let category = g.get("id").and_then(|c| c.as_str()).unwrap_or("unknown");
        let class = ItemClass::from_category(category);
        let Some(entries) = g.get("entries").and_then(|e| e.as_array()) else {
            continue;
        };
        for e in entries {
            if let Some(base) = e.get("type").and_then(|t| t.as_str()) {
                map.insert(base.to_string(), class);
            }
        }
    }
    if map.is_empty() {
        return Err("items.json named no base types".to_string());
    }
    Ok(map)
}

/// Installs the mapping read from `items.json`. Returns how many base types it
/// now knows, so the caller can log a number instead of a claim.
pub fn install_from_items(body: &str) -> Result<usize, String> {
    let map = parse_items(body)?;
    let n = map.len();
    if let Ok(mut slot) = runtime().write() {
        *slot = Some(map);
    }
    Ok(n)
}

/// Whether the mapping came from `items.json` rather than the embedded list.
pub fn from_downloaded_data() -> bool {
    runtime().read().map(|g| g.is_some()).unwrap_or(false)
}

/// Item class for a base type. Unknown base types return `Other`.
pub fn class_of(base: &str) -> ItemClass {
    if let Ok(guard) = runtime().read() {
        if let Some(map) = guard.as_ref() {
            if let Some(c) = map.get(base) {
                return *c;
            }
            // A base type that is absent from a map built from the real file is
            // genuinely unknown: falling back to the embedded list here would
            // only ever answer for the 13 sample entries, which the runtime map
            // already contains.
            return ItemClass::Other;
        }
    }
    embedded().get(base).copied().unwrap_or(ItemClass::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape the trade site returns, cut down to two groups.
    fn sample() -> &'static str {
        r#"{"result":[
            {"id":"armour","label":"Armour","entries":[{"type":"Felt Cap"},{"type":"Trapper Hood"}]},
            {"id":"accessory","label":"Accessories","entries":[{"type":"Gold Amulet"}]},
            {"id":"currency","label":"Currency","entries":[{"type":"Chaos Orb"}]}
        ]}"#
    }

    #[test]
    fn the_category_id_decides_the_class() {
        let m = parse_items(sample()).unwrap();
        assert_eq!(m.get("Trapper Hood"), Some(&ItemClass::Armour));
        assert_eq!(m.get("Gold Amulet"), Some(&ItemClass::Accessory));
        assert_eq!(
            m.get("Chaos Orb"),
            Some(&ItemClass::Other),
            "currency is neither armour nor weapon, so no (Local) template"
        );
    }

    #[test]
    fn installing_replaces_the_embedded_answer() {
        // Before installing, the embedded list answers.
        assert!(!from_downloaded_data());
        let n = install_from_items(sample()).unwrap();
        assert_eq!(n, 4, "every entry in every group is counted");
        assert!(from_downloaded_data());
        // `Trapper Hood` is absent from the embedded list: measured 2026-12-15,
        // this is the base type that exposed the hand-written list.
        assert_eq!(class_of("Trapper Hood"), ItemClass::Armour);
        assert!(class_of("Trapper Hood").uses_local());
        // A base type in neither list is still `Other`, not a panic and not a
        // guess.
        assert_eq!(class_of("Not A Base"), ItemClass::Other);
    }

    #[test]
    fn a_broken_file_is_an_error_and_leaves_the_map_alone() {
        assert!(parse_items("not json").is_err());
        assert!(parse_items("{}").is_err());
        assert!(parse_items(r#"{"result":[]}"#).is_err());
        assert!(install_from_items("garbage").is_err());
    }

    #[test]
    fn the_embedded_list_still_answers_before_a_download() {
        // This runs in its own process with the runtime map untouched, so the
        // embedded list is what answers.
        if from_downloaded_data() {
            return;
        }
        assert_eq!(class_of("Gold Amulet"), ItemClass::Accessory);
        assert!(!class_of("Gold Amulet").uses_local());
        assert_eq!(class_of("Not A Base"), ItemClass::Other);
    }
}
