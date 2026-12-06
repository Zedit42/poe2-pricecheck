//! Trade API: search, then fetch.
//!
//! Two calls, two rate limit policies, two governors (see `governor.rs`).
//! Nothing here polls: a search is sent when the user asks, and a fetch follows
//! that search once.
//!
//! Shapes were measured against the live API on 2026-12-06, not taken from
//! documentation (see `docs/api-verification.md`):
//!
//!   POST /api/trade2/search/poe2/{league}
//!        {"query":{"status":{"option":"online"},"stats":[{"type":"and",
//!          "filters":[{"id":"explicit.stat_...","value":{"min":..,"max":..},
//!          "disabled":false}]}]},"sort":{"price":"asc"}}
//!     -> {"id":"<query id>","total":236,"result":["<hash>",...]}
//!
//!   GET /api/trade2/fetch/{hash,...}?query={id}      at most 10 hashes
//!     -> {"result":[{"id":"..","listing":{"price":{"amount":1,
//!          "currency":"chaos"},"account":{...}}}],"item":{...}}
//!
//! `rarity` is not a top-level field: it lives under
//! `type_filters.filters.rarity.option` and is only sent when a caller asks for
//! it. A top-level `rarity` returns HTTP 400.

use crate::fetch::MAX_HASHES;
use crate::query::Selection;
use serde::Serialize;

/// One stat filter as the API expects it.
#[derive(Debug, Clone, Serialize)]
pub struct StatFilter {
    pub id: String,
    pub value: FilterRange,
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FilterRange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatGroup {
    #[serde(rename = "type")]
    pub kind: String,
    pub filters: Vec<StatFilter>,
}

/// The `query` object of a search request.
///
/// Measured on the live API (2026-12-06): a search with stat filters but no
/// `type` and no `name` returns `total: 0`. The API accepts the request, so the
/// failure is silent; it was invisible until the CLI was run end to end. An
/// item is identified by its base type, and only a unique also carries a name.
#[derive(Debug, Clone, Serialize)]
pub struct Query {
    pub status: Status,
    /// Base type as printed (`Leatherbound Hood`). Always sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    /// Unique name as printed (`Starkonja's Head`). Empty for rare items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filters: Option<QueryFilters>,
    pub stats: Vec<StatGroup>,
}

/// `query.filters`: the container the API expects around every filter group.
#[derive(Debug, Clone, Serialize)]
pub struct QueryFilters {
    pub type_filters: TypeFilters,
}

/// `query.filters.type_filters.filters`. `rarity` is not a top-level field:
/// sending one there is HTTP 400.
#[derive(Debug, Clone, Serialize)]
pub struct TypeFilters {
    pub filters: TypeFiltersInner,
}

#[derive(Debug, Clone, Serialize)]
pub struct TypeFiltersInner {
    pub rarity: RarityOption,
}

#[derive(Debug, Clone, Serialize)]
pub struct RarityOption {
    pub option: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub option: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sort {
    pub price: String,
}

/// Builds the search body from a selection.
///
/// Only included rows with a valid band are sent: a row the user unchecked must
/// not narrow the search, and a broken band is dropped rather than sent as a
/// wildcard that silently changes the meaning of the query.
pub fn query_body(sel: &Selection) -> Query {
    let mut filters: Vec<StatFilter> = sel
        .rows
        .iter()
        .filter(|r| r.include && r.band_valid())
        .map(|r| StatFilter {
            id: r.stat_id.clone(),
            value: FilterRange {
                min: r.min,
                max: r.max,
            },
            disabled: false,
        })
        .collect();

    // Pseudo rows were computed and shown with a tick but never sent, so the
    // strongest filter on a rare item (total resistance, total life) silently
    // did nothing. They belong in the same `and` group: each one must hold.
    filters.extend(
        sel.pseudo
            .iter()
            .filter(|p| p.include && p.band_valid())
            .map(|p| StatFilter {
                id: p.stat_id.clone(),
                value: FilterRange {
                    min: p.min,
                    max: p.max,
                },
                disabled: false,
            }),
    );

    // Measured: without `type` the API answers `total: 0` for a stat-only
    // query, with no error. The base type is what identifies the item — which
    // is why it is on by default and only the user may turn it off.
    //
    // Measured 2026-12-13: the masking below has to be applied here, not in the
    // panel. The body is also built by the CLI and by the tests, and a scope
    // that only the panel honoured would send one query and show the count of
    // another.
    let type_out = sel.scope.base_type.then(|| sel.base.clone());
    let name_out = if sel.scope.item_name {
        sel.name.clone()
    } else {
        None
    };
    let type_filters_out = if sel.scope.rarity {
        sel.rarity.map(|r| QueryFilters {
            type_filters: TypeFilters {
                filters: TypeFiltersInner {
                    rarity: RarityOption {
                        option: r.as_str().to_string(),
                    },
                },
            },
        })
    } else {
        None
    };

    Query {
        status: Status {
            option: "online".into(),
        },
        r#type: type_out,
        name: name_out,
        filters: type_filters_out,
        stats: vec![StatGroup {
            kind: "and".into(),
            filters,
        }],
    }
}

/// What a search returned.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchResult {
    pub query_id: String,
    pub total: u64,
    pub hashes: Vec<String>,
}

/// One listing, reduced to what a price check shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    pub name: String,
    pub base_type: String,
    pub amount: f64,
    pub currency: String,
    pub account: String,
    pub hash: String,
    /// `listing.indexed` as the API wrote it: UTC ISO 8601. Kept as text
    /// because it is only ever displayed and aged; nothing here does date
    /// arithmetic. `None` when the field is missing, which is shown as
    /// "age unknown" rather than guessed at.
    pub indexed: Option<String>,
}

