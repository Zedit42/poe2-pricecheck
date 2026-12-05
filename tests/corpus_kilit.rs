//! Gercek trade2 yanitlarindan alinan mod satirlarina karsi arama kilidi.
//!
//! Korpus olculmus veridir: 2026-12-06'da `/api/trade2/fetch` yanitlarindan
//! cikarilmis 89 benzersiz (description, hash) cifti. Uydurma satir yok.
//!
//! Buradaki her test, "pano metnini normalize edip stats.json'da bulma"
//! isleminin gercek veride kac maddeyi tuttugunu olcer.

use poe2_pricecheck_lib::index::Indeks;
use poe2_pricecheck_lib::normalize;
use poe2_pricecheck_lib::parser::ItemSinifi;
use poe2_pricecheck_lib::stats::Root;

const STAT_DOSYA: &str = "tests/corpus/stat-ornek.json";
const MOD_DOSYA: &str = "tests/corpus/trade-mods.json";

fn indeks() -> Indeks {
    let body = std::fs::read_to_string(STAT_DOSYA).expect("korpus: stat-ornek.json");
    let root = Root::cozle(&body).expect("korpus ayrisir");
    Indeks::kur(&root)
}

#[derive(Debug)]
struct Mod {
    description: String,
    hash: String,
    blok: String,
    base: String,
}

fn modlar() -> Vec<Mod> {
    let body = std::fs::read_to_string(MOD_DOSYA).expect("korpus: trade-mods.json");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    v["modlar"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| Mod {
            description: m["description"].as_str().unwrap().to_string(),
            hash: m["hash"].as_str().unwrap().to_string(),
            blok: m["blok"].as_str().unwrap().to_string(),
            base: m["baseType"].as_str().unwrap_or("").to_string(),
        })
        .collect()
}

/// Korpus base type'larinin sinifi: trade2/data/items olcumunden.
fn sinif(base: &str) -> ItemSinifi {
    match base {
        "Felt Cap" => ItemSinifi::Armour,
        "Crude Bow" => ItemSinifi::Weapon,
        "Gold Amulet" => ItemSinifi::Accessory,
        "Waystone (Tier 1)" => ItemSinifi::Diger,
        _ => ItemSinifi::Diger,
    }
}

fn blok_tercihi(blok: &str) -> &'static [&'static str] {
    match blok {
        "implicitMods" => &["implicit"],
        "runeMods" => &["rune"],
        "enchantMods" => &["enchant"],
        "desecratedMods" => &["desecrated"],
        _ => &["explicit", "fractured", "crafted"],
    }
}

/// KILIT: korpustaki her mod satiri dogru stat id'ye cozulur.
#[test]
fn korpustaki_tum_modlar_dogru_id_verir() {
    let ix = indeks();
    let modlar = modlar();
    assert!(modlar.len() >= 85, "korpus kucuk: {}", modlar.len());

    let mut hatalar = Vec::new();
    for m in &modlar {
        match ix.ara(
            &m.description,
            blok_tercihi(&m.blok),
            sinif(&m.base).local_kullanir(),
        ) {
            Some(v) => {
                // `hash` alani "stat.explicit.stat_123" biciminde; stats id ise
                // "explicit.stat_123". Iki bicim de kabul.
                let beklenen = m.hash.replace("stat.", "");
                if v.stat_id != beklenen && v.stat_id != m.hash {
                    hatalar.push(format!(
                        "{} => bulundu {} (beklenen {})",
                        m.description, v.stat_id, m.hash
                    ));
                }
            }
            None => hatalar.push(format!("{} => ESLESMEDI", m.description)),
        }
    }
    assert!(
        hatalar.is_empty(),
        "{}/{} hata: {:#?}",
        hatalar.len(),
        modlar.len(),
        hatalar
    );
}

/// KILIT: local/global ayrimi zorunlu. `(Local)` eki olmadan bulunamayan
/// satirlar vardir; bu test o kumeyi olcer ve ayrimin kaybolmadigini dogrular.
#[test]
fn local_eki_olmadan_bulunamayan_en_az_bir_satir_var() {
    let ix = indeks();
    let mut local_sayisi = 0;
    for m in modlar() {
        let v = ix.ara(
            &m.description,
            blok_tercihi(&m.blok),
            sinif(&m.base).local_kullanir(),
        );
        if let Some(v) = v {
            if v.local {
                local_sayisi += 1;
            }
        }
    }
    assert!(
        local_sayisi >= 1,
        "korpusta (Local) gerektiren satir yok; ayrim test edilmiyor"
    );
}

/// KILIT: markup temizligi. Kose parantezli satirlarda `|` sol tarafi atilir.
#[test]
fn kose_parantezli_modlar_temizlenir() {
    assert_eq!(
        normalize::temizle("+74 to [Accuracy|Accuracy] Rating"),
        "+74 to Accuracy Rating"
    );
    assert_eq!(
        normalize::temizle("+26% to all [ElementalDamage|Elemental] [Resistances]"),
        "+26% to all Elemental Resistances"
    );
}

/// KILIT: varyant uretimi. Imzali ve imzasiz bicim ayni anda denenir; bu
/// olmadan 105 satirin 11'i kaciyordu (olculdu).
#[test]
fn imza_varyanti_kaybolmaz() {
    let ix = indeks();
    // stats.json'da sablon "+#% Monster Elemental Resistances" biciminde.
    let v = ix
        .ara("+30% Monster Elemental Resistances", &["explicit"], false)
        .expect("imzali sablon bulunmali");
    assert_eq!(v.stat_id, "explicit.stat_1054098949");
    assert_eq!(v.degerler, vec![30.0]);
}

#[test]
fn degerler_isaretli_cikarilir() {
    assert_eq!(
        poe2_pricecheck_lib::index::sayilari_al("+68 to maximum Life"),
        vec![68.0]
    );
    assert_eq!(
        poe2_pricecheck_lib::index::sayilari_al("Adds 5 to 9 Physical Damage"),
        vec![5.0, 9.0]
    );
    assert_eq!(
        poe2_pricecheck_lib::index::sayilari_al("-10% to Fire Resistance"),
        vec![-10.0]
    );
}

#[test]
fn cok_satirli_mod_lookup_tutar() {
    let ix = indeks();
    let satir = "When a Party Member in your Presence Casts a Spell, you\nSacrifice 5% of Mana and they Leech that Mana";
    let v = ix
        .ara(satir, &["explicit"], false)
        .expect("cok satirli sablon");
    assert_eq!(v.stat_id, "explicit.stat_603021645");
    assert_eq!(v.degerler, vec![5.0]);
}

/// OLCUM RAPORU: korpusun tamami icin eslesme orani. Test olarak degil,
/// `cargo test -- --nocapture` ile okunacak sayi olarak duruyor.
#[test]
fn korpus_eslesme_orani_raporu() {
    let ix = indeks();
    let modlar = modlar();
    let mut tutan = 0;
    let mut local = 0;
    for m in &modlar {
        if let Some(v) = ix.ara(
            &m.description,
            blok_tercihi(&m.blok),
            sinif(&m.base).local_kullanir(),
        ) {
            tutan += 1;
            if v.local {
                local += 1;
            }
        }
    }
    println!(
        "KORPUS: {}/{} = {:.1}% · (Local) gerektiren: {} · indeks: {} sablon / {} girdi",
        tutan,
        modlar.len(),
        100.0 * tutan as f64 / modlar.len() as f64,
        local,
        ix.template_sayisi(),
        ix.toplam_girdi()
    );
    assert_eq!(tutan, modlar.len(), "korpusun tamami tutmali");
}
