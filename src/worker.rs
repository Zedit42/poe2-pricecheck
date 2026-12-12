//! The background thread behind the window.
//!
//! Each job runs on its own thread and reports back through the channel the
//! window owns, so a slow network call never freezes the interface. The launch
//! sequence is the job that matters:
//!
//!   freshness check -> download what is missing -> Ready
//!
//! The hotkey lives on the window thread (see `gui.rs`), not here: the
//! registration needs that thread's message loop.

use crate::app::Stage;
use crate::cache::{self, Cache, NAMES};
use crate::config::Config;
use crate::diag::Problem;
use crate::gui::{Action, Msg};
use crate::http;
use crate::index::Index;
use crate::parser::ItemClass;
use crate::query::Selection;
use crate::stats::Root;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The stats index is expensive to build (855 KB of JSON). It is built once,
/// after the data check, and shared with the capture path.
pub type SharedIndex = Arc<Mutex<Option<Index>>>;

pub fn run(cfg: Config, tx: Sender<Msg>, actions: Receiver<Action>, index: SharedIndex) {
    let cache = match Cache::default_root() {
        Ok(root) => Cache::new(root, cfg.ttl_hours),
        Err(e) => {
            send_fail(&tx, Problem::DataUnreadable, &e.to_string());
            return;
        }
    };

    loop {
        if let Err(e) = launch(&cfg, &cache, &tx, &index) {
            send_fail(&tx, Problem::DataDownloadFailed, &e);
        }

        // Wait for Retry or Quit. Nothing polls: the thread sleeps.
        match actions.recv() {
            Ok(Action::Retry) => continue,
            Ok(Action::Quit) | Err(_) => return,
        }
    }
}

/// One pass of the launch sequence. `Ok(())` means the data is usable.
fn launch(
    cfg: &Config,
    cache: &Cache,
    tx: &Sender<Msg>,
    index: &SharedIndex,
) -> Result<(), String> {
    let fresh = [
        cache.freshness(NAMES[0]).usable(),
        cache.freshness(NAMES[1]).usable(),
        cache.freshness(NAMES[2]).usable(),
    ];

    let missing: Vec<&str> = NAMES
        .iter()
        .enumerate()
        .filter(|(i, _)| !fresh[*i])
        .map(|(_, n)| *n)
        .collect();

    if !missing.is_empty() {
        crate::diag::log(&format!(
            "data download started: {} file(s) missing ({})",
            missing.len(),
            missing.join(", ")
        ));
        let _ = tx.send(Msg::Stage(Stage::Downloading {
            done: 0,
            of: missing.len(),
        }));
        let began = Instant::now();
        let mut bytes = 0u64;
        let client = http::Client::new(&cfg.user_agent);
        for (i, name) in missing.iter().enumerate() {
            let url = cache::url_for(name).ok_or("unknown data file")?;
            let res = client.get(url).map_err(|e| {
                crate::diag::log(&format!("download {name}: {e}"));
                e
            })?;
            if res.status != 200 {
                return Err(format!("{name}: HTTP {}", res.status));
            }
            cache
                .write(name, &res.body)
                .map_err(|e| format!("{name}: {e}"))?;
            bytes += res.body.len() as u64;
            crate::diag::log(&format!("data file {name}: {} bytes", res.body.len()));
            let _ = tx.send(Msg::Stage(Stage::Downloading {
                done: i + 1,
                of: missing.len(),
            }));
        }
        crate::diag::log(&format!(
            "data download finished: {} file(s), {:.0} KB, {:.1} s",
            missing.len(),
            bytes as f64 / 1024.0,
            began.elapsed().as_secs_f64()
        ));
    }

    forget_index_after_download(index, &missing);
    if base_classes_need_loading() || missing.contains(&"items") {
        load_base_classes(cache);
    }

    // Build the index once per stats file. A parse failure here means the
    // downloaded file is wrong, which the user can only fix by retrying.
    if index.lock().map(|g| g.is_none()).unwrap_or(false) {
        let body = cache.read("stats").map_err(|e| e.to_string())?;
        let root = Root::parse(&body).map_err(|e| e.to_string())?;
        if let Ok(mut slot) = index.lock() {
            *slot = Some(Index::build(&root));
        }
    }

    crate::diag::log("data ready, index built");
    let _ = tx.send(Msg::Stage(Stage::Ready));
    Ok(())
}

