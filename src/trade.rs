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

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub option: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sort {
    pub price: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Query {
    pub status: Status,
    pub stats: Vec<StatGroup>,
    pub sort: Sort,
}

/// Builds the search body from a selection.
///
/// Only included rows with a valid band are sent: a row the user unchecked must
/// not narrow the search, and a broken band is dropped rather than sent as a
/// wildcard that silently changes the meaning of the query.
pub fn query_body(sel: &Selection) -> Query {
    let filters: Vec<StatFilter> = sel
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

    Query {
        status: Status {
            option: "online".into(),
        },
        stats: vec![StatGroup {
            kind: "and".into(),
            filters,
        }],
        sort: Sort {
            price: "asc".into(),
        },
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
    let currency = listings.first()?.currency.clone();
    let mut amounts: Vec<f64> = listings
        .iter()
        .filter(|l| l.currency == currency && l.amount > 0.0)
        .map(|l| l.amount)
        .collect();
    if amounts.is_empty() {
        return None;
    }
    amounts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(PriceSummary {
        currency,
        count: amounts.len(),
        min: amounts[0],
        median: median(&amounts),
        max: amounts[amounts.len() - 1],
    })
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
    const FETCH: &str = r#"{"result":[{"id":"h1","listing":{"price":{"type":"~price","amount":1,"currency":"chaos"},"account":{"name":"ideaed#5031"}},"item":{"name":"","typeLine":"Blacksmith Maul","rarity":"Rare"}},{"id":"h2","listing":{"price":{"amount":3,"currency":"exalted"},"account":{"name":"x#1"}},"item":{"name":"Silvertongue","typeLine":"Zealot Bow"}}]}"#;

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
        assert!(!json.contains("\"rarity\""));
        assert!(json.contains("\"status\":{\"option\":\"online\"}"));
        assert!(json.contains("\"type\":\"and\""));
    }
}
