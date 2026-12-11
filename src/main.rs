//! poe2-pricecheck: a lightweight Path of Exile 2 price check tool.
//!
//! Run with no arguments to start the application: a double click does exactly
//! that. The subcommands are for development and for the measurement scripts,
//! and they are the only reason this file has a console at all.
//!
//! On Windows the binary is built as a windowed program, so a double click
//! opens no console window. When arguments are present the process attaches to
//! the console it was started from, so the subcommands still print.
#![allow(dead_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

use poe2_pricecheck_lib::cache::{self, Cache, NAMES};
use poe2_pricecheck_lib::config;
use poe2_pricecheck_lib::error::{Error, Result};
use poe2_pricecheck_lib::fetch;
use poe2_pricecheck_lib::http;
use poe2_pricecheck_lib::index::Index;
use poe2_pricecheck_lib::item_class;
use poe2_pricecheck_lib::leagues;
use poe2_pricecheck_lib::parser::{self, ItemClass};
use poe2_pricecheck_lib::query::{self, Selection};
use poe2_pricecheck_lib::session;
use poe2_pricecheck_lib::stats;
use poe2_pricecheck_lib::trade;

fn usage() -> ! {
    eprintln!(
        "poe2-pricecheck {}\n\
         \n\
         Usage:\n\
           poe2-pricecheck                   start the application (double click)\n\
           poe2-pricecheck data --status     cache status\n\
           poe2-pricecheck data --refresh    download and cache the three data files\n\
           poe2-pricecheck data --check      parse and validate the cache\n\
           poe2-pricecheck gui               start the application (measurement path)\n\
           \x20                                --demo <file>  --quit-after <seconds>\n\
           poe2-pricecheck stats --count     stats.json counting report\n\
           poe2-pricecheck parse <file>      parse clipboard text (Phase 1)\n\
           poe2-pricecheck parse -           read clipboard text from stdin\n\
           poe2-pricecheck query <file>      show the filter rows for a parsed item\n\
           poe2-pricecheck capture           capture mode: hotkey, copy, parse, print\n\
           poe2-pricecheck capture --once    one capture, no hotkey (for testing)\n\
           poe2-pricecheck search <file>     search the trade API and show prices\n\
           \x20                                (--all-rows to AND every mod row)\n",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(2)
}

/// Reads one item from a file and builds the panel's selection. Used only by
/// `gui --demo`.
fn demo_selection(file: &str, cfg: &config::Config) -> Selection {
    let text = std::fs::read_to_string(file).expect("demo file");
    let cache_root = Cache::default_root().expect("cache root");
    let cache = Cache::new(cache_root, cfg.ttl_hours);
    let ix = load_index(&cache).expect("stats cache");
    let item = parse_item(&text, &ix);
    Selection::build(&item, &cfg.query)
}

/// Starts the application: first-run configuration, the event loop, the tray.
fn start_app(demo: Option<Selection>, quit_after: Option<std::time::Duration>) -> ! {
    // A first launch must not ask the user anything, so the configuration file
    // is written before it is read.
    match config::ensure_default() {
        Ok(Some(path)) => println!("created {}", path.display()),
        Ok(None) => {}
        Err(e) => eprintln!("could not write the default configuration: {e}"),
    }

    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            // A broken configuration is the user's file, not ours to overwrite.
            eprintln!("could not read configuration: {e}");
            poe2_pricecheck_lib::diag::log(&format!("config: {e}"));
            std::process::exit(1);
        }
    };

    // The log path is the first thing anybody needs when the window is not
    // there to look at, so it goes into the log itself, once, before anything
    // else can fail.
    if let Some(p) = poe2_pricecheck_lib::diag::log_path() {
        poe2_pricecheck_lib::diag::trim(&p, 256 * 1024, 2000);
        poe2_pricecheck_lib::diag::log(&format!("log file: {}", p.display()));
    } else {
        eprintln!("no log file: no configuration directory");
    }

    poe2_pricecheck_lib::diag::log(&format!(
        "start, version {}, hotkey {}, platform {}",
        env!("CARGO_PKG_VERSION"),
        cfg.hotkey_label(),
        std::env::consts::OS
    ));

    // One instance only: a second copy would fight over the hotkey.
    // The refusal is a log line as well as a message: on Windows there is no
    // console, so a silent `exit(0)` would look like the program did nothing.
    let Some(_guard) =
        poe2_pricecheck_lib::instance::acquire(poe2_pricecheck_lib::instance::DEFAULT_PORT)
    else {
        poe2_pricecheck_lib::diag::log(&format!(
            "single instance: port {} already held, this launch exits",
            poe2_pricecheck_lib::instance::DEFAULT_PORT
        ));
        eprintln!(
            "{}",
            poe2_pricecheck_lib::diag::Problem::AlreadyRunning.message()
        );
        std::process::exit(0);
    };
    poe2_pricecheck_lib::diag::log(&format!(
        "single instance: guard acquired on port {}",
        poe2_pricecheck_lib::instance::DEFAULT_PORT
    ));

    let settings = poe2_pricecheck_lib::settings::load();
    match poe2_pricecheck_lib::settings::path() {
        Some(p) => poe2_pricecheck_lib::diag::log(&format!(
            "settings: show_tip={} ({})",
            settings.show_tip,
            p.display()
        )),
        None => poe2_pricecheck_lib::diag::log(&format!(
            "settings: show_tip={} (no state file)",
            settings.show_tip
        )),
    }

    if let Err(e) = poe2_pricecheck_lib::gui::run_with(cfg, settings, demo, quit_after) {
        poe2_pricecheck_lib::diag::log(&format!("window: {e}"));
        eprintln!("could not open the window: {e}");
        std::process::exit(1);
    }
    std::process::exit(0)
}

