//! Tek HTTP istemcisi. Tum trade API cagrilari buradan gecer.
//!
//! Kurallar:
//! - User-Agent her zaman yapilandirmadan gelir, iletisim bilgisi icerir.
//! - Yanit basliklarindaki rate limit durumu her cagrida okunur.
//! - Polling yok; her cagri acik bir kullanici eyleminden gelir.

use crate::ratelimit::RateLimits;
use std::time::Duration;

pub struct Response {
    pub status: u16,
    pub body: String,
    pub ratelimits: RateLimits,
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
                let body = r.into_string().map_err(|e| e.to_string())?;
                Ok(Response {
                    status,
                    body,
                    ratelimits: rl,
                })
            }
            // ureq 4xx/5xx icin Err dondurur ama basliklar ve govde hala elimizde.
            Err(ureq::Error::Status(status, r)) => {
                let rl = RateLimits::parse(
                    r.header("x-rate-limit-policy"),
                    r.header("x-rate-limit-ip"),
                    r.header("x-rate-limit-ip-state"),
                );
                let body = r.into_string().unwrap_or_default();
                Ok(Response {
                    status,
                    body,
                    ratelimits: rl,
                })
            }
            Err(ureq::Error::Transport(t)) => Err(format!("tasima hatasi: {t}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agent_saklanir() {
        let c = Client::new("poe2-pricecheck/0.1 (contact: a@b.c)");
        assert!(c.user_agent().contains("contact:"));
    }

    #[test]
    fn gecersiz_url_tasima_hatasi_doner() {
        let c = Client::new("poe2-pricecheck-test/0.1 (contact: a@b.c)");
        // Cozulemeyen alan adi: panik yok, Err bekleniyor.
        let r = c.get("https://this-host-does-not-exist.invalid/x");
        assert!(r.is_err());
    }
}
