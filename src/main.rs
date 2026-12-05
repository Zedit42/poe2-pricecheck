//! poe2-pricecheck: a lightweight Path of Exile 2 price check tool.
//!
//! Phase 0 is complete. Helpers used by later phases (search path, rate limit
//! wait decision, cache freshness) are already written and tested; they are
//! not called yet, which is why they would trigger `dead_code` warnings.
#![allow(dead_code)]

mod gui;

use poe2_pricecheck_lib::cache::{self, Cache, NAMES};
use poe2_pricecheck_lib::config;
use poe2_pricecheck_lib::error::Result;
use poe2_pricecheck_lib::http;
use poe2_pricecheck_lib::index::Index;
use poe2_pricecheck_lib::item_class;
use poe2_pricecheck_lib::parser::{self, ItemClass};
use poe2_pricecheck_lib::stats;

fn usage() -> ! {
    eprintln!(
        "poe2-pricecheck {}\n\
         \n\
         Usage:\n\
           poe2-pricecheck data --status     cache status\n\
           poe2-pricecheck data --refresh    download and cache the three data files\n\
           poe2-pricecheck data --check      parse and validate the cache\n\
           poe2-pricecheck gui               open the empty window (artifact proof)\n\
           poe2-pricecheck stats --count     stats.json counting report\n\
           poe2-pricecheck parse <file>      parse clipboard text (Phase 1)\n\
           poe2-pricecheck parse -           read clipboard text from stdin\n",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(2)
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `gui` takes a single argument; every other command takes two.
    if args.is_empty() {
        usage();
    }

    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("could not read configuration: {e}");
            std::process::exit(1);
        }
    };

    if args[0] == "gui" {
        if let Err(e) = gui::run() {
            eprintln!("could not open the window: {e}");
            std::process::exit(1);
        }
        return;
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
