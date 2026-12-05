//! GGG trade API rate limit basliklarini ayristirir.
//!
//! Bicim: `X-Rate-Limit-<rule>: <max>:<window_sn>:<ceza_sn>,<max>:<...>,...`
//! Durum: `X-Rate-Limit-<rule>-State: <kullanilan>:<window_sn>:<aktif_ceza_sn>,...`
//!
//! Kurallar ile durum ayni sirada gelir. Bu modul istek atmaz, yalnizca
//! basliklari okur ve bekleme karari verir.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub max: u32,
    pub window_secs: u64,
    pub penalty_secs: u64,
    pub used: u32,
}

impl Rule {
    pub fn remaining(&self) -> u32 {
        self.max.saturating_sub(self.used)
    }

    pub fn exhausted(&self) -> bool {
        self.used >= self.max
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
            let used = states.get(i).map(|s| s.0).unwrap_or(0);
            rules.push(Rule {
                max: *max as u32,
                window_secs: *window,
                penalty_secs: *penalty,
                used: used as u32,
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

    /// Dolu kural varsa, ceza suresi kadar bekleme onerir.
    pub fn suggested_wait(&self) -> Option<Duration> {
        self.rules
            .iter()
            .filter(|r| r.exhausted())
            .map(|r| Duration::from_secs(r.penalty_secs.max(1)))
            .max()
    }

    /// En dar kural: kalan istek sayisi en az olan.
    pub fn tightest(&self) -> Option<&Rule> {
        self.rules.iter().min_by_key(|r| r.remaining())
    }

    pub fn describe(&self) -> String {
        if self.rules.is_empty() {
            return "rate limit basligi yok".to_string();
        }
        let mut out = String::new();
        if let Some(p) = &self.policy {
            out.push_str(&format!("policy={p} "));
        }
        let parts: Vec<String> = self
            .rules
            .iter()
            .map(|r| format!("{}/{}@{window}s", r.used, r.max, window = r.window_secs))
            .collect();
        out.push_str(&parts.join(" "));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Gercek yanitlardan alinan basliklar (t187 degil, bu proje icin alindi).
    const SEARCH_LIMIT: &str = "5:10:60,15:60:300,30:300:1800,600:21600:3600";
    const SEARCH_STATE: &str = "1:10:0,2:60:0,2:300:0,220:21600:0";
    const FETCH_LIMIT: &str = "12:4:10,16:12:300,50:300:300,1000:21600:1800";

    #[test]
    fn arama_basliklari_ayrisir() {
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
    fn durum_yoksa_kullanim_sifir() {
        let rl = RateLimits::parse(None, Some(FETCH_LIMIT), None);
        assert_eq!(rl.rules.len(), 4);
        assert!(rl.rules.iter().all(|r| r.used == 0));
        assert!(rl.rules.iter().all(|r| !r.exhausted()));
    }

    #[test]
    fn dolu_kural_bekleme_verir() {
        let rl = RateLimits::parse(None, Some("5:10:60,15:60:300"), Some("5:10:0,3:60:0"));
        assert!(rl.rules[0].exhausted());
        assert!(!rl.rules[1].exhausted());
        assert_eq!(rl.suggested_wait(), Some(Duration::from_secs(60)));
    }

    #[test]
    fn bos_kural_bekleme_vermez() {
        let rl = RateLimits::parse(None, Some("5:10:60"), Some("2:10:0"));
        assert_eq!(rl.suggested_wait(), None);
    }

    #[test]
    fn bozuk_baslik_panik_yapmaz() {
        let rl = RateLimits::parse(Some("x"), Some("abc,,5:10"), Some(""));
        assert!(rl.rules.is_empty());
        assert!(rl.is_empty());
    }

    #[test]
    fn en_dar_kural_bulunur() {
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
