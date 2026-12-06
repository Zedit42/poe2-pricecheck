//! Lookup index built from the stats.json templates.
//!
//! Key: the normalized template text (`# to maximum Life`).
//! Value: the (category, stat id) pairs that share that text. The same text
//! appears in several categories: measured, 1825 of the 8317 entries live in
//! more than one category. `# to maximum Life`, for instance, exists under
//! explicit, implicit, fractured, crafted, enchant, rune and desecrated, so a
//! preference order is mandatory.

use crate::normalize;
use crate::stats::Root;
use serde::Serialize;

/// One stats.json entry that matches a template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub category: String,
    pub stat_id: String,
}

/// A successful lookup.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    /// The original clipboard line.
    pub line: String,
    /// The normalized template that matched.
    pub template: String,
    /// Numbers taken from the line, left to right.
    pub values: Vec<f64>,
    /// The selected entry.
    pub category: String,
    pub stat_id: String,
    /// This match was only found in the `(Local)` table.
    pub local: bool,
    /// Match required swapping the game's `reduced` for `increased`.
    pub reduced_swap: bool,
    /// Match required singularizing the final word (`Charm Slots`).
    pub singular: bool,
    /// Same-template candidates other than the selected one (ambiguity).
    pub alternatives: usize,
}

#[derive(Debug, Default)]
pub struct Index {
    map: std::collections::HashMap<String, Vec<Candidate>>,
    /// Templates carrying the `(Local)` suffix are kept apart: the same text
    /// also has a global form, and the two must never be mixed.
    local_map: std::collections::HashMap<String, Vec<Candidate>>,
}

const LOCAL_SUFFIX: &str = " (Local)";

impl Index {
    pub fn build(root: &Root) -> Index {
        let mut ix = Index::default();
        for st in root.all_stats() {
            let candidate = Candidate {
                category: st.category.clone(),
                stat_id: st.id.clone(),
            };
            let target = if st.local() {
                &mut ix.local_map
            } else {
                &mut ix.map
            };
            target.entry(st.text.clone()).or_default().push(candidate);
        }
        ix
    }

    pub fn template_count(&self) -> usize {
        self.map.len() + self.local_map.len()
    }

    pub fn entry_count(&self) -> usize {
        self.map.values().map(|v| v.len()).sum::<usize>()
            + self.local_map.values().map(|v| v.len()).sum::<usize>()
    }

