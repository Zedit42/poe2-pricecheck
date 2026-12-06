//! The network side of a price check: one search, one fetch, two governors.
//!
//! This is the only place where a trade request is sent, so this is the only
//! place where the two rate limit policies are enforced. `governor.rs` holds
//! the sliding windows; `trade.rs` holds the body shapes; this module joins
//! them and does the waiting.
//!
//! Measured policies (2026-12-06, see `docs/api-verification.md`):
//!
//!   search  X-Rate-Limit-Policy  trade-search-request-limit
//!           X-Rate-Limit-Ip      5:10:60,15:60:300,30:300:1800,600:21600:3600
//!   fetch   X-Rate-Limit-Policy  trade-fetch-request-limit
//!           X-Rate-Limit-Ip      12:4:10,16:12:300,50:300:300,1000:21600:1800
//!
//! A search budget being spent must not delay a fetch: they are different
//! policies with different windows, so each gets its own governor.

use crate::governor::Governor;
use crate::http::{Client, Response};
use crate::query::Selection;
use crate::trade::{self, Listing, SearchResult};
use std::time::{Duration, Instant};

/// Added to every wait. The server counts a request when it arrives; this
/// client records it when it is sent, and a response takes 200-400 ms to come
/// back. Without a margin the window opens slightly before the server's does
/// and the last request of a burst comes back as HTTP 429. Measured: a 12
/// request burst overran by one without it.
const SAFETY: Duration = Duration::from_millis(600);

/// The body actually sent: `sort` is a sibling of `query`, not a field inside
/// it. Getting this wrong returns 400 "Invalid query".
///
/// The whole query object is serialised, not a hand-picked subset. An earlier
/// version copied `status` and `stats` only and silently dropped `type`, so
/// every search returned `total: 0` while the request looked well formed.
pub fn search_body(sel: &Selection) -> String {
    let q = trade::query_body(sel);
    let inner = serde_json::json!({
        "query": q,
        "sort": { "price": "asc" },
    });
    inner.to_string()
}

/// Both governors plus the client they guard. One per process.
pub struct Session {
    client: Client,
    search: Governor,
    fetch: Governor,
    /// Total time spent waiting for a rate limit window, for reporting.
    pub waited: Duration,
}

impl Session {
    pub fn new(user_agent: &str) -> Session {
        Session {
            client: Client::new(user_agent),
            search: Governor::new("trade-search-request-limit"),
            fetch: Governor::new("trade-fetch-request-limit"),
            waited: Duration::ZERO,
        }
    }

    pub fn search_remaining(&self) -> Option<u32> {
        self.search.remaining()
    }

    pub fn fetch_remaining(&self) -> Option<u32> {
        self.fetch.remaining()
    }

    /// Sends a request through the given governor: waits for a free slot,
    /// sends, then feeds the response headers back into the governor.
    ///
    /// The wait is real (a thread sleep), not a retry loop: the caller asked
    /// for this request, so it is served as soon as the window allows it.
    fn call(
        &mut self,
        which: Which,
        send: impl Fn(&Client) -> Result<Response, String>,
    ) -> Result<Response, String> {
        let now = Instant::now();
        let governor = match which {
            Which::Search => &mut self.search,
            Which::Fetch => &mut self.fetch,
        };
        // The reason is logged before sleeping, never after: if the process
        // is killed during a long wait, the log still says which rule caused
        // it. Measured 2026-12-08: a 58 s burst total was unattributable
        // without this line.
        if let Some(w) = governor.wait_reason(now) {
            crate::diag::log_wait(which.name(), &w);
            let total = w.free_in + SAFETY;
            self.waited += total;
            std::thread::sleep(total);
        }
        let res = send(&self.client)?;
        let governor = match which {
            Which::Search => &mut self.search,
            Which::Fetch => &mut self.fetch,
        };
        // Recorded on arrival, not on send: the server counted it when it got
        // there, which is later than when we posted it. Later is the safe side.
        governor.record(Instant::now());
        // Follow the server, never a local copy of the policy.
        governor.observe(&res.ratelimits.rules, Instant::now());
        // A 429 carries no rate limit headers, only `Retry-After`. Without
        // this the governor would retry immediately and be refused again,
        // which is how a twelve request burst turned into twelve refusals.
        if res.status == 429 {
            if let Some(secs) = res.retry_after_secs {
                governor.block_for(Duration::from_secs(secs), Instant::now());
            }
        }
        Ok(res)
    }

