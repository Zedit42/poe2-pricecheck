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
    /// Numbers extracted from the line, left to right.
    pub values: Vec<f64>,
    /// The selected entry.
    pub category: String,
    pub stat_id: String,
    /// This match was only found after appending the `(Local)` suffix.
    pub local: bool,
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
            // Option entries append `|choice` to the id. Such an entry cannot be
            // searched without a choice value; the base text still goes into the
            // index so "does this text exist" stays answerable.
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
        let variants = normalize::variants(line);
        let values = extract_numbers(line);

        let mut result = None;
        if local_first {
            if self.try_local(&variants, line, &values, preference, &mut result) {
                return result;
            }
            if self.try_global(&variants, line, &values, preference, &mut result) {
                return result;
            }
        } else if self.try_global(&variants, line, &values, preference, &mut result) {
            return result;
        }
        None
    }

    fn try_local(
        &self,
        variants: &[String],
        line: &str,
        values: &[f64],
        preference: &[&str],
        out: &mut Option<Hit>,
    ) -> bool {
        for t in variants {
            let lt = format!("{t}{LOCAL_SUFFIX}");
            if let Some((category, stat_id, alternatives)) =
                self.pick(&self.local_map, &lt, preference)
            {
                *out = Some(Hit {
                    line: line.to_string(),
                    template: lt,
                    values: values.to_vec(),
                    category,
                    stat_id,
                    local: true,
                    alternatives,
                });
                return true;
            }
        }
        false
    }

    fn try_global(
        &self,
        variants: &[String],
        line: &str,
        values: &[f64],
        preference: &[&str],
        out: &mut Option<Hit>,
    ) -> bool {
        for t in variants {
            if let Some((category, stat_id, alternatives)) = self.pick(&self.map, t, preference) {
                *out = Some(Hit {
                    line: line.to_string(),
                    template: t.clone(),
                    values: values.to_vec(),
                    category,
                    stat_id,
                    local: false,
                    alternatives,
                });
                return true;
            }
        }
        false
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

/// Extracts the numbers from a line, left to right. Signs are preserved:
/// "-10% to Fire Resistance" -> [-10.0]. Mapping the game's "reduced" wording
/// onto "-#% increased" is still open work; here we only keep the raw value.
pub fn extract_numbers(line: &str) -> Vec<f64> {
    let cleaned = normalize::strip_markup(line);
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