pub fn parse_search(body: &str) -> Result<SearchResult, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    if let Some(err) = v.get("error") {
        // The API answers 200 with an error object often enough that this is
        // the common path for a rate limit hit, not an exception.
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown error");
        return Err(msg.to_string());
    }
    let query_id = v
        .get("id")
        .and_then(|i| i.as_str())
        .ok_or("no query id")?
        .to_string();
    let total = v.get("total").and_then(|t| t.as_u64()).unwrap_or(0);
    let hashes = v
        .get("result")
        .and_then(|r| r.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(SearchResult {
        query_id,
        total,
        hashes,
    })
}

pub fn parse_fetch(body: &str) -> Result<Vec<Listing>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown error");
        return Err(msg.to_string());
    }
    let mut out = Vec::new();
    for entry in v
        .get("result")
        .and_then(|r| r.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[])
    {
        let item = entry.get("item").cloned().unwrap_or_default();
        let listing = entry.get("listing").cloned().unwrap_or_default();
        let price = listing.get("price").cloned().unwrap_or_default();
        out.push(Listing {
            name: item
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or_default()
                .to_string(),
            base_type: item
                .get("typeLine")
                .and_then(|n| n.as_str())
                .unwrap_or_default()
                .to_string(),
            amount: price.get("amount").and_then(|a| a.as_f64()).unwrap_or(0.0),
            currency: price
                .get("currency")
                .and_then(|c| c.as_str())
                .unwrap_or_default()
                .to_string(),
            account: listing
                .get("account")
                .and_then(|a| a.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or_default()
                .to_string(),
            hash: entry
                .get("id")
                .and_then(|i| i.as_str())
                .unwrap_or_default()
                .to_string(),
            indexed: listing
                .get("indexed")
                .and_then(|i| i.as_str())
                .map(|s| s.to_string()),
        });
    }
    Ok(out)
}

/// Hashes to fetch: the first page only, and never more than one fetch request
/// worth. Measured: 11 hashes in one request are rejected as a whole.
pub fn first_page(hashes: &[String]) -> Vec<String> {
    hashes.iter().take(MAX_HASHES).cloned().collect()
}

