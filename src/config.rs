use crate::error::{Error, Result};
use crate::query::{SingleValueMode, Spec};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Config {
    pub hotkey: String,
    /// Modifiers for the global hotkey: any of ctrl, alt, shift (Phase 2).
    pub hotkey_modifiers: Vec<String>,
    pub league: String,
    pub user_agent: String,
    pub ttl_hours: u64,
    pub overlay_width: u32,
    pub overlay_height: u32,
    /// Query-building settings, see `docs/ui-spec.md`.
    pub query: Spec,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hotkey: ".".to_string(),
            // Empty on purpose: the spec for this phase is a bare `.`. A
            // modifier can be added here without touching code.
            hotkey_modifiers: Vec::new(),
            league: "Standard".to_string(),
            user_agent: format!(
                "poe2-pricecheck/{} (contact: {})",
                env!("CARGO_PKG_VERSION"),
                "you@example.com"
            ),
            ttl_hours: 24,
            overlay_width: 520,
            overlay_height: 640,
            query: Spec::default(),
        }
    }
}

fn get_str(doc: &toml::Value, section: &str, key: &str) -> Option<String> {
    doc.get(section)?.get(key)?.as_str().map(|s| s.to_string())
}

fn get_u64(doc: &toml::Value, section: &str, key: &str) -> Option<u64> {
    doc.get(section)?.get(key)?.as_integer().map(|i| i as u64)
}

fn get_f64(doc: &toml::Value, section: &str, key: &str) -> Option<f64> {
    doc.get(section)?.get(key)?.as_float()
}

fn get_bool(doc: &toml::Value, section: &str, key: &str) -> Option<bool> {
    doc.get(section)?.get(key)?.as_bool()
}

fn get_str_array(doc: &toml::Value, section: &str, key: &str) -> Option<Vec<String>> {
    let arr = doc.get(section)?.get(key)?.as_array()?;
    Some(
        arr.iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
    )
}

fn get_u32_array(doc: &toml::Value, section: &str, key: &str) -> Option<Vec<u32>> {
    let arr = doc.get(section)?.get(key)?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        out.push(v.as_integer()? as u32);
    }
    Some(out)
}

impl Config {
    pub fn parse(src: &str) -> Result<Config> {
        let doc: toml::Value = src
            .parse()
            .map_err(|e: toml::de::Error| Error::Toml(e.to_string()))?;

        let mut cfg = Config::default();

        if let Some(v) = get_str(&doc, "hotkey", "key") {
            if v.is_empty() {
                return Err(Error::Config("hotkey.key must not be empty".into()));
            }
            cfg.hotkey = v;
        }
        if let Some(v) = get_str(&doc, "league", "name") {
            if v.is_empty() {
                return Err(Error::Config("league.name must not be empty".into()));
            }
            cfg.league = v;
        }
        if let Some(v) = get_str(&doc, "api", "user_agent") {
            if !v.contains('/') || !v.contains("contact:") {
                return Err(Error::Config(
                    "api.user_agent must contain an application name (name/version) and 'contact:'"
                        .into(),
                ));
            }
            cfg.user_agent = v;
        }
        if let Some(v) = get_u64(&doc, "cache", "ttl_hours") {
            if v == 0 {
                return Err(Error::Config("cache.ttl_hours must not be zero".into()));
            }
            cfg.ttl_hours = v;
        }
        if let Some(v) = get_str_array(&doc, "hotkey", "modifiers") {
            cfg.hotkey_modifiers = v;
        }
        if let Some(v) = get_u64(&doc, "overlay", "width") {
            cfg.overlay_width = v as u32;
        }
        if let Some(v) = get_u64(&doc, "overlay", "height") {
            cfg.overlay_height = v as u32;
        }

        apply_query(&doc, &mut cfg.query)?;

        cfg.query
            .validate()
            .map_err(|e| Error::Config(e.to_string()))?;

        Ok(cfg)
    }

    pub fn search_path(&self) -> String {
        format!(
            "https://www.pathofexile.com/api/trade2/search/poe2/{}",
            urlencode(&self.league)
        )
    }
}

/// Reads the `[query]` table. Every key is optional; a wrong value is an error
/// naming the key, never a silent fallback.
fn apply_query(doc: &toml::Value, spec: &mut Spec) -> Result<()> {
    if let Some(v) = get_f64(doc, "query", "range_width") {
        spec.range_width = v;
    }
    if let Some(v) = get_u32_array(doc, "query", "ratio_presets") {
        spec.ratio_presets = v;
    }
    if let Some(v) = get_bool(doc, "query", "include_by_default") {
        spec.include_by_default = v;
    }
    if let Some(v) = get_bool(doc, "query", "pseudo_include_by_default") {
        spec.pseudo_include_by_default = v;
    }
    if let Some(v) = get_str(doc, "query", "single_value_mode") {
        spec.single_value_mode = SingleValueMode::parse(&v).ok_or_else(|| {
            Error::Config(format!(
                "query.single_value_mode must be lower, higher or both, got {v:?}"
            ))
        })?;
    }
    if let Some(v) = get_u64(doc, "query", "debounce_ms") {
        spec.debounce_ms = v;
    }
    Ok(())
}

pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `config.toml` is looked for in the working directory first, then in the
/// user configuration folder. When neither exists, defaults are used.
pub fn config_paths() -> Vec<PathBuf> {
    let mut v = vec![PathBuf::from("config.toml")];
    if let Some(proj) = directories::ProjectDirs::from("dev", "poe2pricecheck", "poe2-pricecheck") {
        v.push(proj.config_dir().join("config.toml"));
    }
    v
}

pub fn load() -> Result<Config> {
    for p in config_paths() {
        if p.exists() {
            let src = std::fs::read_to_string(&p)?;
            return Config::parse(&src);
        }
    }
    Ok(Config::default())
}

pub fn load_from(p: &Path) -> Result<Config> {
    let src = std::fs::read_to_string(p)?;
    Config::parse(&src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_config_is_valid() {
        let src = include_str!("../config.example.toml");
        let cfg = Config::parse(src).expect("the example config must parse");
        assert_eq!(cfg.hotkey, ".");
        assert_eq!(cfg.league, "Standard");
        assert_eq!(cfg.ttl_hours, 24);
        assert!(cfg.user_agent.contains('/'));
    }

    #[test]
    fn defaults_are_used() {
        let cfg = Config::parse("").unwrap();
        assert_eq!(cfg.hotkey, ".");
        assert_eq!(cfg.league, "Standard");
    }

    #[test]
    fn empty_hotkey_is_rejected() {
        let err = Config::parse("[hotkey]\nkey = \"\"").unwrap_err();
        assert!(format!("{err}").contains("hotkey.key"));
    }

    #[test]
    fn user_agent_without_contact_is_rejected() {
        let err = Config::parse("[api]\nuser_agent = \"something\"").unwrap_err();
        assert!(format!("{err}").contains("contact:"));
    }

    #[test]
    fn league_is_url_encoded() {
        let cfg = Config::parse("[league]\nname = \"HC Standard\"").unwrap();
        let p = cfg.search_path();
        assert!(p.ends_with("/HC%20Standard"), "path: {p}");
    }

    #[test]
    fn broken_toml_returns_an_error() {
        assert!(Config::parse("[[[").is_err());
    }
}
