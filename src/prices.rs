//! The live result count behind the overlay.
//!
//! One background thread owns the only `Session` in the process, so the two
//! rate limit governors have exactly one copy between them. The overlay never
//! sends a request itself: it posts the current selection and reads whatever
//! answer is waiting.
//!
//! Requests are coalesced, not queued. While the user edits a row the overlay
//! may post ten selections in two seconds; the thread waits for the configured
//! quiet period and then asks about the last one only. A queue would spend the
//! search budget on selections nobody is looking at any more.

use crate::config::Config;
use crate::fetch;
use crate::query::Selection;
use crate::session::Session;
use crate::trade::{self, PriceSummary};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many listings the panel's block shows. Six rows fit under the mod grid
/// without pushing the footer off; the task calls for five or six and the sixth
/// is the one that shows a second currency.
pub const RECENT_ROWS: usize = 6;

/// What one search produced, and how much it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub total: u64,
    pub listings: usize,
    pub price: Option<PriceSummary>,
    /// The newest few listings, cheapest first: what the panel's block shows.
    /// Empty when nothing priced came back.
    pub recent: Vec<crate::trade::Recent>,
    pub error: Option<String>,
    /// Time spent asleep waiting for rate limit windows, for this request.
    pub waited_ms: u128,
    /// Search plus fetch, wall clock.
    pub took_ms: u128,
}

pub struct Client {
    tx: Sender<Selection>,
    /// The league in use. Replaced when the settings window changes it: the
    /// worker thread reads it per request, so a change takes effect on the next
    /// search instead of needing a restart.
    league: Arc<std::sync::Mutex<String>>,
    rx: Receiver<Outcome>,
    /// False once the worker thread has returned.
    alive: Arc<AtomicBool>,
    /// The rate limit block, so the panel can count it down instead of
    /// showing "searching..." for the whole wait.
    block: Arc<crate::session::BlockClock>,
}

impl Client {
    /// Starts the thread. `wake` is repainted when an answer arrives: without
    /// it the window would only show the result at the next unrelated frame.
    pub fn spawn(cfg: &Config, wake: egui::Context) -> Client {
        let (tx, inbox) = channel::<Selection>();
        let (outbox, rx) = channel::<Outcome>();
        let alive = Arc::new(AtomicBool::new(true));
        let thread_alive = alive.clone();
        let cfg = cfg.clone();
        // The clock is created here, before the thread, and shared with the
        // session inside it: whoever draws the panel needs the same object the
        // worker is writing into.
        let block = Arc::new(crate::session::BlockClock::default());
        let thread_block = Arc::clone(&block);
        let league = Arc::new(std::sync::Mutex::new(cfg.league.clone()));
        let thread_league = Arc::clone(&league);

        std::thread::spawn(move || {
            let mut session = Session::with_block(&cfg.user_agent, thread_block);
            // Repainting from the worker is what makes the countdown move. The
            // panel has no tick of its own, by design: an idle tool draws
            // nothing, so the only frames that exist are the ones something
            // asked for.
            let wake_for_clock = wake.clone();
            session.set_wake(move || {
                wake_for_clock.request_repaint_of(egui::ViewportId::from_hash_of(
                    crate::overlay_ui::VIEWPORT,
                ));
            });
            let league = thread_league;
            let quiet = Duration::from_millis(cfg.query.debounce_ms);

            while let Ok(first) = inbox.recv() {
                let Some(sel) = coalesce(first, &inbox, quiet) else {
                    break;
                };
                let began = Instant::now();
                let before = session.waited;
                let url = format!(
                    "https://www.pathofexile.com/api/trade2/search/poe2/{}",
                    crate::config::urlencode(&league.lock().map(|l| l.clone()).unwrap_or_default())
                );
                let mut o = run_one(&mut session, &url, &sel);
                o.waited_ms = session.waited.saturating_sub(before).as_millis();
                o.took_ms = began.elapsed().as_millis();
                if outbox.send(o).is_err() {
                    break;
                }
                wake.request_repaint();
            }
            thread_alive.store(false, Ordering::Relaxed);
        });

        Client {
            tx,
            rx,
            alive,
            block,
            league: league.clone(),
        }
    }

    /// Asks for a count. Never blocks.
    pub fn request(&self, sel: &Selection) {
        let _ = self.tx.send(sel.clone());
    }

    /// The newest answer, if one arrived since the last call. Older answers
    /// are dropped: only the latest state is worth showing.
    pub fn latest(&self) -> Option<Outcome> {
        let mut newest = self.rx.try_recv().ok();
        while let Ok(next) = self.rx.try_recv() {
            newest = Some(next);
        }
        newest
    }

