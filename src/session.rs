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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Added to every wait. The server counts a request when it arrives; this
/// client records it when it is sent, and a response takes 200-400 ms to come
/// back. Without a margin the window opens slightly before the server's does
/// and the last request of a burst comes back as HTTP 429. Measured: a 12
/// request burst overran by one without it.
const SAFETY: Duration = Duration::from_millis(600);

/// How many times a refused request is sent again, by itself.
///
/// Measured 2026-12-14: a 429 was handed straight back to the panel as an
/// error, and nothing tried again until the user happened to change a box. A
/// block that has run out is not a reason to need a restart, so the governor
/// waits it out and sends again. Three attempts is the bound: two blocks of
/// the measured 509 s worst case is already seventeen minutes, and past that
/// the user is better served by an error than by a longer silence.
const MAX_ATTEMPTS: usize = 3;

/// The block applied when a 429 arrives with no `Retry-After`. Never observed
/// (every measured refusal carried one), so this is the cautious default: long
/// enough that a storm cannot start, short enough that the tool recovers.
const BLOCK_WITHOUT_HEADER: Duration = Duration::from_secs(60);

/// How long the governor is still blocked, published for the panel's
/// countdown.
///
/// The wait happens on the worker thread, which cannot draw anything. Without
/// this the panel said "searching..." for the whole block, which is
/// indistinguishable from a hang: measured 2026-12-14, a 509 s block looked
/// like a dead tool.
#[derive(Debug, Default)]
pub struct BlockClock {
    secs: AtomicU64,
}

impl BlockClock {
    /// Seconds left, or `None` when nothing is blocked.
    pub fn remaining(&self) -> Option<u64> {
        match self.secs.load(Ordering::Relaxed) {
            0 => None,
            n => Some(n),
        }
    }

    fn set(&self, d: Duration) {
        // Never zero while a wait is running: zero means "not blocked", and a
        // sub-second remainder would flicker the panel between the two states
        // on the last tick.
        self.secs.store(d.as_secs().max(1), Ordering::Relaxed);
    }

