//! Turns a clipboard line into something comparable to a stats.json template.
//!
//! Three jobs, in order:
//!   1. Strip the rolled value range: `144(135-154)%` -> `144%`
//!   2. Strip the in-game markup: `[Accuracy|Accuracy]` -> `Accuracy`
//!   3. Replace numbers with the `#` placeholder: `+68 to maximum Life` -> `+# to maximum Life`
//!
//! Step 1 is measured from the clipboard corpus: the advanced copy format
//! prints the actual roll followed by the tier range in parentheses, as in
//! `Adds 26(19-29) to 47(33-49) Physical Damage`. Left in place, the range
//! digits would defeat the template match entirely.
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

/// Removes the tier range that the advanced clipboard format appends after the
/// rolled value.
///
/// Measured on the nine-item corpus (2026-12-07): 46 of 65 mod lines carry a
/// range. Shapes seen: `(135-154)`, `(19-29)`, `(23.1-29)`, `(2-3)`.
pub fn strip_roll_ranges(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == '(' {
            if let Some(end) = range_end(&b, i) {
                i = end;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// If a `(min-max)` range starts at `start`, returns the index just past the
/// closing parenthesis.
fn range_end(b: &[char], start: usize) -> Option<usize> {
    let mut i = start + 1;
    let skip_space = |i: &mut usize| {
        while *i < b.len() && b[*i] == ' ' {
            *i += 1;
        }
    };
    skip_space(&mut i);
    // first number
    if i < b.len() && (b[i] == '-' || b[i] == '+') {
        i += 1;
    }
    let d0 = i;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
        i += 1;
    }
    if i == d0 {
        return None;
    }
    skip_space(&mut i);
    if i >= b.len() || b[i] != '-' {
        return None;
    }
    i += 1;
    skip_space(&mut i);
    if i < b.len() && (b[i] == '-' || b[i] == '+') {
        i += 1;
    }
    let d1 = i;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
        i += 1;
    }
    if i == d1 {
        return None;
    }
    skip_space(&mut i);
    if i < b.len() && b[i] == ')' {
        Some(i + 1)
    } else {
        None
    }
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

/// Template candidates for a line, duplicates removed.
pub fn variants(line: &str) -> Vec<String> {
    let t = strip_roll_ranges(&strip_markup(line));
    let mut v = vec![mask_numbers(&t, true), mask_numbers(&t, false)];
    v.dedup();
    v
}

/// A crude singular form of one word: `Slots` -> `Slot`, `Resistances` ->
/// `Resistance`, `Properties` -> `Property`.
///
/// Measured need: the corpus line `Has 2(1-3) Charm Slots` has no template of
/// its own; stats.json only carries `Has # Charm Slot`. The clipboard
/// pluralizes the noun when the value is above one, the template does not.
/// Rules are deliberately conservative; anything else is returned unchanged.
pub fn singular_word(word: &str) -> Option<String> {
    if word.len() < 4 || !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    if let Some(stem) = word.strip_suffix("ies") {
        return Some(format!("{stem}y"));
    }
    if word.ends_with("ss") || word.ends_with("us") || word.ends_with("is") {
        return None;
    }
    if let Some(stem) = word.strip_suffix('s') {
        return Some(stem.to_string());
    }
    None
}

/// A crude singular form of the final word.
pub fn singular_last_word(s: &str) -> Option<String> {
    let trimmed = s.trim_end();
    let split = trimmed.rfind([' ', '\n']).map(|i| i + 1).unwrap_or(0);
    let (head, word) = trimmed.split_at(split);
    singular_word(word).map(|w| format!("{head}{w}"))
}

/// Every one-word singular form of a line, one substitution at a time.
///
/// This is the last resort before a line is declared unresolved, and it exists
/// because the plural is not always the final word. Measured 2026-12-12 from a
/// live item: the rune line `+0.3 metres to Dodge Roll distance` has no
/// template, while stats.json carries `# metre to Dodge Roll distance`
/// (`rune.stat_258119672`). `singular_last_word` only looks at `distance`, so
/// the line stayed unmatched until the middle of the sentence was tried too.
///
/// Deliberately narrow: one word changes per candidate, nothing is reordered,
/// and the caller only uses these after every other pass has failed, because
/// each extra form is another chance to match the wrong template.
pub fn singular_any_word(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for i in 0..=chars.len() {
        let is_word = i < chars.len() && chars[i].is_ascii_alphabetic();
        match (is_word, start) {
            (true, None) => start = Some(i),
            (false, Some(st)) => {
                let word: String = chars[st..i].iter().collect();
                if let Some(sg) = singular_word(&word) {
                    let mut t: String = chars[..st].iter().collect();
                    t.push_str(&sg);
                    t.extend(chars[i..].iter());
                    if !out.contains(&t) {
                        out.push(t);
                    }
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn push_unique(out: &mut Vec<String>, s: &str) {
    let s = s.trim();
    if !s.is_empty() && !out.iter().any(|x| x == s) {
        out.push(s.to_string());
    }
}

/// Text candidates tried for one clipboard line, most specific first.
///
/// * the line as printed
/// * without the trailing `(rune)` marker the game appends to rune mods
/// * the singular form of each of the above
pub fn line_candidates(line: &str) -> Vec<String> {
    let base = line.trim();
    let mut out: Vec<String> = Vec::new();
    push_unique(&mut out, base);
    if let Some(stripped) = base.strip_suffix("(rune)") {
        push_unique(&mut out, stripped);
    }
    let snapshot = out.clone();
    for cand in snapshot {
        if let Some(sg) = singular_last_word(&cand) {
            push_unique(&mut out, &sg);
        }
    }
    out
}

/// Swaps the game's `reduced` wording for `increased` (and back), keeping the
/// sign untouched.
///
/// Measured: stats.json carries `#% reduced Charm Charges used` as its own
/// template, so the swap is not needed for that line. It is offered as a
/// fallback only, and `Hit::reduced_swap` records when it fired.
pub fn swap_reduced(s: &str) -> Option<String> {
    if let Some(p) = s.find("reduced ") {
        return Some(format!("{}increased {}", &s[..p], &s[p + 8..]));
    }
    if let Some(p) = s.find("increased ") {
        return Some(format!("{}reduced {}", &s[..p], &s[p + 10..]));
    }
    None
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
    fn roll_ranges_are_removed() {
        assert_eq!(
            strip_roll_ranges("144(135-154)% increased Physical Damage"),
            "144% increased Physical Damage"
        );
        assert_eq!(
            strip_roll_ranges("Adds 26(19-29) to 47(33-49) Physical Damage"),
            "Adds 26 to 47 Physical Damage"
        );
        assert_eq!(
            strip_roll_ranges("+13(10-15) to Intelligence"),
            "+13 to Intelligence"
        );
        assert_eq!(
            strip_roll_ranges("Adds 1 to 2(2-3) Cold damage to Attacks"),
            "Adds 1 to 2 Cold damage to Attacks"
        );
        assert_eq!(
            strip_roll_ranges("29(23.1-29) Life Regeneration per second"),
            "29 Life Regeneration per second"
        );
        // A parenthesis that is not a range survives.
        assert_eq!(
            strip_roll_ranges("Bonded: #% of Damage (Physical)"),
            "Bonded: #% of Damage (Physical)"
        );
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
        assert_eq!(
            mask_numbers("-10% to Fire Resistance", false),
            "#% to Fire Resistance"
        );
    }

    #[test]
    fn two_variants_are_produced() {
        let v = variants("+74 to [Accuracy|Accuracy] Rating");
        assert_eq!(v, vec!["+# to Accuracy Rating", "# to Accuracy Rating"]);
        let v2 = variants("12% increased Armour");
        assert_eq!(v2.len(), 1);
    }

    #[test]
    fn multiline_text_is_preserved() {
        let v = variants("When a Party Member Casts a Spell, you\nSacrifice 5% of Mana");
        assert!(v[0].contains('\n'), "line break must be preserved");
        assert!(v[0].contains("Sacrifice #% of Mana"), "{:?}", v[0]);
    }

    #[test]
    fn singular_handles_common_plurals() {
        assert_eq!(
            singular_last_word("Has # Charm Slots").unwrap(),
            "Has # Charm Slot"
        );
        assert_eq!(
            singular_last_word("+5 to all Elemental Resistances").unwrap(),
            "+5 to all Elemental Resistance"
        );
        assert_eq!(
            singular_last_word("Grants Properties").unwrap(),
            "Grants Property"
        );
        // Words that only look plural are left alone.
        assert_eq!(singular_last_word("Damage is taken"), None);
        assert_eq!(singular_last_word("+5 to Strength"), None);
    }

    #[test]
    fn line_candidates_drop_the_rune_marker() {
        let c = line_candidates("+40 to maximum Mana (rune)");
        assert_eq!(c[0], "+40 to maximum Mana (rune)");
        assert_eq!(c[1], "+40 to maximum Mana");
    }
}
