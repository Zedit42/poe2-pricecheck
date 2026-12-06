//! The single HTTP client. Every trade API call goes through here.
//!
//! Rules:
//! - The User-Agent always comes from the configuration and carries contact
//!   information.
//! - The rate limit state in the response headers is read on every call.
//! - No polling; every call originates from an explicit user action.

use crate::ratelimit::RateLimits;
use std::time::Duration;

pub struct Response {
    pub status: u16,
    pub body: String,
    pub ratelimits: RateLimits,
    /// `Retry-After`, in seconds. Measured: a 429 carries **no** rate limit
    /// headers at all, only this one, so a block can be learned from nowhere
    /// else.
    pub retry_after_secs: Option<u64>,
}

pub struct Client {
    agent: ureq::Agent,
    user_agent: String,
}

impl Client {
    pub fn new(user_agent: &str) -> Client {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .build();
        Client {
            agent,
            user_agent: user_agent.to_string(),
        }
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    pub fn get(&self, url: &str) -> Result<Response, String> {
        let res = self
            .agent
            .get(url)
            .set("User-Agent", &self.user_agent)
            .set("Accept", "application/json")
            .call();

        Self::finish(res)
    }

    pub fn post_json(&self, url: &str, body: &str) -> Result<Response, String> {
        let res = self
            .agent
            .post(url)
            .set("User-Agent", &self.user_agent)
            .set("Accept", "application/json")
            .set("Content-Type", "application/json")
            .send_string(body);

        Self::finish(res)
    }

    fn finish(res: Result<ureq::Response, ureq::Error>) -> Result<Response, String> {
        match res {
            Ok(r) => {
                let status = r.status();
                let rl = RateLimits::parse(
                    r.header("x-rate-limit-policy"),
                    r.header("x-rate-limit-ip"),
                    r.header("x-rate-limit-ip-state"),
                );
                let retry = retry_after(&r);
                let body = r.into_string().map_err(|e| e.to_string())?;
                Ok(Response {
                    status,
                    body,
                    ratelimits: rl,
                    retry_after_secs: retry,
                })
            }
            // ureq returns Err for 4xx/5xx, but the headers and body are still
            // available to us.
            Err(ureq::Error::Status(status, r)) => {
                let rl = RateLimits::parse(
                    r.header("x-rate-limit-policy"),
                    r.header("x-rate-limit-ip"),
                    r.header("x-rate-limit-ip-state"),
                );
                let retry = retry_after(&r);
                let body = r.into_string().unwrap_or_default();
                Ok(Response {
                    status,
                    body,
                    ratelimits: rl,
                    retry_after_secs: retry,
                })
            }
            Err(ureq::Error::Transport(t)) => Err(format!("transport error: {t}")),
        }
    }
}

/// Reads `Retry-After` as whole seconds. An HTTP-date form is legal but was
/// never observed here; it is ignored rather than guessed at.
fn retry_after(r: &ureq::Response) -> Option<u64> {
    r.header("retry-after")?.trim().parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_is_kept() {
        let c = Client::new("poe2-pricecheck/0.1 (contact: a@b.c)");
        assert!(c.user_agent().contains("contact:"));
    }

    #[test]
    fn invalid_url_returns_a_transport_error() {
        let c = Client::new("poe2-pricecheck-test/0.1 (contact: a@b.c)");
        // An unresolvable host name: no panic, an Err is expected.
        let r = c.get("https://this-host-does-not-exist.invalid/x");
        assert!(r.is_err());
    }
}
