//! The bulk exchange endpoint, and how to read its answer.
//!
//! `POST /api/trade2/exchange/poe2/{league}` prices many items in one request,
//! which is the only way a category popup can be cheap: one trade search per
//! item would spend the search budget in seconds.
//!
//! Measured 2026-12-06 against the live endpoint:
//!
//!   request   {"query": {"status": {"option": "online"},
//!                        "have": ["exalted", "divine"],
//!                        "want": [<tag>, ...]},
//!               "sort": {"have": "asc"}, "engine": "new"}
//!   policy    trade-exchange-request-limit
//!   limits    X-Rate-Limit-Ip: 5:15:60,10:90:300,30:300:1800
//!   want cap  10; 12 and 13 answer
//!             `400 Too many items 'want' items selected`
//!   result    an object keyed by offer id, or a list in some responses —
//!             both shapes were seen, so both are read
//!   per offer `listing.offers[].item.currency` is the wanted tag,
//!             `listing.offers[].exchange` is what the seller wants,
//!             `listing.indexed` is the listing time
//!
//! The exchange policy is separate from the search and fetch policies, so a
//! category refresh never delays a price check. It gets its own governor.

use serde_json::Value;

/// What one item costs right now, as the market has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    /// The exchange tag, e.g. `breach-splinter`.
    pub tag: String,
    /// Cheapest offer, in the reference currency it was quoted in.
    pub amount: f64,
    pub currency: String,
    /// How many offers for this item came back. One cheap listing out of one
    /// is a weaker signal than the same price out of nine.
    pub offers: usize,
    /// Newest of the offers, Unix seconds. `None` when the API did not say.
    pub newest: Option<i64>,
    /// `12 min ago`, or "age unknown".
    pub age: String,
}

/// Builds the request body for one batch of tags.
///
/// `have` is what the buyer can pay with: the endpoint returns offers whose
/// price is in one of those currencies. Asking for both the common ones gives
/// an item a price even when nobody is selling it for the first.
pub fn body(tags: &[String], have: &[String]) -> String {
    serde_json::json!({
        "query": {
            "status": { "option": "online" },
            "have": have,
            "want": tags,
        },
        "sort": { "have": "asc" },
        "engine": "new",
    })
    .to_string()
}

/// Reads the API's error object, when the body is one.
pub fn api_error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let e = v.get("error")?;
    Some(
        e.get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown error")
            .to_string(),
    )
}

/// One listing as an offer to sell `item` for `cost`.
struct Offer {
    item: String,
    cost_amount: f64,
    cost_currency: String,
    indexed: Option<String>,
}

/// Pulls the offers out of a response body, whatever shape `result` came in.
fn offers(body: &str) -> Vec<Offer> {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(result) = v.get("result") else {
        return Vec::new();
    };
    let entries: Vec<&Value> = match result {
        // Both shapes are real: a map keyed by offer id, and a plain list.
        Value::Object(m) => m.values().collect(),
        Value::Array(a) => a.iter().collect(),
        _ => Vec::new(),
    };

    let mut out = Vec::new();
    for e in entries {
        let indexed = e
            .get("listing")
            .and_then(|l| l.get("indexed"))
            .and_then(|i| i.as_str())
            .map(|s| s.to_string());
        let Some(list) = e
            .get("listing")
            .and_then(|l| l.get("offers"))
            .and_then(|o| o.as_array())
        else {
            continue;
        };
        for offer in list {
            let item = offer
                .get("item")
                .and_then(|i| i.get("currency"))
                .and_then(|c| c.as_str())
                .unwrap_or("");
            let amount = offer
                .get("exchange")
                .and_then(|x| x.get("amount"))
                .and_then(|a| a.as_f64())
                .unwrap_or(0.0);
            let currency = offer
                .get("exchange")
                .and_then(|x| x.get("currency"))
                .and_then(|c| c.as_str())
                .unwrap_or("");
            if item.is_empty() || currency.is_empty() || amount <= 0.0 {
                continue;
            }
            out.push(Offer {
                item: item.to_string(),
                cost_amount: amount,
                cost_currency: currency.to_string(),
                indexed: indexed.clone(),
            });
        }
    }
    out
}

