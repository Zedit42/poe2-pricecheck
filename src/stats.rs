//! `stats.json` cozumleyicisi ve sayim raporu.
//!
//! Faz 1'deki parser bu dosyadaki template'lere karsi eslesecek. Bu modul
//! simdilik yalnizca dosyanin sekline dair sayim yapar: kac stat var, kaci
//! `(Local)` isaretli, kaci option tutuyor, kaci cok satirli.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Root {
    pub result: Vec<Kategori>,
}

#[derive(Debug, Deserialize)]
pub struct Kategori {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub entries: Vec<Stat>,
}

#[derive(Debug, Deserialize)]
pub struct Stat {
    pub id: String,
    pub text: String,
    #[serde(rename = "type", default)]
    pub tur: String,
    /// Ust kategorinin `id`'si (explicit, implicit, rune, ...). JSON'da yok;
    /// `cozle` sirasinda doldurulur. Arama indeksi ve tercih sirasi bunu kullanir.
    #[serde(skip)]
    pub kategori: String,
}

impl Stat {
    /// PoE2 option mekanizmasi: `id` alaninda `|` ayirici vardir, `text` aynidir.
    /// Ornek: `explicit.stat_2954116742 | 11184` -> "Allocates Zarokh's Gift".
    pub fn option(&self) -> Option<&str> {
        self.id.split_once('|').map(|(_, o)| o)
    }

    /// Ayni satirda birden fazla `#` varsa deger listesi uzundur:
    /// "Adds # to # Physical Damage" -> iki deger.
    pub fn yer_tutucu(&self) -> usize {
        self.text.matches('#').count()
    }

    pub fn local(&self) -> bool {
        self.text.contains("(Local)")
    }

    pub fn cok_satirli(&self) -> bool {
        self.text.contains('\n')
    }
}

impl Root {
    pub fn cozle(body: &str) -> crate::error::Result<Self> {
        let mut root: Root = serde_json::from_str(body)?;
        for k in root.result.iter_mut() {
            let kid = k.id.clone();
            for e in k.entries.iter_mut() {
                e.kategori = kid.clone();
            }
        }
        Ok(root)
    }

    pub fn tum_statlar(&self) -> impl Iterator<Item = &Stat> {
        self.result.iter().flat_map(|k| k.entries.iter())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Sayim {
    pub kategori: usize,
    pub stat: usize,
    pub local: usize,
    pub option: usize,
    pub cok_satirli: usize,
    pub cok_degiskenli: usize,
    pub sabit: usize,
    pub benzersiz_option_temeli: usize,
}

pub fn say(root: &Root) -> Sayim {
    let mut s = Sayim {
        kategori: root.result.len(),
        stat: 0,
        local: 0,
        option: 0,
        cok_satirli: 0,
        cok_degiskenli: 0,
        sabit: 0,
        benzersiz_option_temeli: 0,
    };
    for st in root.tum_statlar() {
        s.stat += 1;
        if st.local() {
            s.local += 1;
        }
        if st.option().is_some() {
            s.option += 1;
        }
        if st.cok_satirli() {
            s.cok_satirli += 1;
        }
        if st.yer_tutucu() > 1 {
            s.cok_degiskenli += 1;
        }
        if st.yer_tutucu() == 0 {
            s.sabit += 1;
        }
    }
    let mut temeller: Vec<&str> = root
        .tum_statlar()
        .filter_map(|x| x.id.split_once('|').map(|(b, _)| b))
        .collect();
    temeller.sort_unstable();
    temeller.dedup();
    s.benzersiz_option_temeli = temeller.len();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ornek() -> Root {
        Root::cozle(
            r##"{"result":[
              {"id":"explicit","label":"Explicit","entries":[
                {"id":"explicit.stat_1","text":"+# to maximum Life","type":"explicit"},
                {"id":"explicit.stat_2","text":"Adds # to # Physical Damage","type":"explicit"},
                {"id":"explicit.stat_3","text":"# to maximum Energy Shield (Local)","type":"explicit"},
                {"id":"explicit.stat_4","text":"Satir bir\nSatir iki","type":"explicit"},
                {"id":"explicit.stat_5|11184","text":"Allocates Zarokh's Gift","type":"explicit"}
              ]},
              {"id":"pseudo","label":"Pseudo","entries":[
                {"id":"pseudo.stat_1","text":"Monsters are Armoured","type":"pseudo"}
              ]}
            ]}"##,
        )
        .unwrap()
    }

    #[test]
    fn sayim_dogru() {
        let s = say(&ornek());
        assert_eq!(s.kategori, 2);
        assert_eq!(s.stat, 6);
        assert_eq!(s.local, 1);
        assert_eq!(s.cok_satirli, 1);
        assert_eq!(s.option, 1);
        assert_eq!(s.cok_degiskenli, 1);
        // "# to maximum Life", "Monsters are Armoured" -> 2 sabit; "Satir.." da sabit
        assert_eq!(s.sabit, 3);
    }

    #[test]
    fn option_ayirici_yalnizca_id_de_aranir() {
        let r = ornek();
        let st = r.tum_statlar().find(|x| x.text.contains("Zarokh")).unwrap();
        assert_eq!(st.option(), Some("11184"));
        // text icinde "|" olsa bile option sayilmaz
        let mut kopya = Stat {
            id: "explicit.stat_9".into(),
            text: "a | b".into(),
            tur: "explicit".into(),
            kategori: "explicit".into(),
        };
        assert_eq!(kopya.option(), None);
        kopya.id = "explicit.stat_9|7".into();
        assert_eq!(kopya.option(), Some("7"));
    }

    #[test]
    fn ayni_temel_id_tek_sayilir() {
        let r = Root::cozle(
            r##"{"result":[{"id":"explicit","entries":[
              {"id":"explicit.stat_1|1","text":"a"},
              {"id":"explicit.stat_1|2","text":"b"},
              {"id":"explicit.stat_2|3","text":"c"}
            ]}]}"##,
        )
        .unwrap();
        let s = say(&r);
        assert_eq!(s.option, 3);
        assert_eq!(s.benzersiz_option_temeli, 2);
    }
}
