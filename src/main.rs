//! poe2-pricecheck: Path of Exile 2 icin hafif fiyat kontrol araci.
//!
//! Faz 0 tamamlandi. Sonraki fazlarda kullanilacak yardimcilar (arama yolu,
//! ratelimit bekleme karari, onbellek tazeligi) simdiden yazildi ve test
//! edildi; henuz cagrilmadiklari icin `dead_code` uyarisi veriyorlar.
#![allow(dead_code)]

mod cache;
mod config;
mod error;
mod ratelimit;

mod http;

use cache::{Cache, NAMES};
use error::Result;

fn usage() -> ! {
    eprintln!(
        "poe2-pricecheck {}\n\
         \n\
         Kullanim:\n\
           poe2-pricecheck data --status     onbellek durumu\n\
           poe2-pricecheck data --refresh    uc veri dosyasini indir ve onbellekle\n\
           poe2-pricecheck data --check      onbellegi ayristirip dogrula\n",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(2)
}

fn cmd_status(c: &Cache) -> Result<()> {
    println!("onbellek dizini: {}", c.root().display());
    for name in NAMES {
        let f = c.freshness(name);
        let size = c
            .size_of(name)
            .map(|b| format!("{:.0} KB", b as f64 / 1024.0));
        let durum = match f {
            cache::Freshness::Missing => "YOK".to_string(),
            cache::Freshness::Fresh(s) => {
                format!("taze ({} sa {} dk once)", s / 3600, (s % 3600) / 60)
            }
            cache::Freshness::Stale(s) => {
                format!("BAYAT ({} sa {} dk once)", s / 3600, (s % 3600) / 60)
            }
        };
        println!(
            "  {name:<8} {:<40} {}",
            size.unwrap_or_else(|| "-".into()),
            durum
        );
    }
    Ok(())
}

fn cmd_refresh(c: &Cache, cfg: &config::Config) -> Result<()> {
    let client = http::Client::new(&cfg.user_agent);
    for name in NAMES {
        let url = cache::url_for(name).expect("bilinen ad");
        print!("indiriliyor: {name} ... ");
        match client.get(url) {
            Ok(res) => {
                if res.status != 200 {
                    println!("HATA http {}", res.status);
                    continue;
                }
                let p = c.write(name, &res.body)?;
                println!("tamam ({} KB) -> {}", res.body.len() / 1024, p.display());
                if !res.ratelimits.is_empty() {
                    println!("   rate limit: {}", res.ratelimits.describe());
                }
            }
            Err(e) => println!("HATA {e}"),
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
                    println!("  {name:<8} gecerli json, {cats} kategori");
                    ok += 1;
                }
                Err(e) => {
                    println!("  {name:<8} BOZUK: {e}");
                    fail += 1;
                }
            },
            Err(e) => {
                println!("  {name:<8} {e}");
                fail += 1;
            }
        }
    }
    println!("\n{ok} gecerli, {fail} sorunlu");
    if fail > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 || args[0] != "data" {
        usage();
    }

    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("yapilandirma okunamadi: {e}");
            std::process::exit(1);
        }
    };

    let root = match Cache::default_root() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let cache = Cache::new(root, cfg.ttl_hours);

    let r = match args[1].as_str() {
        "--status" => cmd_status(&cache),
        "--refresh" => cmd_refresh(&cache, &cfg),
        "--check" => cmd_check(&cache),
        _ => usage(),
    };

    if let Err(e) = r {
        eprintln!("hata: {e}");
        std::process::exit(1);
    }
}
