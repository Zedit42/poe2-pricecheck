//! Pano metnini item'a cevirir: baslik blogu, rarity, base type, modlar.
//!
//! **DURUM: BEKLENTI.** Gercek Ctrl+Alt+C pano ornegi elde yok. Asagidaki
//! blok yapisi PoE1 pano biciminden ve trade2 veri alanlarindan cikarilmis
//! bir beklentidir, olculmus degil. Gercek ornekler `tests/corpus/panolar/`
//! altina geldiginde bu dosya o veriye gore duzeltilecek ve testler
//! gercek metinle kosulacak. OLCULMUS olan tek sey mod satirlarinin
//! normalize edilip stats.json'da bulunmasi: `tests/corpus_kilit.rs`.

use crate::index::{Indeks, Vurus};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Currency,
    Bilinmiyor,
}

impl Rarity {
    pub fn ayristir(s: &str) -> Rarity {
        match s.trim() {
            "Normal" => Rarity::Normal,
            "Magic" => Rarity::Magic,
            "Rare" => Rarity::Rare,
            "Unique" => Rarity::Unique,
            "Currency" => Rarity::Currency,
            _ => Rarity::Bilinmiyor,
        }
    }
}

/// Item sinifi. `(Local)` sablonlari yalnizca armour ve weapon'da anlamli.
///
/// Olculdu (2026-12-06, trade2/data/items): korpus base type'lari
/// Felt Cap -> armour, Crude Bow -> weapon, Gold Amulet -> accessory,
/// Waystone (Tier 1) -> map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ItemSinifi {
    Armour,
    Weapon,
    Accessory,
    Diger,
}

impl ItemSinifi {
    pub fn local_kullanir(self) -> bool {
        matches!(self, ItemSinifi::Armour | ItemSinifi::Weapon)
    }

    pub fn from_kategori(k: &str) -> ItemSinifi {
        match k {
            "armour" => ItemSinifi::Armour,
            "weapon" => ItemSinifi::Weapon,
            "accessory" => ItemSinifi::Accessory,
            _ => ItemSinifi::Diger,
        }
    }
}

/// Bir mod satirinin kaynagi; arama tercih sirasini belirler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ModKaynagi {
    Implicit,
    Explicit,
    Rune,
    Enchant,
    Desecrated,
    Fractured,
    Crafted,
}

