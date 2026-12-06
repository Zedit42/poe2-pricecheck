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

/// What a wait is for. A wait is never opaque: the caller logs which rule was
/// full and how long it still needs, which is the only way to tell a real
/// policy window apart from a phantom hit learned from the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    /// The IP is blocked. Costs the penalty, and only a refusal causes this.
    Penalty,
    /// A window holds its maximum. The request waits for the oldest hit to
    /// leave it.
    WindowFull,
}

/// One pending wait, with the rule that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wait {
    pub policy: String,
    pub kind: WaitKind,
    /// `max:window:penalty` of the rule that is full, `None` for a penalty
    /// that arrived out of band (a 429, which carries no rule headers).
    pub rule: Option<Rule>,
    /// How long until the request may go out.
    pub free_in: Duration,
    /// How many of the hits in that window this client did not send, which
    /// is how a phantom hit is told from a real one.
    pub unseen_hits: usize,
}

pub struct Governor {
    /// Human-readable name, from the policy header.
    pub policy: String,
    rules: Vec<Rule>,
    /// Request times per rule, oldest first. Includes hits the server knew
    /// about but this process did not send (see `own` for those).
    hits: Vec<VecDeque<Instant>>,
    /// The subset of `hits` this process really sent. The difference is what
    /// the server knew and we did not, which is the only honest way to say
    /// whether a wait is our own doing.
    own: Vec<VecDeque<Instant>>,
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
            own: Vec::new(),
            penalty_until: None,
            sent: 0,
        }
    }

    /// Replaces the rules with the ones from a response. Called after every
    /// request, so the governor follows the server rather than a copy of it.
    pub fn observe(&mut self, rules: &[Rule], now: Instant) {
        self.rules = rules.to_vec();
        self.hits.resize_with(self.rules.len(), VecDeque::new);
        self.own.resize_with(self.rules.len(), VecDeque::new);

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
            while let Some(t) = self.own[i].front() {
                if now.duration_since(*t) >= window {
                    self.own[i].pop_front();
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
        self.wait_reason(now)
            .map(|w| w.free_in)
            .unwrap_or(Duration::ZERO)
    }

    /// The same decision as `wait()`, but saying *why*: which policy, which
    /// rule, how much of the window is left, and whether the wait is a penalty
    /// or a full window.
    ///
    /// Without this a slow request looks like a bug in the client. Measured
    /// 2026-12-08: a twelve request burst waited 58 s in total, and the only
    /// way to attribute that was to print the rule on every wait.
    pub fn wait_reason(&self, now: Instant) -> Option<Wait> {
        if let Some(until) = self.penalty_until {
            if until > now {
                return Some(Wait {
                    policy: self.policy.clone(),
                    kind: WaitKind::Penalty,
                    rule: None,
                    free_in: until - now,
                    unseen_hits: 0,
                });
            }
        }
        let mut worst: Option<Wait> = None;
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
            let unseen = (r.used as usize).saturating_sub(self.sent_in_window(i, now));
            if worst.as_ref().is_none_or(|w| delta > w.free_in) {
                worst = Some(Wait {
                    policy: self.policy.clone(),
                    kind: WaitKind::WindowFull,
                    rule: Some(r.clone()),
                    free_in: delta,
                    unseen_hits: unseen,
                });
            }
        }
        worst
    }

    /// Hits inside this rule's window that came from `record`, i.e. requests
    /// this process really sent.
    fn sent_in_window(&self, i: usize, now: Instant) -> usize {
        let Some(r) = self.rules.get(i) else {
            return 0;
        };
        let window = Duration::from_secs(r.window_secs.max(1));
        self.own
            .get(i)
            .map(|ring| {
                ring.iter()
                    .filter(|t| now.duration_since(**t) < window)
                    .count()
            })
            .unwrap_or(0)
    }

    /// Records that a request was sent now.
    pub fn record(&mut self, now: Instant) {
        self.sent += 1;
        for (i, r) in self.rules.iter().enumerate() {
            if let Some(ring) = self.own.get_mut(i) {
                ring.push_back(now);
            }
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

    #[test]
    fn a_full_window_names_the_rule_that_is_full() {
        // The 58 s question: a wait must say which window caused it.
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[0].used = 5;
        g.observe(&rules, t0);
        let w = g
            .wait_reason(t0)
            .expect("a full window must report a reason");
        assert_eq!(w.kind, WaitKind::WindowFull);
        let r = w.rule.expect("a full window has a rule");
        assert_eq!(r.max, 5);
        assert_eq!(r.window_secs, 10);
        assert_eq!(w.policy, "trade-search-request-limit");
        assert!(w.free_in <= Duration::from_secs(10), "{:?}", w.free_in);
        assert_eq!(
            w.unseen_hits, 5,
            "all five hits came from the server, none from this process"
        );
    }

    #[test]
    fn a_penalty_is_reported_as_a_penalty_not_a_window() {
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        g.block_for(Duration::from_secs(509), t0);
        let w = g.wait_reason(t0).unwrap();
        assert_eq!(w.kind, WaitKind::Penalty);
        assert_eq!(w.free_in, Duration::from_secs(509));
        assert!(
            w.rule.is_none(),
            "a 429 carries no rule headers, so there is no rule to name"
        );
    }

    #[test]
    fn our_own_hits_are_not_counted_as_unseen() {
        // Four requests this process sent, plus one the server knew about.
        // Only the server's one is "unseen"; without that split the log would
        // blame the server for our own traffic.
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        g.observe(&search_rules(), t0);
        for i in 0..4 {
            g.record(t0 + Duration::from_millis(i));
        }
        let mut rules = search_rules();
        rules[0].used = 5;
        g.observe(&rules, t0 + Duration::from_millis(10));
        let w = g.wait_reason(t0 + Duration::from_millis(20)).unwrap();
        assert_eq!(w.kind, WaitKind::WindowFull);
        assert_eq!(w.unseen_hits, 1, "four of the five were ours");
    }

    #[test]
    fn no_wait_means_no_reason() {
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        g.observe(&search_rules(), t0);
        assert!(g.wait_reason(t0).is_none());
    }

    /// CHARACTERISATION, not a guarantee: this pins what the governor does
    /// today with a phantom hit, so the proposal in `BACKLOG.md` can be judged
    /// against a measurement instead of a guess.
    ///
    /// The server reports fifteen of fifteen spent in the 60 s window. None of
    /// them were sent by this process, so their timestamps are unknown and
    /// they are stamped at `now`. The consequence is a wait of a whole window,
    /// which is the worst case and is deliberate.
    #[test]
    fn a_phantom_hit_costs_a_whole_window() {
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[1].used = 15; // the 15/60 window, none of it ours
        g.observe(&rules, t0);
        let w = g
            .wait_reason(t0)
            .expect("a full window must report a reason");
        assert_eq!(w.kind, WaitKind::WindowFull);
        assert_eq!(w.rule.as_ref().unwrap().window_secs, 60);
        assert_eq!(w.unseen_hits, 15, "every hit was somebody else's");
        assert!(
            w.free_in > Duration::from_secs(59),
            "a phantom hit is stamped at now, so it costs the whole window: {:?}",
            w.free_in
        );
    }

    /// A defect, measured here so the fix can be checked against it.
    ///
    /// The server's own count can go *down* when its window rolls over. The
    /// phantoms this governor synthesised stay put, so the governor keeps
    /// waiting for room the server has already granted. Observed in the live
    /// burst on 2026-12-08 as one 38.9 s wait that no rule justified.
    #[test]
    fn a_phantom_outlives_the_server_count_that_created_it() {
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[1].used = 15;
        g.observe(&rules, t0);
        assert!(g.wait_reason(t0).is_some(), "full at t0");

        // The server's window rolls over: three of fifteen remain.
        let later = t0 + Duration::from_secs(5);
        let mut rolled = search_rules();
        rolled[1].used = 3;
        g.observe(&rolled, later);
        assert!(
            g.wait_reason(later).is_some(),
            "DEFECT: the server granted room, the governor still waits"
        );
    }

    /// The 21600 s window is not the cause of the 58 s burst, and this says so
    /// with numbers: 220 of 600 leaves room, and 600 spent would cost hours,
    /// not seconds.
    #[test]
    fn the_six_hour_window_cannot_explain_a_seconds_long_wait() {
        let mut g = Governor::new("trade-search-request-limit");
        let t0 = Instant::now();
        let mut rules = search_rules();
        rules[3].used = 220; // measured value in the live state header
        g.observe(&rules, t0);
        assert!(g.wait_reason(t0).is_none(), "220 of 600 leaves room");

        let mut full = search_rules();
        full[3].used = 600;
        let mut g2 = Governor::new("trade-search-request-limit");
        g2.observe(&full, t0);
        let w = g2.wait_reason(t0).unwrap();
        assert!(
            w.free_in > Duration::from_secs(3600),
            "a full six hour window costs hours, so a 38 s wait came from a \
             shorter one: {:?}",
            w.free_in
        );
    }
}
