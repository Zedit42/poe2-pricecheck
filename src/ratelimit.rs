//! Parses the GGG trade API rate limit headers.
//!
//! Format: `X-Rate-Limit-Ip: <max>:<window_s>:<penalty_s>,<max>:<...>,...`
//! State:  `X-Rate-Limit-Ip-State: <used>:<window_s>:<active_penalty_s>,...`
//!
//! Rules and state arrive in the same order. This module never sends a
//! request; it only reads the headers and decides whether to wait.
//!
//! The two numbers mean different things and must not be confused:
//!
//!   `penalty_s`         how long the IP is blocked *if* this window is
//!                       exceeded. A property of the rule.
//!   `active_penalty_s`  how long the block still lasts, right now. Zero
//!                       unless a request was actually refused.
//!
//! Measured (2026-12-06): with `used == max` the state reads `5:10:0`, i.e.
//! the window is full but `active_penalty_s` is 0 and the next request is
//! served as soon as the window rolls over. Treating `used == max` as a
//! penalty made the client sleep 60 s instead of the ~9 s the window needed.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub max: u32,
    pub window_secs: u64,
    /// Block duration if this window is exceeded. A property of the rule.
    pub penalty_secs: u64,
    pub used: u32,
    /// Block duration still in effect. Zero unless a request was refused.
    pub active_penalty_secs: u64,
}

impl Rule {
    pub fn remaining(&self) -> u32 {
        self.max.saturating_sub(self.used)
    }

    /// The window is full. Not a block: the next request waits for the oldest
    /// hit to leave the window.
    pub fn exhausted(&self) -> bool {
        self.used >= self.max
    }

    /// The IP is blocked right now. This, and only this, costs a penalty.
    pub fn blocked(&self) -> bool {
        self.active_penalty_secs > 0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RateLimits {
    pub policy: Option<String>,
    pub rules: Vec<Rule>,
}

fn parse_triplets(s: &str) -> Vec<(u64, u64, u64)> {
    s.split(',')
        .filter_map(|part| {
            let mut it = part.trim().split(':');
            let a = it.next()?.trim().parse::<u64>().ok()?;
            let b = it.next()?.trim().parse::<u64>().ok()?;
            let c = it.next()?.trim().parse::<u64>().ok()?;
            Some((a, b, c))
        })
        .collect()
}

impl RateLimits {
    pub fn parse(policy: Option<&str>, limit: Option<&str>, state: Option<&str>) -> Self {
        let limits = limit.map(parse_triplets).unwrap_or_default();
        let states = state.map(parse_triplets).unwrap_or_default();

        let mut rules = Vec::with_capacity(limits.len());
        for (i, (max, window, penalty)) in limits.iter().enumerate() {
            let state = states.get(i);
            rules.push(Rule {
                max: *max as u32,
                window_secs: *window,
                penalty_secs: *penalty,
                used: state.map(|s| s.0 as u32).unwrap_or(0),
                active_penalty_secs: state.map(|s| s.2).unwrap_or(0),
            });
        }

        RateLimits {
            policy: policy.map(|p| p.to_string()),
            rules,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// How long the server says we are blocked. `None` when we are not: a full
    /// window is not a block, and `active_penalty_secs` is the only field that
    /// says otherwise.
    pub fn suggested_wait(&self) -> Option<Duration> {
        self.rules
            .iter()
            .filter(|r| r.blocked())
            .map(|r| Duration::from_secs(r.active_penalty_secs.max(1)))
            .max()
    }

    /// The tightest rule: the one with the fewest requests left.
    pub fn tightest(&self) -> Option<&Rule> {
        self.rules.iter().min_by_key(|r| r.remaining())
    }

    pub fn describe(&self) -> String {
        if self.rules.is_empty() {
            return "no rate limit header".to_string();
        }
        let mut out = String::new();
        if let Some(p) = &self.policy {
            out.push_str(&format!("policy={p} "));
        }
        let parts: Vec<String> = self
            .rules
            .iter()
            .map(|r| format!("{}/{}@{}s", r.used, r.max, r.window_secs))
            .collect();
        out.push_str(&parts.join(" "));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real headers taken from live responses (measured for this project).
    const SEARCH_LIMIT: &str = "5:10:60,15:60:300,30:300:1800,600:21600:3600";
    const SEARCH_STATE: &str = "1:10:0,2:60:0,2:300:0,220:21600:0";
    const FETCH_LIMIT: &str = "12:4:10,16:12:300,50:300:300,1000:21600:1800";

    #[test]
    fn search_headers_are_parsed() {
        let rl = RateLimits::parse(
            Some("trade-search-request-limit"),
            Some(SEARCH_LIMIT),
            Some(SEARCH_STATE),
        );
        assert_eq!(rl.rules.len(), 4);
        assert_eq!(rl.rules[0].max, 5);
        assert_eq!(rl.rules[0].window_secs, 10);
        assert_eq!(rl.rules[0].penalty_secs, 60);
        assert_eq!(rl.rules[0].used, 1);
        assert_eq!(rl.rules[0].remaining(), 4);
        assert_eq!(rl.policy.as_deref(), Some("trade-search-request-limit"));
    }

    #[test]
    fn missing_state_means_zero_usage() {
        let rl = RateLimits::parse(None, Some(FETCH_LIMIT), None);
        assert_eq!(rl.rules.len(), 4);
        assert!(rl.rules.iter().all(|r| r.used == 0));
        assert!(rl.rules.iter().all(|r| !r.exhausted()));
    }

    #[test]
    fn a_full_window_is_not_a_block() {
        // Measured: `5:10:0` means the window holds five of five, and the
        // third field is 0, so nothing is being blocked.
        let rl = RateLimits::parse(None, Some("5:10:60,15:60:300"), Some("5:10:0,3:60:0"));
        assert!(rl.rules[0].exhausted());
        assert!(!rl.rules[0].blocked());
        assert_eq!(rl.suggested_wait(), None, "a full window costs no penalty");
    }

    #[test]
    fn an_active_penalty_is_reported() {
        let rl = RateLimits::parse(None, Some("5:10:60"), Some("5:10:47"));
        assert!(rl.rules[0].blocked());
        assert_eq!(rl.suggested_wait(), Some(Duration::from_secs(47)));
    }

    #[test]
    fn no_exhausted_rule_yields_no_wait() {
        let rl = RateLimits::parse(None, Some("5:10:60"), Some("2:10:0"));
        assert_eq!(rl.suggested_wait(), None);
    }

    #[test]
    fn malformed_header_does_not_panic() {
        let rl = RateLimits::parse(Some("x"), Some("abc,,5:10"), Some(""));
        assert!(rl.rules.is_empty());
        assert!(rl.is_empty());
    }

    #[test]
    fn tightest_rule_is_found() {
        let rl = RateLimits::parse(
            None,
            Some(FETCH_LIMIT),
            Some("1:4:0,1:12:0,1:300:0,243:21600:0"),
        );
        let t = rl.tightest().unwrap();
        assert_eq!(t.max, 12);
        assert_eq!(t.used, 1);
    }
}