impl ModKaynagi {
    /// Kategori tercih sirasi, en olasidan baslar.
    pub fn tercih(self) -> &'static [&'static str] {
        match self {
            ModKaynagi::Implicit => &["implicit"],
            ModKaynagi::Explicit => &["explicit", "fractured", "crafted", "desecrated"],
            ModKaynagi::Rune => &["rune", "augment"],
            ModKaynagi::Enchant => &["enchant"],
            ModKaynagi::Desecrated => &["desecrated", "explicit"],
            ModKaynagi::Fractured => &["fractured", "explicit"],
            ModKaynagi::Crafted => &["crafted", "explicit"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModSatiri {
    pub metin: String,
    pub kaynak: ModKaynagi,
    pub vurus: Option<Vurus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub rarity: Rarity,
    pub sinif: ItemSinifi,
    pub ad: String,
    pub base: String,
    pub modlar: Vec<ModSatiri>,
    pub eslesmeyen: usize,
    /// Pano metninde `Item Class:` satiri var miydi? Yoksa sinif base type'tan
    /// tahmin edildi (`sinif::base_sinifi`).
    pub item_class_var: bool,
}

/// Ayirici satir: 4 veya daha fazla tireden olusur.
fn ayirici(t: &str) -> bool {
    t.len() >= 4 && t.chars().all(|c| c == '-')
}

/// Metni ayirici satirlara gore bloklara boler. Bos satirlar atilir.
fn bloklar(metin: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut anlik: Vec<String> = Vec::new();
    for ham in metin.split('\n') {
        let t = ham.trim_end_matches('\r').trim();
        if ayirici(t) {
            if !anlik.is_empty() {
                out.push(std::mem::take(&mut anlik));
            }
            continue;
        }
        if t.is_empty() {
            continue;
        }
        anlik.push(t.to_string());
    }
    if !anlik.is_empty() {
        out.push(anlik);
    }
    out
}

/// Bolum basligini kaynaga cevirir. Baslik degilse `None`.
///
/// Baslik bicimi: iki nokta ile biter. Ornek (beklenti):
/// "Implicit Modifiers:", "Runes:", "Desecrated Modifiers:".
fn baslik_kaynagi(t: &str) -> Option<ModKaynagi> {
    if !t.ends_with(':') || t.len() > 40 || t.contains(", ") {
        return None;
    }
    let low = t.trim_end_matches(':').to_ascii_lowercase();
    if low.contains("implicit") {
        Some(ModKaynagi::Implicit)
    } else if low.contains("explicit") {
        Some(ModKaynagi::Explicit)
    } else if low.contains("rune") || low.contains("augment") {
        Some(ModKaynagi::Rune)
    } else if low.contains("enchant") {
        Some(ModKaynagi::Enchant)
    } else if low.contains("desecrated") {
        Some(ModKaynagi::Desecrated)
    } else if low.contains("fractured") {
        Some(ModKaynagi::Fractured)
    } else if low.contains("crafted") {
        Some(ModKaynagi::Crafted)
    } else {
        None
    }
}

/// Bilgi satiri mi? Mod degil, item ozelligi.
fn bilgi_satiri(t: &str) -> bool {
    const ONEKLER: [&str; 16] = [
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
    if ONEKLER.iter().any(|p| t.starts_with(p)) {
        return true;
    }
    // "Limited to: 1", "Radius: Medium" gibi ek alanlar
    if let Some((sol, _)) = t.split_once(": ") {
        return sol.len() <= 18 && sol.chars().next().is_some_and(|c| c.is_uppercase());
    }
    false
}

/// Pano metnini ayristirir. `sinif_override` verilirse `Item Class:` satiri
/// yerine o kullanilir; verilmezse `Diger` ile baslanir ve cagiran
/// `sinif::base_sinifi` ile ikinci gecis yapar.
pub fn ayristir(metin: &str, indeks: &Indeks, sinif: ItemSinifi) -> Item {
    let bloklar = bloklar(metin);

    let mut rarity = Rarity::Bilinmiyor;
    let mut ad = String::new();
    let mut base = String::new();
    let mut item_class_var = false;
    let mut baslangic = 0;

    // Baslik blogu: "Item Class:", "Rarity:", ardindan ad ve base.
    if let Some(ilk) = bloklar.first() {
        let mut kalan: Vec<&String> = Vec::new();
        for s in ilk {
            if let Some(v) = s.strip_prefix("Rarity:") {
                rarity = Rarity::ayristir(v);
            } else if let Some(v) = s.strip_prefix("Item Class:") {
                item_class_var = true;
                let _ = v;
            } else {
                kalan.push(s);
            }
        }
        // Kalan satirlar: 1 satir -> yalnizca base (Normal item),
        // 2+ satir -> ad + base.
        match kalan.len() {
            0 => {}
            1 => base = kalan[0].clone(),
            _ => {
                ad = kalan[0].clone();
                base = kalan[1].clone();
            }
        }
        baslangic = 1;
    }

    let mut modlar: Vec<ModSatiri> = Vec::new();
    let mut kaynak = ModKaynagi::Explicit;

    for blok in bloklar.iter().skip(baslangic) {
        // Blok basligiyla basliyorsa kaynak degisir, kalan satirlar moddur.
        let mut satirlar: &[String] = blok;
        if let Some(ilk) = blok.first() {
            if let Some(k) = baslik_kaynagi(ilk) {
                kaynak = k;
                satirlar = &blok[1..];
            }
        }
        // Bilgi blogu ise mod degildir.
        if satirlar.first().is_some_and(|s| bilgi_satiri(s)) {
            continue;
        }
        for s in satirlar {
            if bilgi_satiri(s) {
                continue;
            }
            if let Some(k) = baslik_kaynagi(s) {
                kaynak = k;
                continue;
            }
            let vurus = indeks.ara(s, kaynak.tercih(), sinif.local_kullanir());
            modlar.push(ModSatiri {
                metin: s.clone(),
                kaynak,
                vurus,
            });
        }
    }

    // Base type'tan sinif tahmini (cagiran override vermediyse).
    let son_sinif = sinif;

    let eslesmeyen = modlar.iter().filter(|m| m.vurus.is_none()).count();
    Item {
        rarity,
        sinif: son_sinif,
        ad,
        base,
        modlar,
        eslesmeyen,
        item_class_var,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // NOT: Bu bolumdeki pano metinleri SENTETIK. Amac ayristirma
    // mantigini (blok bolme, baslik tanima, bilgi satiri eleme) test etmek.
    // Gercek pano metni gelene kadar cozulen stat id'lerinin dogrulugu
    // `tests/corpus_kilit.rs` ile olculmus trade verisi uzerinden sinanir.

    const SMS: &str = "\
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

    fn ix() -> Indeks {
        let body = std::fs::read_to_string("tests/corpus/stat-ornek.json").unwrap();
        Indeks::kur(&crate::stats::Root::cozle(&body).unwrap())
    }

    #[test]
    fn baslik_blogu_cozulur() {
        let it = ayristir(SMS, &ix(), ItemSinifi::Armour);
        assert_eq!(it.rarity, Rarity::Rare);
        assert_eq!(it.ad, "Glowing Felt Cap");
        assert_eq!(it.base, "Felt Cap");
        assert!(it.item_class_var);
    }

    #[test]
    fn bilgi_bloklari_mod_sayilmaz() {
        let it = ayristir(SMS, &ix(), ItemSinifi::Armour);
        // Yalnizca 3 mod: implicit 1 + explicit 2. Quality/Requires/Sockets
        // bilgi satiri, mod listesine girmemeli.
        assert_eq!(it.modlar.len(), 3, "{:?}", it.modlar);
        assert_eq!(it.eslesmeyen, 0);
    }

    #[test]
    fn implicit_blogu_implicit_kategorisinde_aranir() {
        let it = ayristir(SMS, &ix(), ItemSinifi::Armour);
        let m = it
            .modlar
            .iter()
            .find(|m| m.kaynak == ModKaynagi::Implicit)
            .unwrap();
        assert_eq!(m.vurus.as_ref().unwrap().kategori, "implicit");
    }

    #[test]
    fn normal_item_tek_satir_base_verir() {
        let m = "\
Item Class: Rings
Rarity: Normal
Iron Ring
--------
";
        let it = ayristir(m, &ix(), ItemSinifi::Accessory);
        assert_eq!(it.base, "Iron Ring");
        assert_eq!(it.ad, "");
    }

    #[test]
    fn bos_metin_panik_yapmaz() {
        let it = ayristir("", &ix(), ItemSinifi::Diger);
        assert_eq!(it.rarity, Rarity::Bilinmiyor);
        assert!(it.modlar.is_empty());
    }

    #[test]
    fn ayirici_en_az_dort_tire() {
        assert!(ayirici("--------"));
        assert!(ayirici("----"));
        assert!(!ayirici("---"));
        assert!(!ayirici("-- --"));
    }
}
