//! Pano satirini stats.json template'iyle karsilastirilabilir hale getirir.
//!
//! Iki is yapar:
//!   1. Oyun metnindeki isaretlemeyi temizler: `[Accuracy|Accuracy]` -> `Accuracy`
//!   2. Sayilari `#` yer tutucusuna cevirir: `+68 to maximum Life` -> `+# to maximum Life`
//!
//! Sayi normalizasyonu iki varyant uretir. Olculen sebep: stats.json'da hem
//! `+#% Monster Elemental Resistances` (isaret template'in icinde) hem
//! `# to maximum Life` (isaret yok) bicimi var. Olcum: 276 template `+` ile
//! basliyor, 0 template `-` ile basliyor.

/// `[Display|Real]` -> `Real`, `[Real]` -> `Real`. Kose parantez yoksa metin aynen doner.
///
/// Olculdu (2026-12-06): canli trade yanitlarindaki 105 mod satirinin 90'i
/// kose parantez iceriyor, 64'u `|` iceriyor.
pub fn temizle(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut icerde = false;
    let mut buf = String::new();
    for c in s.chars() {
        match c {
            '[' if !icerde => {
                icerde = true;
                buf.clear();
            }
            ']' if icerde => {
                icerde = false;
                let gercek = buf.rsplit('|').next().unwrap_or(&buf);
                out.push_str(gercek);
            }
            _ if icerde => buf.push(c),
            _ => out.push(c),
        }
    }
    // Kapanmamis kose parantez: ham metni koru (panodan bozuk veri gelebilir).
    if icerde {
        out.push('[');
        out.push_str(&buf);
    }
    out
}

/// Sayilari `#` yapar. `imza = true` ise sayinin onundeki `+`/`-` korunur.
fn sayilari_gizle(s: &str, imza: bool) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let isaret = (c == '-' || c == '+') && i + 1 < b.len() && b[i + 1].is_ascii_digit();
        if c.is_ascii_digit() || isaret {
            let mut j = i;
            if isaret {
                if imza {
                    out.push(c);
                }
                j += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            // Ondalik: "1.5" tek yer tutucu.
            if j + 1 < b.len() && b[j] == '.' && b[j + 1].is_ascii_digit() {
                j += 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
            }
            out.push('#');
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Ayni satir icin denenecek template adaylari. Tekrarlar atilir.
pub fn varyantlar(satir: &str) -> Vec<String> {
    let t = temizle(satir);
    let mut v = vec![sayilari_gizle(&t, true), sayilari_gizle(&t, false)];
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isaretleme_temizlenir() {
        assert_eq!(
            temizle("+74 to [Accuracy|Accuracy] Rating"),
            "+74 to Accuracy Rating"
        );
        assert_eq!(temizle("35% increased [Armour]"), "35% increased Armour");
        assert_eq!(
            temizle("+26% to all [ElementalDamage|Elemental] [Resistances]"),
            "+26% to all Elemental Resistances"
        );
        assert_eq!(temizle("duz metin"), "duz metin");
    }

    #[test]
    fn kapanmamis_kose_parantez_korunur() {
        assert_eq!(temizle("abc [def"), "abc [def");
    }

    #[test]
    fn sayilar_yer_tutucu_olur() {
        assert_eq!(
            sayilari_gizle("+68 to maximum Life", true),
            "+# to maximum Life"
        );
        assert_eq!(
            sayilari_gizle("+68 to maximum Life", false),
            "# to maximum Life"
        );
        assert_eq!(
            sayilari_gizle("12% increased Armour", true),
            "#% increased Armour"
        );
        assert_eq!(
            sayilari_gizle("Adds 5 to 9 Physical Damage", true),
            "Adds # to # Physical Damage"
        );
        assert_eq!(
            sayilari_gizle("1.5% of Life Regenerated", true),
            "#% of Life Regenerated"
        );
        // Tireli degerler: "-10%" tek yer tutucu, isaret ayri sayilmaz.
        assert_eq!(
            sayilari_gizle("-10% to Fire Resistance", false),
            "#% to Fire Resistance"
        );
    }

    #[test]
    fn iki_varyant_uretilir() {
        let v = varyantlar("+74 to [Accuracy|Accuracy] Rating");
        assert_eq!(v, vec!["+# to Accuracy Rating", "# to Accuracy Rating"]);
        // Isaretsiz satirda iki varyant ayni olur, tekrarlar atilir.
        let v2 = varyantlar("12% increased Armour");
        assert_eq!(v2.len(), 1);
    }

    #[test]
    fn cok_satirli_metin_bozulmaz() {
        let v = varyantlar("When a Party Member Casts a Spell, you\nSacrifice 5% of Mana");
        assert!(v[0].contains('\n'), "satir sonu korunmali");
        assert!(v[0].contains("Sacrifice #% of Mana"), "{:?}", v[0]);
    }
}
