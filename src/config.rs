use crate::error::{Error, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Config {
    pub hotkey: String,
    pub league: String,
    pub user_agent: String,
    pub ttl_hours: u64,
    pub overlay_width: u32,
    pub overlay_height: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hotkey: ".".to_string(),
            league: "Standard".to_string(),
            user_agent: format!(
                "poe2-pricecheck/{} (contact: {})",
                env!("CARGO_PKG_VERSION"),
                "you@example.com"
            ),
            ttl_hours: 24,
            overlay_width: 520,
            overlay_height: 640,
        }
    }
}

fn section<'a>(doc: &'a toml::Value, key: &str) -> Option<&'a toml::Value> {
    doc.get(key)
}

fn get_str(doc: &toml::Value, sec: &str, key: &str) -> Option<String> {
    section(doc, sec)?.get(key)?.as_str().map(|s| s.to_string())
}

fn get_u64(doc: &toml::Value, sec: &str, key: &str) -> Option<u64> {
    section(doc, sec)?.get(key)?.as_integer().map(|i| i as u64)
}

impl Config {
    pub fn from_str(src: &str) -> Result<Config> {
        let doc: toml::Value = src
            .parse()
            .map_err(|e: toml::de::Error| Error::Toml(e.to_string()))?;

        let mut cfg = Config::default();

        if let Some(v) = get_str(&doc, "hotkey", "key") {
            if v.is_empty() {
                return Err(Error::Config("hotkey.key bos olamaz".into()));
            }
            cfg.hotkey = v;
        }
        if let Some(v) = get_str(&doc, "league", "name") {
            if v.is_empty() {
                return Err(Error::Config("league.name bos olamaz".into()));
            }
            cfg.league = v;
        }
        if let Some(v) = get_str(&doc, "api", "user_agent") {
            if !v.contains('/') || !v.contains("contact:") {
                return Err(Error::Config(
                    "api.user_agent uygulama adi (ad/ver) ve 'contact:' icermeli".into(),
                ));
            }
            cfg.user_agent = v;
        }
        if let Some(v) = get_u64(&doc, "cache", "ttl_hours") {
            if v == 0 {
                return Err(Error::Config("cache.ttl_hours sifir olamaz".into()));
            }
            cfg.ttl_hours = v;
        }
        if let Some(v) = get_u64(&doc, "overlay", "width") {
            cfg.overlay_width = v as u32;
        }
        if let Some(v) = get_u64(&doc, "overlay", "height") {
            cfg.overlay_height = v as u32;
        }

        Ok(cfg)
    }

    pub fn search_path(&self) -> String {
        format!(
            "https://www.pathofexile.com/api/trade2/search/poe2/{}",
            urlencode(&self.league)
        )
    }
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

/// config.toml once calisma dizininde, sonra kullanici yapilandirma
/// klasorunde aranir. Bulunamazsa varsayilanlar kullanilir.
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
            return Config::from_str(&src);
        }
    }
    Ok(Config::default())
}

pub fn load_from(p: &Path) -> Result<Config> {
    let src = std::fs::read_to_string(p)?;
    Config::from_str(&src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ornek_config_gecerli() {
        let src = include_str!("../config.example.toml");
        let cfg = Config::from_str(src).expect("ornek config ayrisabilmeli");
        assert_eq!(cfg.hotkey, ".");
        assert_eq!(cfg.league, "Standard");
        assert_eq!(cfg.ttl_hours, 24);
        assert!(cfg.user_agent.contains('/'));
    }

    #[test]
    fn varsayilanlar_kullanilir() {
        let cfg = Config::from_str("").unwrap();
        assert_eq!(cfg.hotkey, ".");
        assert_eq!(cfg.league, "Standard");
    }

    #[test]
    fn bos_hotkey_reddedilir() {
        let err = Config::from_str("[hotkey]\nkey = \"\"").unwrap_err();
        assert!(format!("{err}").contains("hotkey.key"));
    }

    #[test]
    fn temas_bilgisi_olmayan_user_agent_reddedilir() {
        let err = Config::from_str("[api]\nuser_agent = \"birsey\"").unwrap_err();
        assert!(format!("{err}").contains("contact:"));
    }

    #[test]
    fn lig_yolu_kodlanir() {
        let cfg = Config::from_str("[league]\nname = \"HC Standard\"").unwrap();
        let p = cfg.search_path();
        assert!(p.ends_with("/HC%20Standard"), "yol: {p}");
    }

    #[test]
    fn bozuk_toml_hata_doner() {
        assert!(Config::from_str("[[[").is_err());
    }
}