fn cmd_status(c: &Cache) -> Result<()> {
    println!("cache directory: {}", c.root().display());
    for name in NAMES {
        let f = c.freshness(name);
        let size = c
            .size_of(name)
            .map(|b| format!("{:.0} KB", b as f64 / 1024.0));
        let state = match f {
            cache::Freshness::Missing => "MISSING".to_string(),
            cache::Freshness::Fresh(s) => {
                format!("fresh ({}h {}m ago)", s / 3600, (s % 3600) / 60)
            }
            cache::Freshness::Stale(s) => {
                format!("STALE ({}h {}m ago)", s / 3600, (s % 3600) / 60)
            }
        };
        println!(
            "  {name:<8} {:<40} {}",
            size.unwrap_or_else(|| "-".into()),
            state
        );
    }
    Ok(())
}

fn cmd_refresh(c: &Cache, cfg: &config::Config) -> Result<()> {
    let client = http::Client::new(&cfg.user_agent);
    for name in NAMES {
        let url = cache::url_for(name).expect("known name");
        print!("downloading: {name} ... ");
        match client.get(url) {
            Ok(res) => {
                if res.status != 200 {
                    println!("ERROR http {}", res.status);
                    continue;
                }
                let p = c.write(name, &res.body)?;
                println!("done ({} KB) -> {}", res.body.len() / 1024, p.display());
                if !res.ratelimits.is_empty() {
                    println!("   rate limit: {}", res.ratelimits.describe());
                }
            }
            Err(e) => println!("ERROR {e}"),
        }
    }
    Ok(())
}