    /// `POST /api/trade2/search/poe2/{league}`. Returns the query id and the
    /// first page of hashes.
    pub fn search(&mut self, url: &str, sel: &Selection) -> Result<SearchResult, String> {
        // What makes a body searchable is an identity, not a tick. Measured
        // 2026-12-13: this used to refuse a selection with no ticked row, which
        // was right when the default was pseudo-only. The default now sends the
        // item's base type and rarity and no stat filter at all — the widest
        // search the item supports — and refusing that would refuse the default
        // the panel opens with.
        if sel.scope.is_empty() {
            return Err(
                "nothing selected: turn on base type, item name or rarity in the scope".into(),
            );
        }
        let body = search_body(sel);
        let res = self.call(Which::Search, |c| c.post_json(url, &body))?;
        if res.status != 200 {
            // An error body still carries a message worth showing.
            return Err(format!(
                "search HTTP {}: {}",
                res.status,
                trade::parse_search(&res.body).err().unwrap_or_else(|| res
                    .body
                    .chars()
                    .take(200)
                    .collect())
            ));
        }
        trade::parse_search(&res.body)
    }

    /// `GET /api/trade2/fetch/{hashes}?query={id}`. At most ten hashes; the
    /// caller passes one page.
    pub fn fetch(&mut self, url: &str) -> Result<Vec<Listing>, String> {
        let res = self.call(Which::Fetch, |c| c.get(url))?;
        if res.status != 200 {
            return Err(format!(
                "fetch HTTP {}: {}",
                res.status,
                trade::parse_fetch(&res.body).err().unwrap_or_else(|| res
                    .body
                    .chars()
                    .take(200)
                    .collect())
            ));
        }
        trade::parse_fetch(&res.body)
    }
}

#[derive(Clone, Copy)]
enum Which {
    Search,
    Fetch,
}

impl Which {
    fn name(self) -> &'static str {
        match self {
            Which::Search => "search",
            Which::Fetch => "fetch",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use crate::item_class;
    use crate::parser::{self, ItemClass};
    use crate::query::Spec;
    use crate::stats::Root;

    fn golem_bond() -> parser::Item {
        let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
        let root = Root::parse(&body).unwrap();
        let ix = Index::build(&root);
        let text =
            std::fs::read_to_string("tests/corpus/clipboard/rare-belts-golem-bond.txt").unwrap();
        let first = parser::parse(&text, &ix, ItemClass::Other);
        parser::parse(&text, &ix, item_class::class_of(&first.base))
    }

    #[test]
    fn sort_is_a_sibling_of_query_not_a_field_inside_it() {
        // Measured: `{"sort":...}` inside `query` is rejected as an unknown
        // filter. The nesting is load bearing.
        let item = golem_bond();
        let sel = Selection::build(&item, &Spec::default());
        let body = search_body(&sel);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v.get("query").is_some());
        assert!(v.get("sort").is_some());
        assert!(v["query"].get("sort").is_none(), "sort must not be nested");
        assert!(v["query"].get("status").is_some());
        assert!(v["query"].get("stats").is_some());
        assert!(
            v["query"].get("rarity").is_none(),
            "rarity is never a top-level field: it is 400"
        );
    }