    /// The league changed in the settings window. The next search uses it.
    pub fn set_league(&self, _path: String) {
        if let Ok(mut l) = self.league.lock() {
            *l = league_from_path(&_path);
        }
    }

    /// Seconds left on the rate limit block, or `None` when nothing is
    /// blocked. Read every frame by the panel.
    pub fn blocked_for(&self) -> Option<u64> {
        self.block.remaining()
    }

    /// False once the worker thread has died. The overlay reports it once
    /// rather than waiting for an answer that will never come.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }
}

/// Waits out the quiet period and returns the selection to search for.
///
/// While the user drags a value box the overlay posts a selection per frame.
/// Everything that arrives during the quiet window replaces its predecessor,
/// so exactly one request is made and it is about the last state on screen.
/// Returns `None` when the channel closed, which is the thread's exit signal.
fn coalesce<T>(first: T, inbox: &Receiver<T>, quiet: Duration) -> Option<T> {
    let mut latest = first;
    loop {
        match inbox.recv_timeout(quiet) {
            Ok(next) => latest = next,
            Err(RecvTimeoutError::Timeout) => return Some(latest),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn run_one(session: &mut Session, url: &str, sel: &Selection) -> Outcome {
    let found = match session.search(url, sel) {
        Ok(f) => f,
        Err(e) => {
            return Outcome {
                total: 0,
                listings: 0,
                price: None,
                recent: Vec::new(),
                error: Some(e),
                waited_ms: 0,
                took_ms: 0,
            }
        }
    };

    let page = trade::first_page(&found.hashes);
    if page.is_empty() {
        return Outcome {
            total: found.total,
            listings: 0,
            price: None,
            recent: Vec::new(),
            error: None,
            waited_ms: 0,
            took_ms: 0,
        };
    }

    let Some(u) = fetch::fetch_url(&page, &found.query_id) else {
        return Outcome {
            total: found.total,
            listings: 0,
            price: None,
            recent: Vec::new(),
            error: Some("page too large for one fetch".into()),
            waited_ms: 0,
            took_ms: 0,
        };
    };

    match session.fetch(&u) {
        Ok(listings) => Outcome {
            total: found.total,
            listings: listings.len(),
            price: trade::price_summary(&listings),
            recent: trade::recent(&listings, crate::age::now_secs(), RECENT_ROWS),
            error: None,
            waited_ms: 0,
            took_ms: 0,
        },
        // A failed fetch still leaves a usable total: the search succeeded, so
        // the count is real even if no price is.
        Err(e) => Outcome {
            total: found.total,
            listings: 0,
            price: None,
            recent: Vec::new(),
            error: Some(e),
            waited_ms: 0,
            took_ms: 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_selection_of_a_burst_is_searched() {
        // Ten edits inside the quiet window must cost one search, not ten.
        let (tx, rx) = channel::<u32>();
        for i in 1..=10 {
            tx.send(i).unwrap();
        }
        let got = coalesce(0u32, &rx, Duration::from_millis(10));
        assert_eq!(got, Some(10), "the last state on screen wins");
    }

    #[test]
    fn a_closed_channel_ends_the_thread() {
        let (tx, rx) = channel::<u32>();
        drop(tx);
        assert_eq!(coalesce(0u32, &rx, Duration::from_millis(5)), None);
    }

    #[test]
    fn a_quiet_channel_returns_after_the_quiet_period() {
        let (tx, rx) = channel::<u32>();
        tx.send(1).unwrap();
        let began = Instant::now();
        assert_eq!(coalesce(0u32, &rx, Duration::from_millis(60)), Some(1));
        assert!(began.elapsed() >= Duration::from_millis(55));
    }

    #[test]
    fn an_outcome_carries_both_a_count_and_a_cost() {
        let o = Outcome {
            total: 34,
            listings: 10,
            price: None,
            recent: Vec::new(),
            error: None,
            waited_ms: 0,
            took_ms: 250,
        };
        assert_eq!(o.total, 34);
        assert!(o.error.is_none());
    }
}

/// The league name out of a search path, which is where the settings window
/// hands it over. Kept small and tested: a wrong league is a 404 on every
/// search, and the panel would look merely empty.
fn league_from_path(path: &str) -> String {
    let tail = path.rsplit('/').next().unwrap_or("");
    percent_decode(tail)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod league_tests {
    use super::*;

    #[test]
    fn the_league_is_read_back_out_of_the_path() {
        assert_eq!(
            league_from_path("https://www.pathofexile.com/api/trade2/search/poe2/Standard"),
            "Standard"
        );
        assert_eq!(
            league_from_path(
                "https://www.pathofexile.com/api/trade2/search/poe2/Runes%20of%20Aldur"
            ),
            "Runes of Aldur"
        );
    }
}