fn cmd_check(c: &Cache) -> Result<()> {
    let mut ok = 0;
    let mut fail = 0;
    for name in NAMES {
        match c.read(name) {
            Ok(body) => match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(v) => {
                    let cats = v
                        .get("result")
                        .and_then(|r| r.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    println!("  {name:<8} valid json, {cats} categories");
                    ok += 1;
                }
                Err(e) => {
                    println!("  {name:<8} BROKEN: {e}");
                    fail += 1;
                }
            },
            Err(e) => {
                println!("  {name:<8} {e}");
                fail += 1;
            }
        }
    }
    println!("\n{ok} valid, {fail} broken");
    if fail > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn cmd_stats_count(c: &Cache) -> Result<()> {
    let body = c.read("stats")?;
    let root = stats::Root::parse(&body)?;
    let s = stats::count(&root);
    println!("stats.json parsed\n");
    println!("  categories             : {}", s.categories);
    println!("  stats                  : {}", s.stats);
    for k in &root.result {
        println!("    {:<14} {:<22} {:>5}", k.id, k.label, k.entries.len());
    }
    println!();
    println!("  marked (Local)         : {}", s.local);
    println!("  carrying an option     : {}", s.option);
    println!("    unique base ids      : {}", s.unique_option_bases);
    println!("  multiline templates    : {}", s.multiline);
    println!("  2+ placeholders        : {}", s.multi_value);
    println!("  constant (no value)    : {}", s.constant);
    Ok(())
}

/// Phase 1: parse clipboard text and look every mod line up in stats.json.
///
/// The output is deliberately line by line: which line resolved to which stat
/// id, which one did not. The unmatched count is the quality measure.
fn cmd_parse(c: &Cache, file: &str) -> Result<()> {
    let text = if file == "-" {
        let mut s = String::new();
        use std::io::Read;
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        std::fs::read_to_string(file)?
    };

    let body = c.read("stats")?;
    let root = stats::Root::parse(&body)?;
    let index = Index::build(&root);

    // The class cannot be known before the base type is known. The first pass
    // uses Other, the base type is read from it, and armour/weapon items are
    // parsed a second time with the correct class.
    // The class cannot be known before the base type is known, and the base
    // type lives in the header block. Always re-parse with the resolved class
    // so the report names it.
    let first = parser::parse(&text, &index, ItemClass::Other);
    let class = item_class::class_of(&first.base);
    let item = parser::parse(&text, &index, class);

    println!("rarity : {:?}", item.rarity);
    println!("name   : {}", item.name);
    println!(
        "base   : {}  (trade class: {})",
        item.base,
        item.class.as_str()
    );
    if !item.item_class_label.is_empty() {
        println!("slot   : {}", item.item_class_label);
    }
    if !item.flags.is_empty() {
        println!("flags  : {}", item.flags.join(", "));
    }
    if !item.flavour.is_empty() {
        println!("flavour: {} line(s)", item.flavour.len());
    }
    println!(
        "mods   : {} lines, {} unmatched\n",
        item.mods.len(),
        item.unmatched
    );
    for m in &item.mods {
        match &m.hit {
            Some(hit) => println!(
                "  [{:<10?}] {:<16} {:<9} {:?}  <- {}",
                m.source, hit.stat_id, hit.category, hit.values, m.text
            ),
            None => println!("  [{:<10?}] {:>37}  <- {}", m.source, "UNMATCHED", m.text),
        }
    }
    if item.unmatched > 0 {
        println!(
            "\n{} lines unmatched (parser improvement candidate)",
            item.unmatched
        );
    }
    Ok(())
}

/// Loads the stats index once, for the commands that need it.
fn load_index(c: &Cache) -> Result<Index> {
    let body = c.read("stats")?;
    let root = poe2_pricecheck_lib::stats::Root::parse(&body)?;
    Ok(Index::build(&root))
}

/// Parses one item text with the class resolved from the base type.
fn parse_item(text: &str, ix: &Index) -> parser::Item {
    let first = parser::parse(text, ix, ItemClass::Other);
    let class = item_class::class_of(&first.base);
    parser::parse(text, ix, class)
}

/// Phase 2 CLI: the selection as the overlay will show it.
fn cmd_query(c: &Cache, cfg: &config::Config, file: &str) -> Result<()> {
    let text = std::fs::read_to_string(file)?;
    let ix = load_index(c)?;
    let item = parse_item(&text, &ix);
    let sel = Selection::build(&item, &cfg.query);

    let (matched, total) = sel.matched_and_total();
    println!(
        "{} | {} | {}  -  {} of {} lines matched",
        item.rarity.as_str(),
        item.name,
        item.base,
        matched,
        total
    );
    println!(
        "{:<4}{:<12} {:>8} {:>8} {:>8}  line",
        "", "category", "min", "max", "value"
    );
    for r in &sel.rows {
        let mark = if r.include { "[x]" } else { "[ ]" };
        let flag = if r.band_valid() { "" } else { "  INVALID BAND" };
        // A two-value line is filtered on the midpoint; the printed pair is
        // shown so the filter value can be traced back to the item.
        let used = if r.n_values > 1 {
            format!(" (midpoint of {} values)", r.n_values)
        } else {
            String::new()
        };
        println!(
            "{mark} {:<12} {:>8} {:>8} {:>8}  {}{}{}",
            r.category,
            r.format_min(),
            r.format_max(),
            query::fmt_step(r.value.value, r.value.decimals),
            r.label,
            used,
            flag
        );
    }
    for p in &sel.pseudo {
        let mark = if p.include { "[x]" } else { "[ ]" };
        println!(
            "{mark} {:<12} {:>8} {:>8} {:>8}  pseudo: {} (from {} lines)",
            "pseudo",
            p.min.map(|v| format!("{v:.0}")).unwrap_or_default(),
            p.max.map(|v| format!("{v:.0}")).unwrap_or_default(),
            "-",
            p.label,
            p.from.len()
        );
    }
    if !sel.unmatched.is_empty() {
        println!("\nnot filterable ({}):", sel.unmatched.len());
        for u in &sel.unmatched {
            println!("  - {u}");
        }
    }
    Ok(())
}

/// Phase 2 capture mode. With `once` the capture happens immediately, without
/// registering a global hotkey: that is the path to test on a machine where the
/// game is not running.
fn cmd_capture(c: &Cache, cfg: &config::Config, once: bool) -> Result<()> {
    let ix = load_index(c)?;

    let binding = if once {
        None
    } else {
        Some(poe2_pricecheck_lib::hotkey::Binding::register(
            &cfg.hotkey,
            &cfg.hotkey_modifiers,
        )?)
    };

    println!("capture mode");
    if let Some(b) = &binding {
        println!("  hotkey: {}{:?}", cfg.hotkey, b.hotkey.mods);
        println!("  press it with an item under the cursor; Ctrl+C here to quit");
    } else {
        println!("  --once: sending Ctrl+Alt+C now");
    }

    loop {
        if let Some(b) = &binding {
            b.wait_for_press(std::time::Duration::from_millis(20))?;
        }

        let began = std::time::Instant::now();
        let cap = poe2_pricecheck_lib::capture::capture(
            poe2_pricecheck_lib::keyboard::send_copy_shortcut,
            poe2_pricecheck_lib::capture::WAIT_BUDGET,
        );

        match cap {
            Ok(c) => {
                if !poe2_pricecheck_lib::capture::looks_like_item(&c.text) {
                    println!("  not an item on the clipboard, ignored");
                } else {
                    let item = parse_item(&c.text, &ix);
                    let sel = Selection::build(&item, &cfg.query);
                    println!(
                        "  {} | {} | {} | {} mods, {} filter rows, {} unmatched",
                        item.rarity.as_str(),
                        item.name,
                        item.base,
                        item.mods.len(),
                        sel.rows.len(),
                        item.unmatched
                    );
                }
                println!(
                    "  capture {:.1} ms total ({} ms end to end), clipboard: {}",
                    began.elapsed().as_secs_f64() * 1000.0,
                    c.latency_ms as i64,
                    match &c.restore {
                        poe2_pricecheck_lib::capture::Restore::Text(_) => "previous text restored",
                        poe2_pricecheck_lib::capture::Restore::UnknownFormat =>
                            "left as is (not text)",
                        poe2_pricecheck_lib::capture::Restore::Empty => "nothing to restore",
                        poe2_pricecheck_lib::capture::Restore::Skipped =>
                            "not restored (changed again)",
                    }
                );
            }
            Err(e) => println!("  capture failed: {e}"),
        }

        if once {
            return Ok(());
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // No arguments means a double click: start the application, never a
    // usage screen.
    if args.is_empty() {
        start_app(None, None);
    }

    // Development subcommands keep their console.
    poe2_pricecheck_lib::console::attach_parent_console();

    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("could not read configuration: {e}");
            std::process::exit(1);
        }
    };

    // Kept for the measurement scripts: same path as a double click. The two
    // options are how Phase 5 is measured without a game running: put one item
    // on screen, then close by itself after a fixed time.
    if args[0] == "gui" {
        let demo = args
            .iter()
            .position(|a| a == "--demo")
            .and_then(|i| args.get(i + 1))
            .map(|file| demo_selection(file, &cfg));
        let quit_after = args
            .iter()
            .position(|a| a == "--quit-after")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<f64>().ok())
            .map(std::time::Duration::from_secs_f64);
        // `--settings` is the settings window's measurement path, for the same
        // reason `--demo` exists: the tray menu cannot be clicked without a
        // desktop. It opens the window on the first frame and does nothing else
        // differently.
        if args.iter().any(|a| a == "--settings") {
            poe2_pricecheck_lib::gui::set_open_settings();
        }
        if args.iter().any(|a| a == "--categories") {
            poe2_pricecheck_lib::gui::set_open_categories();
        }
        // `--category Breach` picks one for the measurement, so the live fetch
        // path can be exercised without a desktop to click in.
        if let Some(i) = args.iter().position(|a| a == "--category") {
            if let Some(id) = args.get(i + 1) {
                poe2_pricecheck_lib::gui::set_pick_category(id);
            }
        }
        start_app(demo, quit_after);
    }

    if args.len() < 2 {
        usage();
    }

    let cache_root = match Cache::default_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let cache = Cache::new(cache_root, cfg.ttl_hours);

    if args[0] == "stats" {
        let r = match args[1].as_str() {
            "--count" => cmd_stats_count(&cache),
            _ => usage(),
        };
        if let Err(e) = r {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] == "query" {
        if args.len() < 2 {
            usage();
        }
        let r = cmd_query(&cache, &cfg, &args[1]);
        if let Err(e) = r {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] == "capture" {
        let once = args.iter().any(|a| a == "--once");
        let r = cmd_capture(&cache, &cfg, once);
        if let Err(e) = r {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] == "search" {
        if args.len() < 2 {
            usage();
        }
        let all = args.iter().any(|a| a == "--all-rows");
        let r = cmd_search(&cache, &cfg, &args[1], all);
        if let Err(e) = r {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] == "parse" {
        let r = cmd_parse(&cache, &args[1]);
        if let Err(e) = r {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] != "data" {
        usage();
    }

    let r = match args[1].as_str() {
        "--status" => cmd_status(&cache),
        "--refresh" => cmd_refresh(&cache, &cfg),
        "--check" => cmd_check(&cache),
        _ => usage(),
    };

    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

/// The league a command-line search uses: the cached list, or the file when
/// there is no list. The same rule as `leagues::pick`, with no user choice
/// because the command line has no settings window.
fn league_now(cache: &Cache, cfg: &config::Config) -> String {
    let listed: Vec<String> = match leagues::cached(cache) {
        Some(l) => l.into_iter().map(|x| x.id).collect(),
        // No cached list: ask once and keep it. A failure is not fatal here —
        // the file still names a league, and refusing to search because the
        // league list is down would be worse than searching a stale name.
        None => {
            let client = http::Client::new(&cfg.user_agent);
            match leagues::fetch(&client, cache) {
                Ok(l) => l.into_iter().map(|x| x.id).collect(),
                Err(e) => {
                    eprintln!("  league : the list could not be fetched ({e})");
                    Vec::new()
                }
            }
        }
    };
    leagues::pick(None, &listed, &cfg.league)
}

/// Phase 3 CLI: search the trade API with the selected rows, fetch the first
/// page, print the prices.
///
/// Everything network-facing goes through `session::Session`, so both rate
/// limit policies are enforced here exactly as they will be in the overlay.
fn cmd_search(c: &Cache, cfg: &config::Config, file: &str, all: bool) -> Result<()> {
    let text = std::fs::read_to_string(file)?;
    let ix = load_index(c)?;
    let item = parse_item(&text, &ix);

    // The defaults from the spec, unchanged: no stat filter at all, the item's
    // identity only.
    //
    // An earlier version ticked every row before sending. Twelve narrow bands
    // ANDed together match no listing at all, so the command always printed
    // `0 total` and looked broken. A later one ticked the pseudo rows instead,
    // which are just as narrow and returned zero on real items too. The overlay
    // opens with the scope below and no band, and `--all` is what narrows it.
    let mut sel = Selection::build(&item, &cfg.query);
    // The same starting scope the panel uses: base type for a rare, name for a
    // unique, plus the rarity. No stat filter until `--all`.
    if let Some((base, name, rarity)) = cfg.scope_override {
        sel.scope.base_type = base.unwrap_or(sel.scope.base_type);
        sel.scope.item_name = name.unwrap_or(sel.scope.item_name);
        sel.scope.rarity = rarity.unwrap_or(sel.scope.rarity);
        sel.scope_default = sel.scope;
    }
    if all {
        for r in &mut sel.rows {
            r.include = true;
        }
    }

    println!(
        "{} | {} | {}  -  {} mod rows of {} sent, {} pseudo",
        item.rarity.as_str(),
        item.name,
        item.base,
        sel.included().len(),
        sel.rows.len(),
        sel.pseudo.iter().filter(|p| p.include).count()
    );

    let mut session = session::Session::new(&cfg.user_agent);
    // Same decision the windows make. `search_path()` reads `config.toml` and
    // nothing else, so on its own it searches last season's league after a
    // turn-over — measured 2026-12-11, when the config still said `Standard`
    // and the live list held `Conquerors of Wraeclast`.
    let league = league_now(c, cfg);
    let url = format!(
        "https://www.pathofexile.com/api/trade2/search/poe2/{}",
        config::urlencode(&league)
    );
    println!("  league : {league}");

    let found = session.search(&url, &sel).map_err(Error::Http)?;
    println!(
        "  search : {} total, {} hashes (query id {})",
        found.total,
        found.hashes.len(),
        found.query_id
    );

    let page = trade::first_page(&found.hashes);
    if page.is_empty() {
        println!("  fetch  : skipped, the search returned no listings");
    } else {
        let fetch_url = fetch::fetch_url(&page, &found.query_id)
            .ok_or_else(|| Error::Http("could not build the fetch URL (page too large)".into()))?;
        let listings = session.fetch(&fetch_url).map_err(Error::Http)?;
        println!("  fetch  : {} listings", listings.len());

        match trade::price_summary(&listings) {
            Some(s) => {
                println!(
                    "  price  : {} {} (min {} / median {} / max {}, {} listings)",
                    s.median, s.currency, s.min, s.median, s.max, s.count
                );
                // A page can mix currencies. Saying "1 listing" next to a page
                // of five hides the four that were skipped.
                let mix = trade::currency_mix(&listings);
                if mix.len() > 1 {
                    let parts: Vec<String> = mix.iter().map(|(c, n)| format!("{n} {c}")).collect();
                    println!(
                        "  mixed  : {} (summarised in {} only)",
                        parts.join(", "),
                        s.currency
                    );
                }
            }
            None => println!("  price  : no priced listing on the first page"),
        }
        for l in listings.iter().take(5) {
            println!(
                "    {:>8.1} {:<8} {:<28} {}",
                l.amount,
                l.currency,
                format!("{} {}", l.name, l.base_type).trim(),
                l.account
            );
        }
    }

    if !session.waited.is_zero() {
        println!(
            "  waited : {} ms for rate limit windows",
            session.waited.as_millis()
        );
    }
    println!(
        "  budget : search {:?} / fetch {:?} left in the tightest window",
        session.search_remaining(),
        session.fetch_remaining()
    );
    Ok(())
}
