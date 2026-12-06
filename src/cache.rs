//! Cache for the `trade2/data/*` files.
//!
//! Each file is stored as raw JSON; parsing is left to the caller. They are
//! large (855 KB / 187 KB / 184 KB), which is why a cache is mandatory.

use crate::error::{Error, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const NAMES: [&str; 3] = ["stats", "items", "static"];

pub fn url_for(name: &str) -> Option<&'static str> {
    match name {
        "stats" => Some("https://www.pathofexile.com/api/trade2/data/stats"),
        "items" => Some("https://www.pathofexile.com/api/trade2/data/items"),
        "static" => Some("https://www.pathofexile.com/api/trade2/data/static"),
        "leagues" => Some("https://www.pathofexile.com/api/trade2/data/leagues"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
    ttl: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Missing,
    Fresh(u64),
    Stale(u64),
}

impl Freshness {
    pub fn usable(&self) -> bool {
        matches!(self, Freshness::Fresh(_))
    }
}

impl Cache {
    pub fn new(root: PathBuf, ttl_hours: u64) -> Cache {
        Cache {
            root,
            ttl: Duration::from_secs(ttl_hours.saturating_mul(3600).max(60)),
        }
    }

    /// Default cache directory for the current platform.
    pub fn default_root() -> Result<PathBuf> {
        let proj = directories::ProjectDirs::from("dev", "poe2pricecheck", "poe2-pricecheck")
            .ok_or_else(|| Error::Config("could not determine the cache directory".into()))?;
        Ok(proj.cache_dir().join("data"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}.json"))
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    pub fn read(&self, name: &str) -> Result<String> {
        let p = self.path(name);
        if !p.exists() {
            return Err(Error::Config(format!(
                "cache missing: {} (run `data --refresh` first)",
                p.display()
            )));
        }
        Ok(std::fs::read_to_string(p)?)
    }

    pub fn write(&self, name: &str, body: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.root)?;
        let p = self.path(name);
        // Write to a temporary file first, then rename: an interrupted download
        // must never leave a half-written cache entry behind.
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, &p)?;
        Ok(p)
    }

    pub fn freshness(&self, name: &str) -> Freshness {
        let p = self.path(name);
        match std::fs::metadata(&p).and_then(|m| m.modified()) {
            Ok(modified) => {
                let age = SystemTime::now()
                    .duration_since(modified)
                    .unwrap_or(Duration::ZERO);
                if age <= self.ttl {
                    Freshness::Fresh(age.as_secs())
                } else {
                    Freshness::Stale(age.as_secs())
                }
            }
            Err(_) => Freshness::Missing,
        }
    }

    pub fn size_of(&self, name: &str) -> Option<u64> {
        std::fs::metadata(self.path(name)).ok().map(|m| m.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("poe2pc-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn unknown_name_yields_no_url() {
        assert!(url_for("stats").is_some());
        assert!(url_for("items").is_some());
        assert!(url_for("static").is_some());
        assert!(url_for("hack").is_none());
    }

    #[test]
    fn write_read_roundtrip() {
        let root = tmp_root("rw");
        let c = Cache::new(root.clone(), 24);
        c.write("stats", "{\"result\":[]}").unwrap();
        assert_eq!(c.read("stats").unwrap(), "{\"result\":[]}");
        assert!(c.exists("stats"));
        assert_eq!(c.size_of("stats"), Some(13));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reading_a_missing_file_errors() {
        let root = tmp_root("miss");
        let c = Cache::new(root.clone(), 24);
        let e = c.read("items").unwrap_err();
        assert!(format!("{e}").contains("cache missing"), "{e}");
        assert_eq!(c.freshness("items"), Freshness::Missing);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fresh_and_stale_are_distinguished() {
        let root = tmp_root("fresh");
        let c = Cache::new(root.clone(), 24);
        c.write("static", "{}").unwrap();
        assert!(matches!(c.freshness("static"), Freshness::Fresh(_)));
        assert!(c.freshness("static").usable());

        // A TTL of zero is clamped to a 60 second floor so the entry does not
        // go stale instantly by accident. Verify that behaviour explicitly.
        let c0 = Cache::new(root.clone(), 0);
        assert!(c0.ttl >= Duration::from_secs(60));
        assert!(c0.freshness("static").usable());

        // Real staleness: move the modification time into the past.
        let f = std::fs::File::options()
            .write(true)
            .open(c.path("static"))
            .unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(100 * 3600))
            .unwrap();
        assert!(matches!(c.freshness("static"), Freshness::Stale(_)));
        assert!(!c.freshness("static").usable());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn interrupted_download_does_not_corrupt_the_cache() {
        let root = tmp_root("atomic");
        let c = Cache::new(root.clone(), 24);
        c.write("items", "{\"ok\":1}").unwrap();
        // A second write to the same path replaces the content atomically.
        c.write("items", "{\"ok\":2}").unwrap();
        assert_eq!(c.read("items").unwrap(), "{\"ok\":2}");
        // No temporary file may be left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporary file left behind");
        let _ = std::fs::remove_dir_all(&root);
    }
}
