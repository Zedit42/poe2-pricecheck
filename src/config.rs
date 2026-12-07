use crate::error::{Error, Result};

/// Project home page. Also used as the contact point in the User-Agent.
pub const REPO_URL: &str = "https://github.com/Zedit42/poe2-pricecheck";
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
    /// Panel opacity as a percentage. 100 is opaque; the default lets the game
    /// show through. `0` is clamped to `win_style::MIN_OPACITY` at use.
    pub overlay_opacity: u8,
    /// Query-building settings, see `docs/ui-spec.md`.
    pub query: Spec,
    /// How often the category window prices the chosen mechanic again, in
    /// seconds. Never below `category_panel::MIN_REFRESH_SECS`: the measured
    /// exchange policy is 5 requests per 15 s, so a shorter interval would lock
    /// the user out.
    pub category_refresh_secs: u64,
    /// Identity fields a fresh panel starts with, when the user has an opinion.
    /// `None` means "from the item's rarity" (`Scope::defaults_for`).
    pub scope_override: Option<(Option<bool>, Option<bool>, Option<bool>)>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hotkey: ".".to_string(),
            // Empty on purpose: the spec for this phase is a bare `.`. A
            // modifier can be added here without touching code.
            hotkey_modifiers: Vec::new(),
            league: "Standard".to_string(),
            // GGG asks trade API consumers to identify themselves in the
            // User-Agent. A repository address is the contact point, so the
            // application works out of the box without the user editing a
            // configuration file first.
            user_agent: format!(
                "poe2-pricecheck/{} (+{})",
                env!("CARGO_PKG_VERSION"),
                REPO_URL
            ),
            ttl_hours: 24,
            overlay_width: 520,
            overlay_height: 640,
            overlay_opacity: crate::win_style::DEFAULT_OPACITY,
            category_refresh_secs: crate::category_panel::DEFAULT_REFRESH_SECS,
            query: Spec::default(),
            scope_override: None,
        }
    }
}

/// The refresh interval, refused when it would spend the exchange budget.
///
/// The measured policy is `5:15:60,10:90:300,30:300:1800`: 5 requests per 15
/// seconds is all there is, and a one-second refresh would be locked out in
/// half a minute. Shared by the file loader and the settings window so the
/// window cannot accept a number the loader would reject.
pub fn check_category_refresh(secs: u64) -> Result<()> {
    let min = crate::category_panel::MIN_REFRESH_SECS;
    if secs < min {
        return Err(Error::Config(format!(
            "category.refresh_secs must be at least {min} s (the exchange rate limit), got {secs}"
        )));
    }
    Ok(())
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
            if !v.contains('/') || !(v.contains("contact:") || v.contains("http")) {
                return Err(Error::Config(
                    "api.user_agent must contain an application name (name/version) and a \
                     contact point ('contact:' or a URL)"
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
        if let Some(v) = get_u64(&doc, "overlay", "opacity") {
            if v > 100 {
                return Err(Error::Config(format!(
                    "overlay.opacity is a percentage, 0 to 100, got {v}"
                )));
            }
            cfg.overlay_opacity = v as u8;
        }

        if let Some(v) = get_u64(&doc, "category", "refresh_secs") {
            check_category_refresh(v)?;
            cfg.category_refresh_secs = v;
        }

        apply_query(&doc, &mut cfg.query, &mut cfg.scope_override)?;

        cfg.query
            .validate()
            .map_err(|e| Error::Config(e.to_string()))?;

        Ok(cfg)
    }

    /// How the hotkey is written in the window and the tray menu.
    pub fn hotkey_label(&self) -> String {
        if self.hotkey_modifiers.is_empty() {
            return self.hotkey.clone();
        }
        format!("{}+{}", self.hotkey_modifiers.join("+"), self.hotkey)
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
fn apply_query(
    doc: &toml::Value,
    spec: &mut Spec,
    scope: &mut Option<(Option<bool>, Option<bool>, Option<bool>)>,
) -> Result<()> {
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
    // Which identity fields a fresh panel starts with. Unset means "whatever
    // the rarity suggests", which is what makes a unique search by name and a
    // rare search by base type without the user configuring anything.
    let scope_override = (
        get_bool(doc, "query", "scope_base_type"),
        get_bool(doc, "query", "scope_item_name"),
        get_bool(doc, "query", "scope_rarity"),
    );
    if scope_override.0.is_some() || scope_override.1.is_some() || scope_override.2.is_some() {
        *scope = Some(scope_override);
    }
    if let Some(v) = get_str(doc, "query", "single_value_mode") {
        spec.single_value_mode = SingleValueMode::parse(&v).ok_or_else(|| {
            Error::Config(format!(
                "query.single_value_mode must be mean, lower, higher or both, got {v:?}"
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

/// Directory the application writes to: config.toml, state.toml, pricecheck.log.
pub fn config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "poe2pricecheck", "poe2-pricecheck")
        .map(|p| p.config_dir().to_path_buf())
}

/// The configuration file the application reads on a normal launch.
pub fn user_config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.toml"))
}

/// Writes a default `config.toml` when there is none. A first launch must not
/// ask the user a single question, so this runs before the configuration is
/// read rather than after it fails.
pub fn ensure_default() -> Result<Option<PathBuf>> {
    let Some(path) = user_config_path() else {
        return Ok(None);
    };
    if path.exists() {
        return Ok(None);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, DEFAULT_CONFIG)?;
    Ok(Some(path))
}

/// Shipped as the initial configuration file.
pub const DEFAULT_CONFIG: &str = include_str!("../config.example.toml");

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
        // The shipped file must not override the built-in User-Agent with a
        // placeholder address: a first run copies this file verbatim, so a
        // `you@example.com` in it would be what every user sends to GGG.
        assert!(
            cfg.user_agent
                .contains("github.com/Zedit42/poe2-pricecheck"),
            "the example config must leave the built-in User-Agent alone, got {:?}",
            cfg.user_agent
        );
        assert!(!cfg.user_agent.contains("example.com"));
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
        assert!(format!("{err}").contains("contact"));
    }

    #[test]
    fn league_is_url_encoded() {
        let cfg = Config::parse("[league]\nname = \"HC Standard\"").unwrap();
        let p = cfg.search_path();
        assert!(p.ends_with("/HC%20Standard"), "path: {p}");
    }

    #[test]
    fn a_refresh_below_the_rate_limit_is_rejected() {
        let err = Config::parse("[category]\nrefresh_secs = 5").unwrap_err();
        assert!(format!("{err}").contains("refresh_secs"), "{err}");
        let ok = Config::parse("[category]\nrefresh_secs = 300").unwrap();
        assert_eq!(ok.category_refresh_secs, 300);
    }

    #[test]
    fn broken_toml_returns_an_error() {
        assert!(Config::parse("[[[").is_err());
    }
}