    /// Looks up one clipboard line.
    ///
    /// `preference`: category priority order, e.g. `["explicit", "rune",
    /// "enchant"]`. Derived from the clipboard section the line belongs to.
    ///
    /// `local_first`: should `(Local)` templates be tried first? True for
    /// armour and weapon items (see `ItemClass::uses_local`).
    ///
    /// The order is a measured requirement: when both the global and the
    /// `(Local)` form of a text exist, only one of them is correct. For
    /// `+43 to Evasion Rating` on a `Felt Cap` the correct id is
    /// `explicit.stat_53045048` (the `(Local)` form); the global form
    /// `explicit.stat_2144192055` would be wrong. That is why armour and
    /// weapon items try local templates first.
    pub fn lookup(&self, line: &str, preference: &[&str], local_first: bool) -> Option<Hit> {
        let values = extract_numbers(line);
        let candidates = normalize::line_candidates(line);

        // Order: the line as printed, then its singular final word, then the
        // same two with `reduced` swapped for `increased`, and only then the
        // word-by-word singular forms. The last pass is a last resort because
        // every extra form is another chance to match the wrong template; a
        // live rune line needed it (see `normalize::singular_any_word`).
        for (pass, cand) in candidates.iter().enumerate() {
            let singular = pass > 0;
            if let Some(hit) = self.attempt(
                cand,
                line,
                &values,
                preference,
                local_first,
                false,
                singular,
            ) {
                return Some(hit);
            }
        }
        for cand in candidates.iter() {
            if let Some(swapped) = normalize::swap_reduced(cand) {
                let singular = candidates.iter().position(|c| c == cand).unwrap_or(0) > 0;
                if let Some(hit) = self.attempt(
                    &swapped,
                    line,
                    &values,
                    preference,
                    local_first,
                    true,
                    singular,
                ) {
                    return Some(hit);
                }
            }
        }
        for cand in candidates.iter() {
            for reworded in normalize::singular_any_word(cand) {
                if let Some(hit) = self.attempt(
                    &reworded,
                    line,
                    &values,
                    preference,
                    local_first,
                    false,
                    true,
                ) {
                    return Some(hit);
                }
            }
        }
        for cand in candidates.iter() {
            let Some(swapped) = normalize::swap_reduced(cand) else {
                continue;
            };
            for reworded in normalize::singular_any_word(&swapped) {
                if let Some(hit) = self.attempt(
                    &reworded,
                    line,
                    &values,
                    preference,
                    local_first,
                    true,
                    true,
                ) {
                    return Some(hit);
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &self,
        cand: &str,
        line: &str,
        values: &[f64],
        preference: &[&str],
        local_first: bool,
        reduced_swap: bool,
        singular: bool,
    ) -> Option<Hit> {
        let variants = normalize::variants(cand);
        let mut hit = None;
        if local_first {
            hit = self.try_table(&self.local_map, &variants, true, preference);
        }
        if hit.is_none() {
            hit = self.try_table(&self.map, &variants, false, preference);
        }
        hit.map(|(template, category, stat_id, local, alternatives)| Hit {
            line: line.to_string(),
            template,
            values: values.to_vec(),
            category,
            stat_id,
            local,
            reduced_swap,
            singular,
            alternatives,
        })
    }

    fn try_table(
        &self,
        table: &std::collections::HashMap<String, Vec<Candidate>>,
        variants: &[String],
        local: bool,
        preference: &[&str],
    ) -> Option<(String, String, String, bool, usize)> {
        for t in variants {
            let key = if local {
                format!("{t}{LOCAL_SUFFIX}")
            } else {
                t.clone()
            };
            if let Some((category, stat_id, alternatives)) = self.pick(table, &key, preference) {
                return Some((key, category, stat_id, local, alternatives));
            }
        }
        None
    }

    fn pick(
        &self,
        map: &std::collections::HashMap<String, Vec<Candidate>>,
        template: &str,
        preference: &[&str],
    ) -> Option<(String, String, usize)> {
        let candidates = map.get(template)?;
        // Take the first category that appears in the preference list.
        for want in preference {
            if let Some(c) = candidates.iter().find(|c| c.category == *want) {
                return Some((c.category.clone(), c.stat_id.clone(), candidates.len() - 1));
            }
        }
        // Category outside the preference list: take the first one, but never
        // prefer "pseudo" (pseudo ids are computed separately).
        let c = candidates.iter().find(|c| c.category != "pseudo")?;
        Some((c.category.clone(), c.stat_id.clone(), candidates.len() - 1))
    }
}

/// Extracts the numbers from a line, left to right, after the tier range has
/// been removed. Signs are preserved: "-10% to Fire Resistance" -> [-10.0].
pub fn extract_numbers(line: &str) -> Vec<f64> {
    let cleaned = normalize::strip_roll_ranges(&normalize::strip_markup(line));
    let b: Vec<char> = cleaned.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let signed = (c == '-' || c == '+') && i + 1 < b.len() && b[i + 1].is_ascii_digit();
        if c.is_ascii_digit() || signed {
            let negative = c == '-';
            let mut j = if signed { i + 1 } else { i };
            let start = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == '.' && b[j + 1].is_ascii_digit() {
                j += 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
            }
            let s: String = b[start..j].iter().collect();
            if let Ok(v) = s.parse::<f64>() {
                out.push(if negative { -v } else { v });
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The live rune line that started this: stats.json carries
    /// `# metre to Dodge Roll distance` (`rune.stat_258119672`), and the
    /// clipboard prints `+0.3 metres ...`. Only the word-by-word singular pass
    /// finds it, because the plural is not the last word.
    #[test]
    fn a_plural_in_the_middle_of_a_rune_line_still_resolves() {
        let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
        let ix = Index::build(&Root::parse(&body).unwrap());
        let hit = ix
            .lookup(
                "+0.3 metres to Dodge Roll distance",
                crate::parser::ModSource::Rune.preference(),
                false,
            )
            .expect("the rune line must resolve");
        assert_eq!(hit.stat_id, "rune.stat_258119672");
        assert_eq!(hit.values, vec![0.3]);
        assert!(hit.singular, "the match needed a singular form");
    }

    /// The last resort must stay a last resort: a line that already matches as
    /// printed must not be run through the word-by-word pass.
    #[test]
    fn an_exact_line_is_not_reworded() {
        let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
        let ix = Index::build(&Root::parse(&body).unwrap());
        let hit = ix
            .lookup(
                "+41% to Fire Resistance",
                crate::parser::ModSource::Explicit.preference(),
                false,
            )
            .expect("a plain line must resolve");
        assert!(!hit.singular, "no rewording was needed: {hit:?}");
    }
}