/// Drops the built index when the file it was built from was just replaced.
///
/// Measured 2026-12-14 by reading the only two places that touched the slot: the
/// launch sequence built it when `is_none()`, and nothing ever set it back. So
/// when the TTL ran out the new `stats.json` was downloaded and the rebuild was
/// skipped, which left the previous season's stat list answering until the
/// process was restarted by hand. The TTL downloaded the file and meant nothing.
///
/// Only `stats` feeds the index; `items` and `static` do not, and dropping it
/// for them would cost a rebuild for nothing.
fn forget_index_after_download(index: &SharedIndex, downloaded: &[&str]) {
    if !downloaded.contains(&"stats") {
        return;
    }
    if let Ok(mut slot) = index.lock() {
        if slot.is_some() {
            crate::diag::log("data: stats replaced, dropping the built index");
            *slot = None;
        }
    }
}

/// Whether the base-type map has not been read yet, or was read from data that
/// has since been replaced.
fn base_classes_need_loading() -> bool {
    !crate::item_class::from_downloaded_data()
}

/// Reads `items.json` into the base-type -> item class map.
///
/// Measured 2026-12-15: `item_class` answered from 13 base types embedded in the
/// test corpus while `items.json` lists 3130. A new season's `Trapper Hood` was
/// in the file and not in the list, so it was classified `Other` and its
/// `(Local)` templates were never tried. The file is already downloaded and
/// already refreshed by the TTL, so the mapping is derived from it instead of
/// being written by hand.
///
/// Called on every launch, not only after a download: the map starts empty and
/// the file is usually already on disk, which is the common case.
fn load_base_classes(cache: &Cache) {
    let body = match cache.read("items") {
        Ok(b) => b,
        Err(e) => {
            crate::diag::log(&format!(
                "base classes: items.json not readable ({e}), using the embedded list"
            ));
            return;
        }
    };
    match crate::item_class::install_from_items(&body) {
        Ok(n) => crate::diag::log(&format!("base classes: {n} base type(s) from items.json")),
        Err(e) => crate::diag::log(&format!(
            "base classes: items.json unreadable ({e}), using the embedded list"
        )),
    }
}

/// Capture one item and build the panel's selection. Called from the window
/// thread when the hotkey fires. Returns the selection, or a sentence for the
/// panel when nothing usable came back.
pub fn capture_item(cfg: &Config, index: &SharedIndex) -> Result<Selection, String> {
    let cap = crate::capture::capture(
        crate::keyboard::send_copy_shortcut,
        crate::capture::WAIT_BUDGET,
    )
    .map_err(|e| match e.to_string().as_str() {
        s if s.contains("timeout") => "No item copied. Hover an item and press the key.".into(),
        other => format!("The clipboard could not be read: {other}"),
    })?;

    if !crate::capture::looks_like_item(&cap.text) {
        return Err("That does not look like an item. Hover an item in your inventory.".into());
    }

    let guard = index.lock().map_err(|_| "index lock".to_string())?;
    let ix = guard
        .as_ref()
        .ok_or_else(|| "Game data is not loaded yet.".to_string())?;
    let first = crate::parser::parse(&cap.text, ix, ItemClass::Other);
    let class = crate::item_class::class_of(&first.base);
    let item = crate::parser::parse(&cap.text, ix, class);
    let mut sel = Selection::build(&item, &cfg.query);
    // config.toml is the user's file and the panel is the runtime one; a scope
    // set here is only the starting point, Reset returns to it.
    if let Some((base, name, rarity)) = cfg.scope_override {
        sel.scope.base_type = base.unwrap_or(sel.scope.base_type);
        sel.scope.item_name = name.unwrap_or(sel.scope.item_name);
        sel.scope.rarity = rarity.unwrap_or(sel.scope.rarity);
        sel.scope_default = sel.scope;
    }
    crate::diag::log(&format!(
        "capture {} ms to clipboard, {} rows, {} pseudo, {} unmatched",
        cap.latency_ms,
        sel.rows.len(),
        sel.pseudo.len(),
        sel.unmatched.len()
    ));
    Ok(sel)
}

