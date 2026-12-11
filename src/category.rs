//! Which items belong to which mechanic, and what a category costs to price.
//!
//! The groups come from `trade2/data/static.json`, which the tool already
//! caches for the item index. Measured twice, and the season turn-over changed
//! the list, which is why nothing here is hard-coded:
//!
//!   2026-12-06 (old season), 16 groups, 14 named:
//!     Currency 40, Fragments 32, Verisium 28, Runes 213, Expedition 40,
//!     Vaal 68, Delirium 29, Breach 35, Ritual 76, Abyssal Bones 16,
//!     Essences 84, Uncut Gems 45, Lineage Support Gems 76, Waystones 16,
//!     Misc 0 (no label, no entries)
//!
//!   2026-12-11 (new season), 16 groups, 14 of them with entries:
//!     Currency 38, Fragments 35, Forgemarks & Bloodmarks 18, Verisium 25,
//!     Runes 146, Expedition 34, Vaal 68, Delirium 29, Breach 34, Ritual 76,
//!     Abyssal Bones 16, Essences 82, Uncut Gems 45, Waystones 16,
//!     Lineage Support Gems 0, Misc 0
//!
//! `Forgemarks & Bloodmarks` is new; `Lineage Support Gems` kept its group but
//! lost every entry, so it disappears from the picker by the empty-group rule
//! rather than by an edit. The count is fourteen both times by coincidence: the
//! names are not the same fourteen.
//!
//! So no hand-written list is needed: the game's own grouping is the category
//! list. An unnamed or empty group is dropped because an empty tab is a dead
//! end.

use serde_json::Value;

/// One selectable group from `static.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The API's own id, which is also what the exchange endpoint accepts.
    pub id: String,
    /// What the window shows. Falls back to the id when the file has no label.
    pub label: String,
    /// Exchange tags, in the file's order. Separators (`"sep"`, entries with no
    /// id) are dropped: they are layout in the website's dropdown, not items.
    pub tags: Vec<String>,
}

impl Group {
    /// How many exchange requests it takes to price this group.
    ///
    /// Measured 2026-12-06 against the live exchange endpoint: a `want` list of
    /// 10 tags is served, 12 and 13 come back `400 Too many items 'want' items
    /// selected`. So the ceiling is 10 and the split is by tens. Runes has 213
    /// tags, which is 22 requests: that is why this number is shown in the
    /// window next to the tick box instead of being discovered by waiting.
    pub fn requests(&self) -> usize {
        self.tags.len().div_ceil(WANT_LIMIT)
    }
}

/// The most `want` tags one exchange request accepts. Measured, see
/// [`Group::requests`].
pub const WANT_LIMIT: usize = 10;

/// Tags that `static.json` uses as separators rather than as items.
fn is_separator(entry: &Value) -> bool {
    let id = entry.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let text = entry.get("text").and_then(|v| v.as_str()).unwrap_or("");
    id == "sep" || id.is_empty() || text.is_empty()
}

/// Reads the groups out of a cached `static.json`.
///
/// A file that does not parse, or has no `result`, gives an empty list: the
/// category window then shows nothing rather than refusing to open. The caller
/// sees the same "not downloaded yet" state as a first launch.
pub fn groups(static_json: &str) -> Vec<Group> {
    let Ok(v) = serde_json::from_str::<Value>(static_json) else {
        return Vec::new();
    };
    let Some(result) = v.get("result").and_then(|r| r.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for g in result {
        let id = g.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let label = g
            .get("label")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let tags: Vec<String> = g
            .get("entries")
            .and_then(|e| e.as_array())
            .map(|entries| {
                entries
                    .iter()
                    .filter(|e| !is_separator(e))
                    .filter_map(|e| e.get("id").and_then(|v| v.as_str()))
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        // A named group with nothing in it is not a category: `Misc` is exactly
        // that, and an empty tab would only be a dead end.
        if tags.is_empty() {
            continue;
        }
        out.push(Group {
            id: id.to_string(),
            label: label.to_string(),
            tags,
        });
    }
    out
}

/// Splits a group's tags into the requests the endpoint will accept.
pub fn batches(tags: &[String]) -> Vec<Vec<String>> {
    tags.chunks(WANT_LIMIT).map(|c| c.to_vec()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "result": [
            {"id": "Breach", "label": "Breach", "entries": [
                {"id": "breach-splinter", "text": "Breach Splinter"},
                {"id": "sep", "text": ""},
                {"id": "breachstone", "text": "Breachstone"}
            ]},
            {"id": "Misc", "label": null, "entries": []},
            {"id": "Unnamed", "entries": [{"id": "x", "text": "X"}]}
        ]
    }"#;

    #[test]
    fn separators_are_not_items() {
        let g = groups(SAMPLE);
        let breach = g.iter().find(|g| g.id == "Breach").unwrap();
        assert_eq!(breach.tags, vec!["breach-splinter", "breachstone"]);
    }

    #[test]
    fn an_empty_group_is_dropped() {
        assert!(groups(SAMPLE).iter().all(|g| g.id != "Misc"));
    }

    #[test]
    fn a_group_without_a_label_is_named_by_its_id() {
        let g = groups(SAMPLE);
        let unnamed = g.iter().find(|g| g.id == "Unnamed").unwrap();
        assert_eq!(unnamed.label, "Unnamed");
    }

    #[test]
    fn a_broken_file_gives_no_categories() {
        assert!(groups("}").is_empty());
        assert!(groups(r#"{"not_result": 1}"#).is_empty());
    }

    #[test]
    fn the_request_count_follows_the_measured_limit() {
        let runes = Group {
            id: "Runes".into(),
            label: "Runes".into(),
            tags: (0..213).map(|i| format!("r{i}")).collect(),
        };
        // 213 / 10 rounds up to 22. Measured ceiling: 10 tags per request.
        assert_eq!(runes.requests(), 22);
        let small = Group {
            id: "Breach".into(),
            label: "Breach".into(),
            tags: (0..10).map(|i| format!("b{i}")).collect(),
        };
        assert_eq!(small.requests(), 1);
    }

    #[test]
    fn batches_never_exceed_the_limit() {
        let tags: Vec<String> = (0..25).map(|i| format!("t{i}")).collect();
        let b = batches(&tags);
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].len(), 10);
        assert_eq!(b[2].len(), 5);
        assert_eq!(b.iter().map(|x| x.len()).sum::<usize>(), 25);
    }
}
