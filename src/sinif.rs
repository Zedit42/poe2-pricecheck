//! Base type -> item sinifi eslemesi.
//!
//! Kaynak: `trade2/data/items` (olculdu, 2026-12-06). Dosya base type'lari
//! kategori altinda listeler: accessory, armour, currency, flask, gem,
//! jewel, map, weapon, sanctum, wombgift.
//!
//! Pano metni yalnizca base type'i verir ("Felt Cap"), kategoriyi vermez.
//! `(Local)` sablonlari yalnizca armour ve weapon'da anlamli oldugu icin bu
//! esleme zorunlu. Eslesmeyen base type `Diger` doner ve local sablonlar
//! denenmez (yanlis id riski).

use crate::parser::ItemSinifi;
use std::collections::HashMap;
use std::sync::OnceLock;

/// `tests/corpus/base-sinif.json` icinden okunan harita. Korpus kucuk
/// oldugu icin gomulu; tam esleme icin `items.json` onbellegi kullanilacak.
static GOMULU: &str = include_str!("../tests/corpus/base-sinif.json");

fn harita() -> &'static HashMap<String, ItemSinifi> {
    static H: OnceLock<HashMap<String, ItemSinifi>> = OnceLock::new();
    H.get_or_init(|| {
        let mut m = HashMap::new();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(GOMULU) {
            if let Some(obj) = v.get("base_sinif").and_then(|x| x.as_object()) {
                for (k, val) in obj {
                    let s = val.as_str().unwrap_or("bilinmiyor");
                    m.insert(k.clone(), ItemSinifi::from_kategori(s));
                }
            }
        }
        m
    })
}

/// Base type'a gore sinif. Bilinmeyen base type `Diger` doner.
pub fn base_sinifi(base: &str) -> ItemSinifi {
    harita().get(base).copied().unwrap_or(ItemSinifi::Diger)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armour_ve_weapon_local_kullanir() {
        assert_eq!(base_sinifi("Felt Cap"), ItemSinifi::Armour);
        assert!(base_sinifi("Felt Cap").local_kullanir());
        assert_eq!(base_sinifi("Crude Bow"), ItemSinifi::Weapon);
        assert!(base_sinifi("Crude Bow").local_kullanir());
    }

    #[test]
    fn accessory_local_kullanmaz() {
        assert_eq!(base_sinifi("Gold Amulet"), ItemSinifi::Accessory);
        assert!(!base_sinifi("Gold Amulet").local_kullanir());
    }

    #[test]
    fn bilinmeyen_base_diger_doner() {
        assert_eq!(base_sinifi("Olmayan Base"), ItemSinifi::Diger);
        assert!(!base_sinifi("Olmayan Base").local_kullanir());
    }
}
