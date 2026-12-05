//! stats.json template'lerinden arama indeksi.
//!
//! Anahtar: normalize edilmis template metni (`# to maximum Life`).
//! Deger: o metne karsilik gelen (kategori, stat id) ciftleri. Ayni metin
//! birden fazla kategoride bulunur: olculdu, 8317 entry icinde 1825 metin
//! birden fazla kategoriye sahip. Ornegin `# to maximum Life` hem explicit,
//! hem implicit, hem fractured, hem crafted hem enchant hem rune hem
//! desecrated altinda var. Bu yuzden tercih sirasi sart.

use crate::normalize;
use crate::stats::Root;
use serde::Serialize;

/// Ayni template'e karsilik gelen tek bir stats.json girdisi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Aday {
    pub kategori: String,
    pub stat_id: String,
}

/// Basarili arama sonucu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vurus {
    /// Eslestirilen ham girdi (pano satiri).
    pub satir: String,
    /// Kullanilan normalize edilmis template.
    pub template: String,
    /// Satirdan cikarilan sayilar, soldan saga.
    pub degerler: Vec<f64>,
    /// Secilen girdi.
    pub kategori: String,
    pub stat_id: String,
    /// Bu eslesme ancak `(Local)` eki eklendiginde bulundu.
    pub local: bool,
    /// Ilk eslesen aday disinda kalan ayni-template adaylari (belirsizlik).
    pub alternatifler: usize,
}

#[derive(Debug, Default)]
pub struct Indeks {
    harita: std::collections::HashMap<String, Vec<Aday>>,
    /// `(Local)` ekli template'ler ayri tutulur: ayni metnin global hali de
    /// olabilir, ikisi karistirilmamali.
    local_harita: std::collections::HashMap<String, Vec<Aday>>,
}

const LOCAL_EK: &str = " (Local)";

fn anahtar(t: &str) -> String {
    t.to_string()
}

impl Indeks {
    pub fn kur(root: &Root) -> Indeks {
        let mut ix = Indeks::default();
        for st in root.tum_statlar() {
            // Option girdilerinde `id` icine `|secim` eklenmis. Bir option
            // girdisi secim degeri olmadan aranamaz; yine de temel metni
            // indekse koyuyoruz ki "bu metin var mi" sorusu cevaplanabilsin.
            let aday = Aday {
                kategori: st.kategori.clone(),
                stat_id: st.id.clone(),
            };
            let hedef = if st.local() {
                &mut ix.local_harita
            } else {
                &mut ix.harita
            };
            hedef.entry(anahtar(&st.text)).or_default().push(aday);
        }
        ix
    }

    pub fn template_sayisi(&self) -> usize {
        self.harita.len() + self.local_harita.len()
    }

    pub fn toplam_girdi(&self) -> usize {
        self.harita.values().map(|v| v.len()).sum::<usize>()
            + self.local_harita.values().map(|v| v.len()).sum::<usize>()
    }

    /// Bir pano satirini arar.
    ///
    /// `tercih`: kategori oncelik sirasi, ornegin `["explicit","rune","enchant"]`.
    /// Pano bolumunden turetilir.
    ///
    /// `local_once`: `(Local)` sablonlari once denenmeli mi? Item sinifi
    /// armour veya weapon ise `true` (bkz. `ItemSinifi::local_kullanir`).
    ///
    /// Sira olculmus bir zorunluluk: ayni metnin hem global hem `(Local)`
    /// hali varsa yalnizca biri dogrudur. `Felt Cap` uzerindeki
    /// `+43 to Evasion Rating` icin dogru id `explicit.stat_53045048`
    /// (`(Local)` hali); global hal `explicit.stat_2144192055` yanlis olur.
    /// Bu yuzden armour/weapon'da local once denenir.
    pub fn ara(&self, satir: &str, tercih: &[&str], local_once: bool) -> Option<Vurus> {
        let varyantlar = normalize::varyantlar(satir);
        let degerler = sayilari_al(satir);

        let local_dene = |v: &mut Option<Vurus>| {
            for t in &varyantlar {
                let lt = format!("{t}{LOCAL_EK}");
                if let Some((kategori, stat_id, alternatifler)) =
                    self.sec(&self.local_harita, &lt, tercih)
                {
                    *v = Some(Vurus {
                        satir: satir.to_string(),
                        template: lt,
                        degerler: degerler.clone(),
                        kategori,
                        stat_id,
                        local: true,
                        alternatifler,
                    });
                    return true;
                }
            }
            false
        };
        let global_dene = |v: &mut Option<Vurus>| {
            for t in &varyantlar {
                if let Some((kategori, stat_id, alternatifler)) = self.sec(&self.harita, t, tercih)
                {
                    *v = Some(Vurus {
                        satir: satir.to_string(),
                        template: t.clone(),
                        degerler: degerler.clone(),
                        kategori,
                        stat_id,
                        local: false,
                        alternatifler,
                    });
                    return true;
                }
            }
            false
        };

        let mut sonuc = None;
        if local_once {
            if local_dene(&mut sonuc) {
                return sonuc;
            }
            if global_dene(&mut sonuc) {
                return sonuc;
            }
        } else if global_dene(&mut sonuc) {
            return sonuc;
        }
        None
    }

    fn sec(
        &self,
        h: &std::collections::HashMap<String, Vec<Aday>>,
        t: &str,
        tercih: &[&str],
    ) -> Option<(String, String, usize)> {
        let adaylar = h.get(t)?;
        // Tercih sirasina gore ilk uyan kategoriyi sec.
        for k in tercih {
            if let Some(a) = adaylar.iter().find(|a| a.kategori == *k) {
                return Some((a.kategori.clone(), a.stat_id.clone(), adaylar.len() - 1));
            }
        }
        // Tercih listesinde olmayan kategori: ilk aday, ama "pseudo" asla
        // oncelikli secilmez (pseudo id'ler ayri hesaplanir).
        let a = adaylar.iter().find(|a| a.kategori != "pseudo")?;
        Some((a.kategori.clone(), a.stat_id.clone(), adaylar.len() - 1))
    }
}

/// Satirdaki sayilari soldan saga cikarir. Isaret bilgisi korunur:
/// "-10% to Fire Resistance" -> [-10.0]. Oyunun "reduced" metnini "-10%
/// increased" diye aramak Faz 1'in sonraki adimi; burada yalnizca ham deger.
pub fn sayilari_al(satir: &str) -> Vec<f64> {
    let temiz = normalize::temizle(satir);
    let b: Vec<char> = temiz.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let isaret = (c == '-' || c == '+') && i + 1 < b.len() && b[i + 1].is_ascii_digit();
        if c.is_ascii_digit() || isaret {
            let neg = c == '-';
            let mut j = if isaret { i + 1 } else { i };
            let bas = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == '.' && b[j + 1].is_ascii_digit() {
                j += 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
            }
            let s: String = b[bas..j].iter().collect();
            if let Ok(v) = s.parse::<f64>() {
                out.push(if neg { -v } else { v });
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}