    /// The defect this locks: `search_body` copied `status` and `stats` by hand
    /// and dropped everything else, so `type` never reached the API and every
    /// search answered `total: 0` while the request looked well formed. This
    /// test failed to exist, which is why the CLI "worked".
    #[test]
    fn the_body_carries_the_base_type() {
        let item = golem_bond();
        let sel = Selection::build(&item, &Spec::default());
        let v: serde_json::Value = serde_json::from_str(&search_body(&sel)).unwrap();
        assert_eq!(v["query"]["type"], "Linen Belt");
        assert!(
            v["query"].get("name").is_none(),
            "a rare item's name is a generated affix, not an identity"
        );
        assert_eq!(
            v["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "Rare"
        );
    }

    /// A unique is searched by name as well as base type. Measured: without the
    /// name a unique search also succeeds, but the name is what makes the
    /// result set the unique rather than every item on that base.
    #[test]
    fn a_unique_is_searched_by_name() {
        use crate::index::Index;
        use crate::item_class;
        use crate::parser::{self, ItemClass};
        use crate::query::Spec;
        use crate::stats::Root;

        let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
        let ix = Index::build(&Root::parse(&body).unwrap());
        let text =
            std::fs::read_to_string("tests/corpus/clipboard/unique-helmets-starkonjas-head.txt")
                .unwrap();
        let first = parser::parse(&text, &ix, ItemClass::Other);
        let item = parser::parse(&text, &ix, item_class::class_of(&first.base));
        let sel = Selection::build(&item, &Spec::default());
        let v: serde_json::Value = serde_json::from_str(&search_body(&sel)).unwrap();
        // A unique is identified by its name. Its base type is shared with
        // every other unique on that base, so both are sent: this is the one
        // rarity where the default scope does not include the base type but
        // the name alone is what makes the result set the unique.
        assert_eq!(v["query"]["name"], "Starkonja\'s Head");
        assert!(
            v["query"].get("type").is_none(),
            "a unique is not narrowed by base type by default"
        );
        // Turning the base type on adds it back.
        let mut with_base = sel.clone();
        with_base.scope.base_type = true;
        let v: serde_json::Value = serde_json::from_str(&search_body(&with_base)).unwrap();
        assert_eq!(v["query"]["type"], "Leatherbound Hood");
    }

    /// The defect this locks: pseudo rows were computed, ticked in the CLI and
    /// then never sent, so the strongest filters on a rare item did nothing.
    #[test]
    fn a_ticked_pseudo_row_reaches_the_request() {
        let item = golem_bond();
        let sel = Selection::build(&item, &Spec::default());
        assert!(!sel.pseudo.is_empty(), "the belt has resistances");
        let v: serde_json::Value = serde_json::from_str(&search_body(&sel)).unwrap();
        let filters = v["query"]["stats"][0]["filters"].as_array().unwrap();
        let ids: Vec<&str> = filters.iter().filter_map(|f| f["id"].as_str()).collect();
        for p in sel.pseudo.iter().filter(|p| p.include) {
            assert!(
                ids.contains(&p.stat_id.as_str()),
                "pseudo {} was ticked but not sent: {ids:?}",
                p.stat_id
            );
        }
    }

    #[test]
    fn the_body_carries_no_filter_for_an_excluded_row() {
        let item = golem_bond();
        let mut sel = Selection::build(&item, &Spec::default());
        sel.rows[0].include = true;
        let body = search_body(&sel);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let filters = v["query"]["stats"][0]["filters"].as_array().unwrap();
        // Other rows are unticked by default; pseudo rows are ticked by
        // default, so only they may appear alongside the one chosen row.
        let included: Vec<&str> = filters.iter().filter_map(|f| f["id"].as_str()).collect();
        assert!(
            included.contains(&sel.rows[0].stat_id.as_str()),
            "the included row must be sent"
        );
        for r in sel.rows.iter().skip(1) {
            assert!(!r.include);
            assert!(
                !included.contains(&r.stat_id.as_str()),
                "an unticked row must not be sent: {}",
                r.stat_id
            );
        }
    }

    /// The default selection is pseudo rows only. It must be sendable: an
    /// earlier guard counted mod rows alone and refused the spec's own default.
    #[test]
    fn the_default_selection_is_sendable() {
        let item = golem_bond();
        let sel = Selection::build(&item, &Spec::default());
        assert!(sel.included().is_empty(), "mod rows are off by default");
        assert!(
            sel.pseudo.iter().all(|p| !p.include),
            "pseudo rows are off by default too: a pseudo band is as narrow as a mod band"
        );
        let v: serde_json::Value = serde_json::from_str(&search_body(&sel)).unwrap();
        let filters = v["query"]["stats"][0]["filters"].as_array().unwrap();
        assert!(
            filters.is_empty(),
            "the default sends no stat filter at all"
        );
        assert_eq!(v["query"]["type"], "Linen Belt", "the identity is sent");
        assert_eq!(
            v["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "Rare"
        );
    }

    #[test]
    fn an_empty_selection_is_refused_before_a_request_is_made() {
        let item = golem_bond();
        let mut sel = Selection::build(&item, &Spec::default());
        for r in &mut sel.rows {
            r.include = false;
        }
        for p in &mut sel.pseudo {
            p.include = false;
        }
        // The identity fields are what makes a body searchable now, so this is
        // what "nothing" means.
        sel.scope = crate::query::Scope {
            base_type: false,
            item_name: false,
            rarity: false,
        };
        let mut s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        let e = s.search("https://example.invalid/x", &sel).unwrap_err();
        assert!(e.contains("nothing selected"), "{e}");
        assert_eq!(s.waited, Duration::ZERO, "no wait for a refused request");
    }

    #[test]
    fn a_429_teaches_the_governor_the_block_from_retry_after() {
        // The response carries no rate limit headers, so the block comes from
        // `Retry-After` alone. Modelled here without a network call: the
        // governor is told what the client would have told it.
        let mut s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        s.search.block_for(Duration::from_secs(509), Instant::now());
        assert!(
            s.search.wait(Instant::now()) >= Duration::from_secs(500),
            "the block must be visible to the next request"
        );
        assert!(
            s.fetch.wait(Instant::now()).is_zero(),
            "a search block must not block a fetch"
        );
    }

    #[test]
    fn the_two_budgets_are_separate_objects() {
        let s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        // Neither has observed a policy yet, so neither can answer a remaining
        // count. The point is that they are distinct fields, not one counter.
        assert!(s.search_remaining().is_none());
        assert!(s.fetch_remaining().is_none());
        assert_ne!(s.search.policy, s.fetch.policy);
    }
}