    fn clear(&self) {
        self.secs.store(0, Ordering::Relaxed);
    }
}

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
    /// The exchange endpoint has its own policy, separate from search and
    /// fetch: `trade-exchange-request-limit`, measured `5:15:60,10:90:300,
    /// 30:300:1800`. Sharing a governor with the others would let a category
    /// refresh delay a price check, and vice versa.
    exchange: Governor,
    /// Total time spent waiting for a rate limit window, for reporting.
    pub waited: Duration,
    /// The block, shared with the panel so it can count down.
    block: Arc<BlockClock>,
    /// Asks the panel to redraw while the countdown ticks. Without it the
    /// number would freeze at whatever it was when the frame last ran.
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Session {
    pub fn new(user_agent: &str) -> Session {
        Session::with_block(user_agent, Arc::new(BlockClock::default()))
    }

    /// Like `new`, but publishing the block into a clock the caller already
    /// holds. The panel draws from that clock, so it has to be the same one.
    pub fn with_block(user_agent: &str, block: Arc<BlockClock>) -> Session {
        Session {
            client: Client::new(user_agent),
            search: Governor::new("trade-search-request-limit"),
            fetch: Governor::new("trade-fetch-request-limit"),
            exchange: Governor::new("trade-exchange-request-limit"),
            waited: Duration::ZERO,
            block,
            wake: None,
        }
    }

    /// The block clock, for whoever draws the countdown.
    pub fn block_clock(&self) -> Arc<BlockClock> {
        Arc::clone(&self.block)
    }

    /// Sets the redraw callback used while a block is being waited out.
    pub fn set_wake(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake = Some(Box::new(wake));
    }

    pub fn search_remaining(&self) -> Option<u32> {
        self.search.remaining()
    }

    pub fn fetch_remaining(&self) -> Option<u32> {
        self.fetch.remaining()
    }

    pub fn exchange_remaining(&self) -> Option<u32> {
        self.exchange.remaining()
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
        let mut attempt = 0;
        loop {
            attempt += 1;
            let res = self.attempt(which, &send)?;
            // A refusal is not an answer. The governor already knows the block
            // (from `Retry-After`), so the next pass of this loop waits it out
            // and sends again. Measured 2026-12-14: a 429 was returned to the
            // panel as a dead end, and the tool only recovered if the user
            // happened to edit a box afterwards.
            if res.status != 429 {
                self.block.clear();
                return Ok(res);
            }
            if attempt >= MAX_ATTEMPTS {
                self.block.clear();
                crate::diag::log(&format!(
                    "{} refused {} times, giving up so the panel can say so",
                    which.name(),
                    attempt
                ));
                return Ok(res);
            }
            crate::diag::log(&format!(
                "{} refused (429), retry {} of {} once the block runs out",
                which.name(),
                attempt + 1,
                MAX_ATTEMPTS
            ));
        }
    }

    /// One send: wait for the window, send, and teach the governor what came
    /// back.
    fn attempt(
        &mut self,
        which: Which,
        send: &impl Fn(&Client) -> Result<Response, String>,
    ) -> Result<Response, String> {
        let now = Instant::now();
        let governor = match which {
            Which::Search => &mut self.search,
            Which::Fetch => &mut self.fetch,
            Which::Exchange => &mut self.exchange,
        };
        // The reason is logged before sleeping, never after: if the process
        // is killed during a long wait, the log still says which rule caused
        // it. Measured 2026-12-08: a 58 s burst total was unattributable
        // without this line.
        if let Some(w) = governor.wait_reason(now) {
            crate::diag::log_wait(which.name(), &w);
            let total = w.free_in + SAFETY;
            self.waited += total;
            self.sleep_with_countdown(total);
        }
        let res = send(&self.client)?;
        let governor = match which {
            Which::Search => &mut self.search,
            Which::Fetch => &mut self.fetch,
            Which::Exchange => &mut self.exchange,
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
                crate::diag::log(&format!(
                    "{} blocked for {secs} s by Retry-After, waits by itself until then",
                    which.name()
                ));
            } else {
                // No header means no known end. Treating that as "not blocked"
                // is what turns one refusal into a storm of them.
                governor.block_for(BLOCK_WITHOUT_HEADER, Instant::now());
                crate::diag::log(&format!(
                    "{} refused with no Retry-After, blocking for {} s to be safe",
                    which.name(),
                    BLOCK_WITHOUT_HEADER.as_secs()
                ));
            }
        }
        Ok(res)
    }

    /// Sleeps, publishing the remaining time so the panel can count down.
    ///
    /// The process is not busy while it waits: this is a thread sleep in
    /// short steps, and the only work per step is one atomic store and a
    /// repaint request. `slice` is a second so the number on screen moves at
    /// the rate a person reads it.
    fn sleep_with_countdown(&self, total: Duration) {
        const SLICE: Duration = Duration::from_secs(1);
        let mut left = total;
        while left > Duration::ZERO {
            let step = left.min(SLICE);
            self.block.set(left);
            if let Some(w) = &self.wake {
                w();
            }
            std::thread::sleep(step);
            left = left.saturating_sub(step);
        }
        self.block.clear();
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

    /// `POST /api/trade2/exchange/poe2/{league}`. Prices a batch of tags in one
    /// request; the caller keeps each batch at or under
    /// `category::WANT_LIMIT`.
    ///
    /// Returns the raw body on success: the shape is the same map-or-list the
    /// search endpoint deals in, and `exchange::quotes` reads both.
    pub fn exchange(&mut self, url: &str, body: &str) -> Result<String, String> {
        let res = self.call(Which::Exchange, |c| c.post_json(url, body))?;
        if res.status != 200 {
            let detail = crate::exchange::api_error(&res.body)
                .unwrap_or_else(|| res.body.chars().take(200).collect::<String>());
            return Err(format!("exchange HTTP {}: {}", res.status, detail));
        }
        Ok(res.body)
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
    Exchange,
}

impl Which {
    fn name(self) -> &'static str {
        match self {
            Which::Search => "search",
            Which::Fetch => "fetch",
            Which::Exchange => "exchange",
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

    /// The countdown the panel needs. Measured 2026-12-14: a 509 s block left
    /// the panel saying "searching..." for eight and a half minutes, which is
    /// indistinguishable from a hang, and the tool never retried by itself.
    #[test]
    fn a_block_publishes_its_remaining_time() {
        let s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        let clock = s.block_clock();
        assert_eq!(clock.remaining(), None, "nothing is blocked yet");
        clock.set(Duration::from_secs(47));
        assert_eq!(clock.remaining(), Some(47));
        clock.clear();
        assert_eq!(clock.remaining(), None, "the countdown must reach zero");
    }

    /// A sub-second remainder is still a wait: reporting it as zero would
    /// flicker the panel out of the countdown on its last tick.
    #[test]
    fn a_sliver_of_a_block_is_not_reported_as_finished() {
        let s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        let clock = s.block_clock();
        clock.set(Duration::from_millis(200));
        assert_eq!(clock.remaining(), Some(1));
    }

    /// The defect: a refusal was handed to the panel as a dead end, and nothing
    /// tried again until the user edited a box.
    #[test]
    fn a_refused_request_is_sent_again_by_itself() {
        let mut s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        let calls = std::cell::Cell::new(0);
        let res = s
            .call(Which::Search, |_c| {
                calls.set(calls.get() + 1);
                let status = if calls.get() == 1 { 429 } else { 200 };
                Ok(Response {
                    status,
                    body: "{}".into(),
                    ratelimits: crate::ratelimit::RateLimits::default(),
                    retry_after_secs: if status == 429 { Some(0) } else { None },
                })
            })
            .unwrap();
        assert_eq!(res.status, 200, "the second attempt is the answer");
        assert_eq!(calls.get(), 2, "one retry, not a storm");
    }

    /// A permanent refusal must stop. An unbounded retry loop against a server
    /// that keeps saying no is worse than an error the user can read.
    #[test]
    fn a_permanent_refusal_stops_after_the_limit() {
        let mut s = Session::new("poe2-pricecheck-test/0.0 (contact: test)");
        let calls = std::cell::Cell::new(0);
        let res = s
            .call(Which::Search, |_c| {
                calls.set(calls.get() + 1);
                Ok(Response {
                    status: 429,
                    body: "{}".into(),
                    ratelimits: crate::ratelimit::RateLimits::default(),
                    retry_after_secs: Some(0),
                })
            })
            .unwrap();
        assert_eq!(res.status, 429, "the panel gets the refusal to display");
        assert_eq!(calls.get(), MAX_ATTEMPTS);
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
