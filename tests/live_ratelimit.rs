//! Live rate limit measurement. Ignored by default: it talks to the real API.
//!
//! Run with:
//!   cargo test --test live_ratelimit -- --ignored --nocapture
//!
//! What it shows: the search policy allows five requests per ten seconds.
//! Without a governor, a burst of twelve gets HTTP 200 with
//! `{"error":{"code":3,"message":"Rate limit exceeded"}}` (measured
//! 2026-12-06, before `session::Session` existed). With the governor in the
//! path, the same burst is spread over the windows and no request is refused.

use poe2_pricecheck_lib::config;
use poe2_pricecheck_lib::diag;
use poe2_pricecheck_lib::index::Index;
use poe2_pricecheck_lib::item_class;
use poe2_pricecheck_lib::parser::{self, ItemClass};
use poe2_pricecheck_lib::query::{Selection, Spec};
use poe2_pricecheck_lib::session::Session;
use poe2_pricecheck_lib::stats::Root;
use std::sync::Mutex;
use std::time::Instant;

/// Every wait the session took, as reason lines. Collected here rather than
/// read back from the log file so the attribution prints with the burst.
static _UNUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

const BURST: usize = 12;

#[test]
#[ignore = "talks to the live trade API"]
fn a_burst_of_twelve_searches_is_throttled_instead_of_refused() {
    let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
    let root = Root::parse(&body).unwrap();
    let ix = Index::build(&root);
    let text = std::fs::read_to_string("tests/corpus/clipboard/rare-belts-golem-bond.txt").unwrap();
    let first = parser::parse(&text, &ix, ItemClass::Other);
    let item = parser::parse(&text, &ix, item_class::class_of(&first.base));
    let mut sel = Selection::build(&item, &Spec::default());
    for r in &mut sel.rows {
        r.include = true;
    }

    let cfg = config::Config::default();
    // Same rule as the application: the league is chosen by `leagues::pick`,
    // and the URL is built from the name. There is no path helper any more,
    // because building a URL from the config file alone is what made a season
    // turn-over search the old league.
    let league = poe2_pricecheck_lib::leagues::pick(None, &[], &cfg.league);
    let url = format!(
        "https://www.pathofexile.com/api/trade2/search/poe2/{}",
        config::urlencode(&league)
    );
    let mut session = Session::new(&cfg.user_agent);

    // A previous run may have left a block in place. Waiting it out first is
    // part of the measurement, not a retry: starting while blocked would count
    // somebody else's penalty as this governor's failure.
    let settled = {
        let mut waited = 0u64;
        loop {
            match session.search(&url, &sel) {
                Ok(_) => break true,
                Err(e) if e.contains("429") && waited < 900 => {
                    let pause = 30;
                    waited += pause;
                    println!("  (waiting out an existing block: {} s so far)", waited);
                    std::thread::sleep(std::time::Duration::from_secs(pause));
                }
                Err(e) => {
                    println!("  could not start clean: {e}");
                    break false;
                }
            }
        }
    };
    assert!(settled, "the measurement needs a clean start");
    let waited_at_start = session.waited;

    let mut refused = 0usize;
    let mut transport = 0usize;
    let mut ok = 0usize;
    let mut totals = Vec::new();
    let start = Instant::now();

    for i in 0..BURST {
        let t = Instant::now();
        match session.search(&url, &sel) {
            Ok(r) => {
                ok += 1;
                totals.push(r.total);
                println!(
                    "  [{:>2}] ok      total={:<6} {:>6} ms",
                    i + 1,
                    r.total,
                    t.elapsed().as_millis()
                );
            }
            Err(e) if e.contains("429") || e.contains("Rate limit") => {
                refused += 1;
                println!("  [{:>2}] REFUSED (rate limit) {}", i + 1, e);
            }
            Err(e) => {
                // A reset connection is the network, not the governor. Counted
                // apart so it cannot be mistaken for a policy overrun.
                transport += 1;
                println!("  [{:>2}] TRANSPORT {}", i + 1, e);
            }
        }
    }

    let elapsed = start.elapsed();
    let burst_wait = session.waited - waited_at_start;
    println!(
        "\nburst {}: {} ok, {} rate limit refusals, {} transport errors",
        BURST, ok, refused, transport
    );
    println!(
        "  {} s elapsed, {} ms waited for windows during the burst ({} ms including the \
         clean start)",
        elapsed.as_secs(),
        burst_wait.as_millis(),
        session.waited.as_millis()
    );
    if let Some(path) = diag::log_path() {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let waits: Vec<&str> = text.lines().filter(|l| l.contains("wait search")).collect();
        let tail: Vec<&&str> = waits.iter().rev().take(BURST).collect();
        println!(
            "\n  waits attributed by the governor ({} in this log):",
            waits.len()
        );
        for line in tail.into_iter().rev() {
            println!("    {line}");
        }
    }

    println!(
        "remaining in the tightest window: search {:?} / fetch {:?}",
        session.search_remaining(),
        session.fetch_remaining()
    );

    assert_eq!(
        refused, 0,
        "the governor must not let the policy be exceeded: {refused} of {BURST} refused"
    );
    assert_eq!(
        ok + transport,
        BURST,
        "every request either succeeded or failed on the network"
    );
    // Five per ten seconds for twelve requests means at least one full window
    // of waiting, plus the 600 ms margin on each wait.
    assert!(
        burst_wait.as_millis() >= 10_000,
        "a 12 request burst must wait for at least one 10 s window, waited {:?}",
        burst_wait
    );
}