/// Capture one item with the hotkey and report it. Called from the window
/// thread when the hotkey fires; the clipboard round trip is short (tens of
/// milliseconds) but it does block, so it is measured and reported.
pub fn capture_once(cfg: &Config, index: &SharedIndex) -> Result<String, String> {
    let began = Instant::now();
    let cap = crate::capture::capture(
        crate::keyboard::send_copy_shortcut,
        crate::capture::WAIT_BUDGET,
    )
    .map_err(|e| e.to_string())?;

    if !crate::capture::looks_like_item(&cap.text) {
        return Err("not an item".into());
    }

    let guard = index.lock().map_err(|_| "index lock".to_string())?;
    let ix = guard.as_ref().ok_or("data not loaded")?;
    let first = crate::parser::parse(&cap.text, ix, ItemClass::Other);
    let class = crate::item_class::class_of(&first.base);
    let item = crate::parser::parse(&cap.text, ix, class);
    let sel = Selection::build(&item, &cfg.query);

    let (matched, total) = sel.matched_and_total();
    let line = format!(
        "{} | {} | {} rows | {}/{} matched | {} ms",
        item.rarity.as_str(),
        item.name,
        sel.rows.len(),
        matched,
        total,
        began.elapsed().as_millis()
    );

    crate::diag::log(&format!(
        "capture {} ms total, {} ms to clipboard, {} filter rows",
        began.elapsed().as_millis(),
        cap.latency_ms,
        sel.rows.len()
    ));
    Ok(line)
}

fn send_fail(tx: &Sender<Msg>, p: Problem, detail: &str) {
    let _ = tx.send(Msg::Failed(p, detail.to_string()));
}

/// How long a capture is allowed to take before the interface gives up.
pub const CAPTURE_BUDGET: Duration = crate::capture::WAIT_BUDGET;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_budget_matches_the_capture_module() {
        assert_eq!(CAPTURE_BUDGET, Duration::from_millis(400));
    }
}

#[cfg(test)]
mod season_tests {
    use super::*;

    fn built_slot() -> SharedIndex {
        let slot: SharedIndex = Default::default();
        let body = std::fs::read_to_string("tests/corpus/stats-full.json").unwrap();
        let root = crate::stats::Root::parse(&body).unwrap();
        *slot.lock().unwrap() = Some(Index::build(&root));
        slot
    }

    /// A new season is a new `stats.json`, and the index is built from it.
    ///
    /// Measured 2026-12-14 by reading the only two places that touch the slot:
    /// `launch` built it when `is_none()`, and nothing ever set it back to
    /// `None`. So when the TTL ran out the file was downloaded, the rebuild was
    /// skipped, and last season's stat list kept answering until the process was
    /// restarted by hand. This test names the state that has to hold instead.
    #[test]
    fn a_downloaded_stats_file_drops_the_old_index() {
        let slot = built_slot();
        assert!(slot.lock().unwrap().is_some());

        forget_index_after_download(&slot, &["stats"]);

        assert!(
            slot.lock().unwrap().is_none(),
            "a new stats.json must not leave the old index in place"
        );
    }

    /// The other two files do not feed the index. Dropping it for them would
    /// cost a rebuild of 855 KB of JSON for nothing.
    #[test]
    fn a_downloaded_items_file_keeps_the_index() {
        let slot = built_slot();
        forget_index_after_download(&slot, &["items", "static"]);
        assert!(slot.lock().unwrap().is_some());
    }
}
