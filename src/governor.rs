//! Rate limit governor.
//!
//! Two policies were measured on the live trade API (2026-12-06):
//!
//!   search  X-Rate-Limit-Policy: trade-search-request-limit
//!           X-Rate-Limit-Ip: 5:10:60,15:60:300,30:300:1800,600:21600:3600
//!   fetch   X-Rate-Limit-Policy: trade-fetch-request-limit
//!           X-Rate-Limit-Ip: 12:4:10,16:12:300,50:300:300,1000:21600:1800
//!
//! They are not interchangeable, so each has its own governor. The rules are
//! `max:window_s:penalty_s`: at most `max` requests in `window_s` seconds, and
//! exceeding them blocks the IP for `penalty_s`.
//!
//! The governor keeps a sliding window of its own requests per rule and refuses
//! to send when a window is full; it also honours a penalty the server reports
//! in `X-Rate-Limit-Ip-State`, because another program (or an earlier lunch of
//! this one) may have spent part of the budget.

use crate::ratelimit::Rule;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub struct Governor {
    /// Human-readable name, from the policy header.
    pub policy: String,
    rules: Vec<Rule>,
    /// Request times per rule, oldest first.
    hits: Vec<VecDeque<Instant>>,
    /// Set when the server reports an exhausted window.
    penalty_until: Option<Instant>,
    /// Requests this governor has sent; for reporting.
    pub sent: u64,
}

impl Governor {
    pub fn new(policy: &str) -> Governor {
        Governor {
            policy: policy.to_string(),
            rules: Vec::new(),
            hits: Vec::new(),
            penalty_until: None,
            sent: 0,
        }
    }

    /// Replaces the rules with the ones from a response. Called after every
    /// request, so the governor follows the server rather than a copy of it.
    pub fn observe(&mut self, rules: &[Rule], now: Instant) {
        self.rules = rules.to_vec();
        self.hits.resize_with(self.rules.len(), VecDeque::new);

        for (i, r) in self.rules.iter().enumerate() {
            // Drop hits that have left this rule's window.
            let window = Duration::from_secs(r.window_secs.max(1));
            while let Some(t) = self.hits[i].front() {
                if now.duration_since(*t) >= window {
                    self.hits[i].pop_front();
                } else {
                    break;
                }
            }
            // The server may know about requests we did not send: another
            // program, or an earlier run of this one. Their timestamps are
            // unknown, so they are placed at `now` — the worst case. Assuming
            // they are old would let this client overrun the window and earn a
            // real block, which costs far more than the seconds saved.
            if r.used as usize > self.hits[i].len() {
                let missing = r.used as usize - self.hits[i].len();
                for _ in 0..missing {
                    self.hits[i].push_front(now);
                }
            }
            // Only an active penalty blocks. A full window (`used == max`)
            // resolves when the oldest hit leaves it, which `wait()` computes
            // from the sliding window itself.
            if r.blocked() {
                let wait = Duration::from_secs(r.active_penalty_secs.max(1));
                let until = now + wait;
                self.penalty_until = Some(match self.penalty_until {
                    Some(prev) if prev > until => prev,
                    _ => until,
                });
            }
        }
    }

    /// Applies a block the server reported out of band. A 429 carries no rate
    /// limit headers, only `Retry-After`, so this is the only way the governor
    /// can learn about a block it earned elsewhere.
    pub fn block_for(&mut self, wait: Duration, now: Instant) {
        let until = now + wait;
        self.penalty_until = Some(match self.penalty_until {
            Some(prev) if prev > until => prev,
            _ => until,
        });
    }

    /// Remaining block, for reporting.
    pub fn blocked_for(&self, now: Instant) -> Duration {
        match self.penalty_until {
            Some(until) if until > now => until - now,
            _ => Duration::ZERO,
        }
    }

    /// How long to wait before the next request. `Duration::ZERO` means now.
    pub fn wait(&self, now: Instant) -> Duration {
        if let Some(until) = self.penalty_until {
            if until > now {
                return until - now;
            }
        }
        let mut worst = Duration::ZERO;
        for (i, r) in self.rules.iter().enumerate() {
            let window = Duration::from_secs(r.window_secs.max(1));
            let Some(ring) = self.hits.get(i) else {
                continue;
            };
            let active: Vec<&Instant> = ring
                .iter()
                .filter(|t| now.duration_since(**t) < window)
                .collect();
            if active.len() < r.max as usize {
                continue;
            }
            // Full: the request may go out when the oldest one leaves the
            // window.
            let oldest = *active[0];
            let free_at = oldest + window;
            let delta = free_at.saturating_duration_since(now);
            if delta > worst {
                worst = delta;
            }
        }
        worst
    }

    /// Records that a request was sent now.
    pub fn record(&mut self, now: Instant) {
        self.sent += 1;
        for (i, r) in self.rules.iter().enumerate() {
            if let Some(ring) = self.hits.get_mut(i) {
                ring.push_back(now);
                let window = Duration::from_secs(r.window_secs.max(1));
                while let Some(t) = ring.front() {
                    if now.duration_since(*t) >= window {
                        ring.pop_front();
                    } else {
                        break;
                    }
                }
            }
        }
    }