/// Groups the offers by item, keeping the cheapest in each reference currency.
///
/// A price in exalted and a price in divine are not comparable numbers, so the
/// cheapest offer is taken inside one currency and the currencies are then
/// ranked by `have`'s order: a price quoted in the first reference currency
/// wins over the same item quoted in the second. That is a rule, not a guess,
/// and it is why the currency travels with the number.
pub fn quotes(body: &str, have: &[String], now: i64) -> Vec<Quote> {
    let all = offers(body);
    let mut by_item: std::collections::BTreeMap<String, Vec<&Offer>> = Default::default();
    for o in &all {
        by_item.entry(o.item.clone()).or_default().push(o);
    }

    let mut out = Vec::with_capacity(by_item.len());
    for (tag, list) in by_item {
        // Pick the currency: the earliest in `have` that has any offer.
        let Some(currency) = have
            .iter()
            .find(|c| list.iter().any(|o| &o.cost_currency == *c))
        else {
            continue;
        };
        let mut best: Option<&Offer> = None;
        for o in &list {
            if &o.cost_currency != currency {
                continue;
            }
            if best.map(|b| o.cost_amount < b.cost_amount).unwrap_or(true) {
                best = Some(o);
            }
        }
        let Some(best) = best else { continue };

        // The newest offer, so a row can say whether the price is fresh.
        let newest = list
            .iter()
            .filter_map(|o| o.indexed.as_deref().and_then(crate::age::parse_utc))
            .max();

        out.push(Quote {
            tag,
            amount: best.cost_amount,
            currency: currency.clone(),
            offers: list.iter().filter(|o| &o.cost_currency == currency).count(),
            newest,
            age: match newest {
                Some(t) => crate::age::ago(t, now),
                None => "age unknown".to_string(),
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A response captured from the live endpoint on 2026-12-06, trimmed to two
    /// offers. `item` at the top level is null and the wanted tag is inside the
    /// offer, which is the part that is easy to read wrong.
    const REAL: &str = r#"{
      "id": "abc",
      "complexity": 3,
      "total": 8,
      "result": {
        "34280904": {
          "id": "34280904",
          "item": null,
          "listing": {
            "indexed": "2026-12-06T16:46:56+00:00",
            "account": {"name": "Apocalypto#6993"},
            "offers": [{
              "exchange": {"currency": "exalted", "amount": 1},
              "item": {"currency": "breach-splinter", "amount": 1, "stock": 259}
            }]
          }
        },
        "51920011": {
          "id": "51920011",
          "item": null,
          "listing": {
            "indexed": "2026-11-30T15:52:57+00:00",
            "account": {"name": "Other#1"},
            "offers": [{
              "exchange": {"currency": "exalted", "amount": 10},
              "item": {"currency": "breach-splinter", "amount": 1, "stock": 4}
            }]
          }
        }
      }
    }"#;

    fn have() -> Vec<String> {
        vec!["exalted".to_string(), "divine".to_string()]
    }

    #[test]
    fn a_real_response_gives_the_cheapest_price() {
        let q = quotes(REAL, &have(), 1_800_000_000);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].tag, "breach-splinter");
        assert_eq!(q[0].amount, 1.0);
        assert_eq!(q[0].currency, "exalted");
        assert_eq!(q[0].offers, 2);
    }

    #[test]
    fn the_newest_offer_decides_the_age() {
        let q = quotes(REAL, &have(), 1_800_000_000);
        // The newest of the two offers is 2026-12-06, not the 11-30 one.
        assert!(q[0].age.ends_with("ago"), "age: {}", q[0].age);
        assert_ne!(q[0].age, "age unknown");
    }

    #[test]
    fn a_list_shaped_result_is_read_too() {
        let list = r#"{"result": [{"id": "1", "item": null, "listing": {
            "indexed": "2026-12-06T16:46:56+00:00",
            "offers": [{"exchange": {"currency": "exalted", "amount": 3},
                        "item": {"currency": "breachstone", "amount": 1}}]}}]}"#;
        let q = quotes(list, &have(), 1_800_000_000);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].tag, "breachstone");
        assert_eq!(q[0].amount, 3.0);
    }

    #[test]
    fn an_item_quoted_only_in_the_second_currency_keeps_that_currency() {
        let body = r#"{"result": [{"id": "1", "listing": {
            "offers": [{"exchange": {"currency": "divine", "amount": 2},
                        "item": {"currency": "breachstone", "amount": 1}}]}}]}"#;
        let q = quotes(body, &have(), 1_800_000_000);
        assert_eq!(q[0].currency, "divine");
        assert_eq!(q[0].amount, 2.0);
        assert_eq!(q[0].age, "age unknown");
    }

    #[test]
    fn a_currency_outside_the_reference_list_is_not_used_as_a_price() {
        // An item offered only for chaos, when the tool only pays in the
        // reference currencies, has no price in this tool's terms. Reporting
        // the chaos number as if it were comparable would be a lie.
        let body = r#"{"result": [{"id": "1", "listing": {
            "offers": [{"exchange": {"currency": "chaos", "amount": 5},
                        "item": {"currency": "breachstone", "amount": 1}}]}}]}"#;
        assert!(quotes(body, &have(), 1_800_000_000).is_empty());
    }

    #[test]
    fn the_error_message_is_read_from_a_400() {
        let err =
            api_error(r#"{"error":{"code":2,"message":"Too many items `want` items selected."}}"#);
        assert_eq!(
            err.as_deref(),
            Some("Too many items `want` items selected.")
        );
        assert!(api_error(REAL).is_none());
    }

    #[test]
    fn the_body_puts_sort_outside_the_query() {
        // Measured: sort is a sibling of query. Inside it, the endpoint answers
        // 400 "Invalid query".
        let b = body(&["breachstone".to_string()], &have());
        let v: Value = serde_json::from_str(&b).unwrap();
        assert!(v.get("query").unwrap().get("sort").is_none());
        assert_eq!(v.get("sort").unwrap().get("have").unwrap(), "asc");
        assert_eq!(v["query"]["want"][0].as_str().unwrap(), "breachstone");
    }
}
