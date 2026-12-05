//! `stats.json` parser and counting report.
//!
//! The Phase 1 parser matches clipboard lines against the templates in this
//! file. For now the module only measures the shape of the data: how many
//! stats there are, how many are marked `(Local)`, how many carry an option
//! and how many templates span several lines.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Root {
    pub result: Vec<Category>,
}

#[derive(Debug, Deserialize)]
pub struct Category {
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
    pub kind: String,
    /// Id of the owning category (explicit, implicit, rune, ...). Absent from
    /// the JSON; filled in by `parse`. The lookup index and the preference
    /// order rely on it.
    #[serde(skip)]
    pub category: String,
}

impl Stat {
    /// PoE2 option mechanism: the `id` field carries a `|` separator, the `text`
    /// field stays the same. Example: `explicit.stat_2954116742|11184` ->
    /// "Allocates Zarokh's Gift".
    pub fn option(&self) -> Option<&str> {
        self.id.split_once('|').map(|(_, option)| option)
    }

    /// More than one `#` on the same line means the value list is longer:
    /// "Adds # to # Physical Damage" -> two values.
    pub fn placeholders(&self) -> usize {
        self.text.matches('#').count()
    }

    pub fn local(&self) -> bool {
        self.text.contains("(Local)")
    }

    pub fn multiline(&self) -> bool {
        self.text.contains('\n')
    }
}

impl Root {
    pub fn parse(body: &str) -> crate::error::Result<Self> {
        let mut root: Root = serde_json::from_str(body)?;
        for category in root.result.iter_mut() {
            let id = category.id.clone();
            for entry in category.entries.iter_mut() {
                entry.category = id.clone();
            }
        }
        Ok(root)
    }

    pub fn all_stats(&self) -> impl Iterator<Item = &Stat> {
        self.result.iter().flat_map(|c| c.entries.iter())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Counts {
    pub categories: usize,
    pub stats: usize,
    pub local: usize,
    pub option: usize,
    pub multiline: usize,
    pub multi_value: usize,
    pub constant: usize,
    pub unique_option_bases: usize,
}

pub fn count(root: &Root) -> Counts {
    let mut c = Counts {
        categories: root.result.len(),
        stats: 0,
        local: 0,
        option: 0,
        multiline: 0,
        multi_value: 0,
        constant: 0,
        unique_option_bases: 0,
    };
    for st in root.all_stats() {
        c.stats += 1;
        if st.local() {
            c.local += 1;
        }
        if st.option().is_some() {
            c.option += 1;
        }
        if st.multiline() {
            c.multiline += 1;
        }
        if st.placeholders() > 1 {
            c.multi_value += 1;
        }
        if st.placeholders() == 0 {
            c.constant += 1;
        }
    }
    let mut bases: Vec<&str> = root
        .all_stats()
        .filter_map(|x| x.id.split_once('|').map(|(base, _)| base))
        .collect();
    bases.sort_unstable();
    bases.dedup();
    c.unique_option_bases = bases.len();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Root {
        Root::parse(
            r##"{"result":[
              {"id":"explicit","label":"Explicit","entries":[
                {"id":"explicit.stat_1","text":"+# to maximum Life","type":"explicit"},
                {"id":"explicit.stat_2","text":"Adds # to # Physical Damage","type":"explicit"},
                {"id":"explicit.stat_3","text":"# to maximum Energy Shield (Local)","type":"explicit"},
                {"id":"explicit.stat_4","text":"Line one\nLine two","type":"explicit"},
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
    fn counts_are_correct() {
        let c = count(&sample());
        assert_eq!(c.categories, 2);
        assert_eq!(c.stats, 6);
        assert_eq!(c.local, 1);
        assert_eq!(c.multiline, 1);
        assert_eq!(c.option, 1);
        assert_eq!(c.multi_value, 1);
        // "# to maximum Life", "Monsters are Armoured", "Line one.." -> 3 constants.
        assert_eq!(c.constant, 3);
    }

    #[test]
    fn option_separator_only_read_from_id() {
        let r = sample();
        let st = r.all_stats().find(|x| x.text.contains("Zarokh")).unwrap();
        assert_eq!(st.option(), Some("11184"));
        // A "|" inside the text does not make an option entry.
        let mut copy = Stat {
            id: "explicit.stat_9".into(),
            text: "a | b".into(),
            kind: "explicit".into(),
            category: "explicit".into(),
        };
        assert_eq!(copy.option(), None);
        copy.id = "explicit.stat_9|7".into();
        assert_eq!(copy.option(), Some("7"));
    }

    #[test]
    fn same_base_id_counted_once() {
        let r = Root::parse(
            r##"{"result":[{"id":"explicit","entries":[
              {"id":"explicit.stat_1|1","text":"a"},
              {"id":"explicit.stat_1|2","text":"b"},
              {"id":"explicit.stat_2|3","text":"c"}
            ]}]}"##,
        )
        .unwrap();
        let c = count(&r);
        assert_eq!(c.option, 3);
        assert_eq!(c.unique_option_bases, 2);
    }
}
