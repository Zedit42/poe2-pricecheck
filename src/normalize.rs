//! Turns a clipboard line into something comparable to a stats.json template.
//!
//! Two jobs:
//!   1. Strip the in-game markup: `[Accuracy|Accuracy]` -> `Accuracy`
//!   2. Replace numbers with the `#` placeholder: `+68 to maximum Life` -> `+# to maximum Life`
//!
//! Number normalization produces two variants. Measured reason: stats.json has
//! both `+#% Monster Elemental Resistances` (sign is part of the template) and
//! `# to maximum Life` (no sign). Measurement: 276 templates start with `+`,
//! 0 templates start with `-`.

/// `[Display|Real]` -> `Real`, `[Real]` -> `Real`. Text without brackets is
/// returned unchanged.
///
/// Measured (2026-12-06): 90 of the 105 mod lines in live trade responses
/// contain brackets, 64 contain `|`.
pub fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    let mut buf = String::new();
    for c in s.chars() {
        match c {
            '[' if !inside => {
                inside = true;
                buf.clear();
            }
            ']' if inside => {
                inside = false;
                let real = buf.rsplit('|').next().unwrap_or(&buf);
                out.push_str(real);
            }
            _ if inside => buf.push(c),
            _ => out.push(c),
        }
    }
    // Unbalanced bracket: keep the raw text, the clipboard may be truncated.
    if inside {
        out.push('[');
        out.push_str(&buf);
    }
    out
}

/// Replaces numbers with `#`. With `keep_sign` the `+`/`-` in front of a number
/// is preserved.
fn mask_numbers(s: &str, keep_sign: bool) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let signed = (c == '-' || c == '+') && i + 1 < b.len() && b[i + 1].is_ascii_digit();
        if c.is_ascii_digit() || signed {
            let mut j = i;
            if signed {
                if keep_sign {
                    out.push(c);
                }
                j += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            // Decimal numbers collapse into one placeholder: "1.5" -> "#".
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

/// Template candidates tried for a single line, duplicates removed.
pub fn variants(line: &str) -> Vec<String> {
    let t = strip_markup(line);
    let mut v = vec![mask_numbers(&t, true), mask_numbers(&t, false)];
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_stripped() {
        assert_eq!(
            strip_markup("+74 to [Accuracy|Accuracy] Rating"),
            "+74 to Accuracy Rating"
        );
        assert_eq!(
            strip_markup("35% increased [Armour]"),
            "35% increased Armour"
        );
        assert_eq!(
            strip_markup("+26% to all [ElementalDamage|Elemental] [Resistances]"),
            "+26% to all Elemental Resistances"
        );
        assert_eq!(strip_markup("plain text"), "plain text");
    }

    #[test]
    fn unbalanced_bracket_is_preserved() {
        assert_eq!(strip_markup("abc [def"), "abc [def");
    }

    #[test]
    fn numbers_become_placeholder() {
        assert_eq!(
            mask_numbers("+68 to maximum Life", true),
            "+# to maximum Life"
        );
        assert_eq!(
            mask_numbers("+68 to maximum Life", false),
            "# to maximum Life"
        );
        assert_eq!(
            mask_numbers("12% increased Armour", true),
            "#% increased Armour"
        );
        assert_eq!(
            mask_numbers("Adds 5 to 9 Physical Damage", true),
            "Adds # to # Physical Damage"
        );
        assert_eq!(
            mask_numbers("1.5% of Life Regenerated", true),
            "#% of Life Regenerated"
        );
        // Negative values: "-10%" is one placeholder, the sign is not a number.
        assert_eq!(
            mask_numbers("-10% to Fire Resistance", false),
            "#% to Fire Resistance"
        );
    }

    #[test]
    fn two_variants_are_produced() {
        let v = variants("+74 to [Accuracy|Accuracy] Rating");
        assert_eq!(v, vec!["+# to Accuracy Rating", "# to Accuracy Rating"]);
        // An unsigned line yields the same variant twice; duplicates are dropped.
        let v2 = variants("12% increased Armour");
        assert_eq!(v2.len(), 1);
    }

    #[test]
    fn multiline_text_is_preserved() {
        let v = variants("When a Party Member Casts a Spell, you\nSacrifice 5% of Mana");
        assert!(v[0].contains('\n'), "line break must be preserved");
        assert!(v[0].contains("Sacrifice #% of Mana"), "{:?}", v[0]);
    }
}