/// Median and quartiles of the listed prices, in the listing currency.
/// `None` when there is nothing to average.
pub fn price_summary(listings: &[Listing]) -> Option<PriceSummary> {
    // The dominant currency, not the first one. Measured on a live unique: the
    // cheapest listing came back as 1 exalted followed by eight divines. Taking
    // the first currency priced the item off a single outlier.
    let currency = currency_mix(listings).first()?.0.clone();
    let mut amounts: Vec<f64> = listings
        .iter()
        .filter(|l| l.currency == currency && l.amount > 0.0)
        .map(|l| l.amount)
        .collect();
    if amounts.is_empty() {
        return None;
    }
    amounts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let (min, max) = (amounts[0], amounts[amounts.len() - 1]);
    Some(PriceSummary {
        currency,
        count: amounts.len(),
        min,
        median: median(&amounts),
        max,
    })
}

/// How many listings each currency accounts for, most common first.
///
/// Measured on a live unique: the first page came back as one `exalted` listing
/// followed by four `divine` ones. Averaging across currencies is meaningless
/// (1 divine is not 1 exalted), so the summary must say what was left out.
pub fn currency_mix(listings: &[Listing]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for l in listings {
        match counts.iter_mut().find(|(c, _)| *c == l.currency) {
            Some((_, n)) => *n += 1,
            None => counts.push((l.currency.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
}

/// One line of the listing block: a price, what it is in, and how old it is.
///
/// The summary answers "what is this worth"; this answers "what is on the
/// market right now". A three-day-old divine and a ten-minute-old divine are
/// not the same offer, so the age travels with the price.
#[derive(Debug, Clone, PartialEq)]
pub struct Recent {
    pub amount: f64,
    pub currency: String,
    /// Parsed Unix seconds, for sorting. `None` when the API did not say.
    pub indexed: Option<i64>,
    /// `12 min ago`, or "age unknown".
    pub age: String,
    /// Older than a week: shown faded, still real.
    pub stale: bool,
    /// The cheapest listing among the ones shown, in the dominant currency.
    pub cheapest: bool,
    pub account: String,
}

/// The newest few listings, cheapest first within the same currency.
///
/// Ordering rule, and why: the user is looking for something to buy. Sorted by
/// price, so the cheapest visible offer is the top line, and undated listings
/// go last because their number cannot be trusted against a dated one.
pub fn recent(listings: &[Listing], now: i64, max: usize) -> Vec<Recent> {
    let mut rows: Vec<Recent> = listings
        .iter()
        .filter(|l| l.amount > 0.0 && !l.currency.is_empty())
        .map(|l| {
            let indexed = l.indexed.as_deref().and_then(crate::age::parse_utc);
            Recent {
                amount: l.amount,
                currency: l.currency.clone(),
                indexed,
                age: match indexed {
                    Some(t) => crate::age::ago(t, now),
                    // Not guessed at: a missing timestamp is said to be missing.
                    None => "age unknown".to_string(),
                },
                stale: indexed
                    .map(|t| crate::age::is_stale(t, now))
                    .unwrap_or(false),
                cheapest: false,
                account: l.account.clone(),
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        a.amount
            .partial_cmp(&b.amount)
            .unwrap_or(std::cmp::Ordering::Equal)
            // Dated before undated at the same price.
            .then_with(|| b.indexed.is_some().cmp(&a.indexed.is_some()))
    });
    rows.truncate(max);

    // "Cheapest" means the first row, marked once so the panel does not have to
    // re-derive it while drawing.
    if let Some(first) = rows.first_mut() {
        first.cheapest = true;
    }
    rows
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PriceSummary {
    pub currency: String,
    pub count: usize,
    pub min: f64,
    pub median: f64,
    pub max: f64,
}

fn median(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = r#"{"id":"abc","complexity":12,"total":236,"result":["h1","h2"]}"#;
    const FETCH: &str = r#"{"result":[{"id":"h1","listing":{"price":{"type":"~price","amount":1,"currency":"chaos"},"account":{"name":"ideaed#5031"},"indexed":"2026-12-06T12:00:00Z"},"item":{"name":"","typeLine":"Blacksmith Maul","rarity":"Rare"}},{"id":"h2","listing":{"price":{"amount":3,"currency":"exalted"},"account":{"name":"x#1"}},"item":{"name":"Silvertongue","typeLine":"Zealot Bow"}}]}"#;

    #[test]
    fn search_response_is_parsed() {
        let r = parse_search(SEARCH).unwrap();
        assert_eq!(r.query_id, "abc");
        assert_eq!(r.total, 236);
        assert_eq!(r.hashes, vec!["h1", "h2"]);
    }

    #[test]
    fn an_error_body_is_an_error_not_an_empty_result() {
        let body = r#"{"error":{"code":3,"message":"Rate limit exceeded"}}"#;
        let e = parse_search(body).unwrap_err();
        assert_eq!(e, "Rate limit exceeded");
        assert!(parse_fetch(body).is_err());
    }

    #[test]
    fn fetch_response_is_parsed() {
        let l = parse_fetch(FETCH).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].base_type, "Blacksmith Maul");
        assert_eq!(l[0].amount, 1.0);
        assert_eq!(l[0].currency, "chaos");
        assert_eq!(l[0].account, "ideaed#5031");
        assert_eq!(l[0].indexed.as_deref(), Some("2026-12-06T12:00:00Z"));
        assert_eq!(l[1].indexed, None, "a missing field is not a guess");
        assert_eq!(l[1].name, "Silvertongue");
    }

    #[test]
    fn first_page_never_exceeds_the_fetch_limit() {
        let hashes: Vec<String> = (0..25).map(|i| format!("h{i}")).collect();
        let page = first_page(&hashes);
        assert_eq!(page.len(), MAX_HASHES);
        assert_eq!(page[0], "h0");
    }

    #[test]
    fn price_summary_ignores_the_other_currency() {
        let l = parse_fetch(FETCH).unwrap();
        let s = price_summary(&l).unwrap();
        assert_eq!(s.currency, "chaos");
        assert_eq!(s.count, 1, "the exalted listing is a different market");
    }

    #[test]
    fn median_of_an_even_count_is_the_middle_pair() {
        let mk = |amounts: &[f64]| -> Vec<Listing> {
            amounts
                .iter()
                .map(|a| Listing {
                    name: String::new(),
                    base_type: String::new(),
                    amount: *a,
                    currency: "chaos".into(),
                    account: String::new(),
                    hash: String::new(),
                    indexed: None,
                })
                .collect()
        };
        let s = price_summary(&mk(&[5.0, 1.0, 3.0, 2.0])).unwrap();
        assert_eq!(s.min, 1.0);
        assert_eq!(s.median, 2.5);
        assert_eq!(s.max, 5.0);
        let s = price_summary(&mk(&[7.0, 1.0, 3.0])).unwrap();
        assert_eq!(s.median, 3.0);
        assert!(price_summary(&[]).is_none());
    }

    #[test]
    fn no_rarity_at_the_top_level() {
        // Measured: a top-level `rarity` is HTTP 400 "Unknown or invalid
        // top-level filter". The body must never carry one.
        use crate::index::Index;
        use crate::item_class;
        use crate::parser::{self, ItemClass};
        use crate::query::Spec;
        use crate::stats::Root;

        let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
        let root = Root::parse(&body).unwrap();
        let ix = Index::build(&root);
        let text =
            std::fs::read_to_string("tests/corpus/clipboard/rare-belts-golem-bond.txt").unwrap();
        let first = parser::parse(&text, &ix, ItemClass::Other);
        let item = parser::parse(&text, &ix, item_class::class_of(&first.base));
        let sel = Selection::build(&item, &Spec::default());
        let json = serde_json::to_string(&query_body(&sel)).unwrap();
        // `rarity` may appear only nested under `type_filters`, never as a
        // field of `query` itself.
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(v.get("rarity").is_none(), "not at the top level");
        assert!(v["filters"]["type_filters"]["filters"]["rarity"]["option"].is_string());
        assert_eq!(v["status"]["option"], "online");
        assert_eq!(v["stats"][0]["type"], "and");
    }

    /// Measured against the API docs and a live fetch: the timestamp is
    /// `listing.indexed`, and the panel's whole point is telling a fresh
    /// listing from a stale one.
    #[test]
    fn the_listing_block_is_cheapest_first_and_dated() {
        let now = 1_796_560_496; // 2026-12-06T12:34:56Z
        let mk = |amount: f64, curr: &str, indexed: Option<&str>| Listing {
            name: String::new(),
            base_type: String::new(),
            amount,
            currency: curr.into(),
            account: String::new(),
            hash: String::new(),
            indexed: indexed.map(|s| s.to_string()),
        };
        let listings = vec![
            mk(5.0, "divine", Some("2026-12-06T12:22:56Z")), // 12 min ago
            mk(1.0, "divine", Some("2026-12-03T12:34:56Z")), // 3 d ago
            mk(2.0, "divine", None),                         // undated
        ];
        let rows = recent(&listings, now, 6);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].amount, 1.0, "cheapest first");
        assert!(rows[0].cheapest, "and it is the one marked cheapest");
        assert_eq!(rows[0].age, "3 d ago");
        assert!(!rows[1].cheapest);
        assert_eq!(rows[1].amount, 2.0);
        assert_eq!(rows[1].age, "age unknown", "not guessed at");
        assert!(rows[2].indexed.is_some());
        assert_eq!(rows[2].age, "12 min ago");
    }

    #[test]
    fn only_the_requested_number_of_listings_is_kept() {
        let mk = |a: f64| Listing {
            name: String::new(),
            base_type: String::new(),
            amount: a,
            currency: "divine".into(),
            account: String::new(),
            hash: String::new(),
            indexed: None,
        };
        let listings: Vec<Listing> = (1..=10).map(|i| mk(i as f64)).collect();
        assert_eq!(
            recent(&listings, 0, 5).len(),
            5,
            "six rows is the panel's limit"
        );
    }

    #[test]
    fn a_week_old_listing_is_marked_stale() {
        let now = 1_796_560_496;
        let l = Listing {
            name: String::new(),
            base_type: String::new(),
            amount: 1.0,
            currency: "divine".into(),
            account: String::new(),
            hash: String::new(),
            indexed: Some("2026-11-20T12:34:56Z".into()),
        };
        let rows = recent(&[l], now, 6);
        assert!(rows[0].stale);
        assert_eq!(rows[0].age, "16 d ago");
    }

    #[test]
    fn the_summary_says_which_currency_it_left_out() {
        // Measured on a live unique: one exalted listing followed by four
        // divine. A median across two currencies is not a price.
        let listings = vec![
            Listing {
                name: "Starkonja's Head".into(),
                base_type: "Leatherbound Hood".into(),
                amount: 2.0,
                currency: "exalted".into(),
                account: "a#1".into(),
                hash: "h1".into(),
                indexed: None,
            },
            Listing {
                name: "Starkonja's Head".into(),
                base_type: "Leatherbound Hood".into(),
                amount: 1.0,
                currency: "divine".into(),
                account: "b#2".into(),
                hash: "h2".into(),
                indexed: None,
            },
            Listing {
                name: "Starkonja's Head".into(),
                base_type: "Leatherbound Hood".into(),
                amount: 1.0,
                currency: "divine".into(),
                account: "c#3".into(),
                hash: "h3".into(),
                indexed: None,
            },
        ];
        let mix = currency_mix(&listings);
        assert_eq!(mix[0], ("divine".to_string(), 2));
        assert_eq!(mix[1], ("exalted".to_string(), 1));
        // The summary follows the dominant currency and counts only those.
        let s = price_summary(&listings).unwrap();
        assert_eq!(s.currency, "divine", "two divines beat one exalted");
        assert_eq!(s.count, 2, "two listings, not three");
    }
}