    /// Remaining requests in the tightest rule, for the status line.
    pub fn remaining(&self) -> Option<u32> {
        self.rules
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let used = self.hits.get(i).map(|h| h.len()).unwrap_or(0) as u32;
                r.max.saturating_sub(used.max(r.used.min(r.max)))
            })
            .min()
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search_rules() -> Vec<Rule> {
        // Measured, verbatim.
        vec![
            Rule {
                max: 5,
                window_secs: 10,
                penalty_secs: 60,
                used: 0,
                active_penalty_secs: 0,
            },
            Rule {
                max: 15,
                window_secs: 60,
                penalty_secs: 300,
                used: 0,
                active_penalty_secs: 0,
            },
            Rule {
                max: 30,
                window_secs: 300,
                penalty_secs: 1800,
                used: 0,
                active_penalty_secs: 0,
            },
            Rule {
                max: 600,
                window_secs: 21600,
                penalty_secs: 3600,
                used: 0,
                active_penalty_secs: 0,
            },
        ]
    }

    #[test]
    fn five_searches_fit_and_the_sixth_waits() {
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        g.observe(&search_rules(), t0);
        for i in 0..5 {
            let now = t0 + Duration::from_millis(i * 100);
            assert!(g.wait(now).is_zero(), "request {i} must not wait");
            g.record(now);
        }
        let now = t0 + Duration::from_millis(600);
        let wait = g.wait(now);
        assert!(wait > Duration::from_secs(9), "wait was {wait:?}");
        assert!(wait <= Duration::from_secs(10), "wait was {wait:?}");
    }

    #[test]
    fn the_window_rolls_over() {
        let mut g = Governor::new("search");
        let t0 = Instant::now();
        g.observe(&search_rules(), t0);
        for i in 0..5 {
            g.record(t0 + Duration::from_millis(i));
        }
        // Still inside the window: the sixth request waits for the oldest hit
        // to fall out of it.
        let mid = g.wait(t0 + Duration::from_secs(5));
        assert!(mid > Duration::from_secs(4), "wait was {mid:?}");
        // Just past ten seconds the oldest has expired, so there is room again.
        assert!(g.wait(t0 + Duration::from_millis(10_005)).is_zero());
    }

    #[test]
    fn a_reported_penalty_is_respected() {
        let mut g = Governor::new("search");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[0].used = 5;
        rules[0].active_penalty_secs = 60;
        g.observe(&rules, t0);
        let wait = g.wait(t0);
        assert_eq!(wait, Duration::from_secs(60), "the first penalty applies");
    }

    #[test]
    fn a_penalty_from_the_server_delays_the_next_request() {
        let mut g = Governor::new("fetch");
        let t0 = Instant::now();
        g.observe(
            &[Rule {
                max: 12,
                window_secs: 4,
                penalty_secs: 10,
                used: 12,
                active_penalty_secs: 10,
            }],
            t0,
        );
        assert_eq!(g.wait(t0), Duration::from_secs(10));
        assert!(g.wait(t0 + Duration::from_secs(11)).is_zero());
    }

    #[test]
    fn a_request_we_did_not_send_still_counts() {
        let mut g = Governor::new("search");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[0].used = 4; // four spent elsewhere
        g.observe(&rules, t0);
        assert!(g.wait(t0).is_zero());
        g.record(t0);
        assert!(
            !g.wait(t0 + Duration::from_millis(1)).is_zero(),
            "the fifth request in the window must wait"
        );
    }

    #[test]
    fn an_out_of_band_block_is_honoured() {
        // Measured: a 429 from the search endpoint carries no rate limit
        // headers at all, only `Retry-After: 509`.
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        g.observe(&search_rules(), t0);
        g.block_for(Duration::from_secs(509), t0);
        assert_eq!(g.wait(t0), Duration::from_secs(509));
        assert_eq!(
            g.wait(t0 + Duration::from_secs(500)),
            Duration::from_secs(9)
        );
        assert!(g.wait(t0 + Duration::from_secs(510)).is_zero());
    }

    #[test]
    fn a_longer_block_wins_over_a_shorter_one() {
        let mut g = Governor::new("search");
        let t0 = Instant::now();
        g.block_for(Duration::from_secs(30), t0);
        g.block_for(Duration::from_secs(10), t0);
        assert_eq!(g.wait(t0), Duration::from_secs(30), "never shorten a block");
    }

    #[test]
    fn a_full_window_waits_for_the_window_not_the_penalty() {
        // Measured behaviour: five searches in ten seconds makes the window
        // read `5:10:0`. The next request waits for the oldest hit to leave
        // the window (~10 s), not for the 60 s penalty, because no request was
        // refused.
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[0].used = 5;
        g.observe(&rules, t0);
        let wait = g.wait(t0);
        assert!(
            wait <= Duration::from_secs(10),
            "a full window must cost the window, not the penalty: {wait:?}"
        );
        assert!(
            wait > Duration::from_secs(8),
            "the oldest hit still has most of the window left: {wait:?}"
        );
    }

    #[test]
    fn fetch_and_search_policies_do_not_share_a_budget() {
        let t0 = Instant::now();
        let mut s = Governor::new("trade-search-request-limit");
        let mut f = Governor::new("trade-fetch-request-limit");
        s.observe(&search_rules(), t0);
        f.observe(
            &[Rule {
                max: 12,
                window_secs: 4,
                penalty_secs: 10,
                used: 0,
                active_penalty_secs: 0,
            }],
            t0,
        );
        for _ in 0..5 {
            s.record(t0);
        }
        assert!(!s.wait(t0 + Duration::from_millis(1)).is_zero());
        assert!(
            f.wait(t0 + Duration::from_millis(1)).is_zero(),
            "a spent search budget must not block a fetch"
        );
        assert_eq!(f.remaining(), Some(12));
    }
}
