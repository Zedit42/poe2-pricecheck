//! The min and max value boxes, kept apart from the drawing code.
//!
//! Both boxes are edited as text, because both must accept "nothing": an empty
//! box means an open-ended search (`>= min` with no upper bound, or the other
//! way round). A `f64` widget cannot express that, so the text is the source of
//! truth while the user types and the number is written back into the row.
//!
//! Everything here is testable without a screen, which is the point: the rules
//! for "empty", "invalid" and "would invert the band" are the ones that are
//! easy to get wrong, and they are the ones the tests pin.

use crate::query::{fmt_step, Row};

/// Text state of one row's two boxes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pair {
    pub min: String,
    pub max: String,
}

/// What the last edit did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// Both boxes hold a usable number or are empty.
    Accepted,
    /// At least one box holds something that is not a number. The row keeps
    /// its previous band and the box is marked.
    Invalid,
}

impl Pair {
    /// Initial text for a row, printed with the row's own precision so `144`
    /// never shows as `144.0`.
    pub fn from_row(row: &Row) -> Pair {
        Pair {
            min: row.format_min(),
            max: row.format_max(),
        }
    }

    /// Reads the boxes and writes them into the row.
    ///
    /// An empty box becomes `None`, which the query builder sends as an
    /// open-ended bound. Anything that fails to parse is rejected as a whole:
    /// half-applying an edit would search a band the user cannot see.
    pub fn apply(&self, row: &mut Row) -> Edit {
        let Some(min) = parse_opt(&self.min) else {
            return Edit::Invalid;
        };
        let Some(max) = parse_opt(&self.max) else {
            return Edit::Invalid;
        };
        row.min = min;
        row.max = max;
        Edit::Accepted
    }

    /// Puts the row's current band back into the boxes, after a ratio button or
    /// a reset changed it.
    pub fn refresh(&mut self, row: &Row) {
        self.min = row.format_min();
        self.max = row.format_max();
    }

    /// The row's band would search nothing: both ends set and min >= max.
    pub fn inverted(&self) -> bool {
        match (parse_opt(&self.min), parse_opt(&self.max)) {
            (Some(a), Some(b)) => a >= b,
            _ => false,
        }
    }
}

/// Parses one box. Empty is `Some(None)`; unparseable is `None`.
///
/// A comma decimal separator is accepted because the box is typed by hand and
/// a Turkish or German keyboard produces `23,5`. The number is the same number.
pub fn parse_opt(text: &str) -> Option<Option<f64>> {
    let t = text.trim();
    if t.is_empty() {
        return Some(None);
    }
    let normalized = t.replace(',', ".");
    normalized.parse::<f64>().ok().map(Some)
}

/// Prints a number into a box, with the row's precision.
pub fn text_of(value: Option<f64>, decimals: u8) -> String {
    value.map_or_else(String::new, |v| fmt_step(v, decimals))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ModSource;
    use crate::query::FilterValue;

    fn row() -> Row {
        Row {
            stat_id: "explicit.stat_1".into(),
            category: "explicit".into(),
            label: "+144 to maximum Life".into(),
            source: ModSource::Explicit,
            value: FilterValue::new(144.0, false),
            window: None,
            n_values: 1,
            value_index: 0,
            min: Some(100.0),
            max: Some(180.0),
            include: false,
            reduced_swap: false,
        }
    }

    #[test]
    fn boxes_start_from_the_row_with_its_own_precision() {
        let p = Pair::from_row(&row());
        assert_eq!(p.min, "100");
        assert_eq!(p.max, "180");

        let mut r = row();
        r.value = FilterValue::new(23.1, false);
        r.min = Some(16.2);
        r.max = Some(30.0);
        let p = Pair::from_row(&r);
        assert_eq!(p.min, "16.2", "one decimal, not 16.20");
        assert_eq!(p.max, "30.0");
    }

    #[test]
    fn an_empty_box_is_an_open_end_not_an_error() {
        let mut r = row();
        let p = Pair {
            min: String::new(),
            max: "200".into(),
        };
        assert_eq!(p.apply(&mut r), Edit::Accepted);
        assert_eq!(r.min, None, "empty min means no lower bound");
        assert_eq!(r.max, Some(200.0));

        let p = Pair {
            min: "50".into(),
            max: String::new(),
        };
        assert_eq!(p.apply(&mut r), Edit::Accepted);
        assert_eq!(r.min, Some(50.0));
        assert_eq!(r.max, None);

        let p = Pair {
            min: String::new(),
            max: String::new(),
        };
        assert_eq!(p.apply(&mut r), Edit::Accepted);
        assert_eq!((r.min, r.max), (None, None), "both ends open");
    }

    #[test]
    fn an_invalid_box_leaves_the_band_alone() {
        let mut r = row();
        let p = Pair {
            min: "9x".into(),
            max: "180".into(),
        };
        assert_eq!(p.apply(&mut r), Edit::Invalid);
        assert_eq!(r.min, Some(100.0), "a rejected edit must not half apply");
        assert_eq!(r.max, Some(180.0));
    }

    #[test]
    fn a_comma_decimal_is_accepted() {
        let mut r = row();
        let p = Pair {
            min: "23,5".into(),
            max: "30".into(),
        };
        assert_eq!(p.apply(&mut r), Edit::Accepted);
        assert_eq!(r.min, Some(23.5));
    }

    #[test]
    fn a_negative_bound_is_a_real_bound() {
        // `35% reduced` is filtered as -35, so its band lives below zero.
        let mut r = row();
        r.value = FilterValue::new(35.0, true);
        let p = Pair {
            min: "-46".into(),
            max: "-25".into(),
        };
        assert_eq!(p.apply(&mut r), Edit::Accepted);
        assert_eq!(r.min, Some(-46.0));
        assert_eq!(r.max, Some(-25.0));
        assert!(!p.inverted());
    }

    #[test]
    fn an_inverted_band_is_reported_without_being_corrected() {
        let p = Pair {
            min: "180".into(),
            max: "100".into(),
        };
        assert!(p.inverted(), "the footer must be able to say so");
        let p = Pair {
            min: "100".into(),
            max: "100".into(),
        };
        assert!(p.inverted(), "an empty band searches nothing");
        let p = Pair {
            min: String::new(),
            max: "100".into(),
        };
        assert!(!p.inverted(), "one open end is not inverted");
    }

    #[test]
    fn refresh_replaces_edited_text() {
        let mut r = row();
        let mut p = Pair {
            min: "1".into(),
            max: "2".into(),
        };
        r.min = Some(90.0);
        r.max = Some(200.0);
        p.refresh(&r);
        assert_eq!(
            p,
            Pair {
                min: "90".into(),
                max: "200".into()
            }
        );
    }

    #[test]
    fn text_of_matches_the_row_precision() {
        assert_eq!(text_of(Some(144.0), 0), "144");
        assert_eq!(text_of(Some(23.1), 1), "23.1");
        assert_eq!(text_of(None, 0), "");
    }
}
