//! Base type -> item class mapping.
//!
//! Source: `trade2/data/items` (measured, 2026-12-06). That file lists base
//! types under a category: accessory, armour, currency, flask, gem, jewel,
//! map, weapon, sanctum, wombgift.
//!
//! The clipboard text only gives the base type ("Felt Cap"), never the
//! category. `(Local)` templates are only meaningful for armour and weapon
//! items, so this mapping is required. An unknown base type returns `Other`
//! and local templates are not attempted (they would risk a wrong id).

use crate::parser::ItemClass;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Map read from `tests/corpus/base-class.json`. The corpus is small, so it is
/// embedded; the full mapping will come from the cached `items.json`.
static EMBEDDED: &str = include_str!("../tests/corpus/base-class.json");

fn map() -> &'static HashMap<String, ItemClass> {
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

/// Item class for a base type. Unknown base types return `Other`.
pub fn class_of(base: &str) -> ItemClass {
    map().get(base).copied().unwrap_or(ItemClass::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armour_and_weapon_use_local() {
        assert_eq!(class_of("Felt Cap"), ItemClass::Armour);
        assert!(class_of("Felt Cap").uses_local());
        assert_eq!(class_of("Crude Bow"), ItemClass::Weapon);
        assert!(class_of("Crude Bow").uses_local());
    }

    #[test]
    fn accessory_does_not_use_local() {
        assert_eq!(class_of("Gold Amulet"), ItemClass::Accessory);
        assert!(!class_of("Gold Amulet").uses_local());
    }

    #[test]
    fn unknown_base_returns_other() {
        assert_eq!(class_of("Not A Base"), ItemClass::Other);
        assert!(!class_of("Not A Base").uses_local());
    }
}
