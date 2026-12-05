//! poe2-pricecheck: Path of Exile 2 icin hafif fiyat kontrol araci.
//!
//! Faz 0 tamamlandi. Sonraki fazlarda kullanilacak yardimcilar (arama yolu,
//! ratelimit bekleme karari, onbellek tazeligi) simdiden yazildi ve test
//! edildi; henuz cagrilmadiklari icin `dead_code` uyarisi veriyorlar.
#![allow(dead_code)]

mod gui;

use poe2_pricecheck_lib::cache::{self, Cache, NAMES};
use poe2_pricecheck_lib::config;
use poe2_pricecheck_lib::error::Result;
use poe2_pricecheck_lib::http;
use poe2_pricecheck_lib::index::Indeks;
use poe2_pricecheck_lib::parser::{self, ItemSinifi};
use poe2_pricecheck_lib::stats;

fn usage() -> ! {
    eprintln!(
        "poe2-pricecheck {}\n\
         \n\
         Kullanim:\n\
           poe2-pricecheck data --status     onbellek durumu\n\
           poe2-pricecheck data --refresh    uc veri dosyasini indir ve onbellekle\n\
           poe2-pricecheck data --check      onbellegi ayristirip dogrula\n\
           poe2-pricecheck gui               bos pencereyi ac (artifact kaniti)\n\
           poe2-pricecheck stats --say       stats.json sayim raporu\n\
           poe2-pricecheck parse <dosya>     pano metnini ayristir (Faz 1)\n\
           poe2-pricecheck parse -           pano metnini stdin'den oku\n",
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

fn cmd_stats_say(c: &Cache) -> Result<()> {
    let body = c.read("stats")?;
    let root = stats::Root::cozle(&body)?;
    let s = stats::say(&root);
    println!("stats.json cozumlendi\n");
    println!("  kategori sayisi        : {}", s.kategori);
    println!("  stat sayisi            : {}", s.stat);
    for k in &root.result {
        println!("    {:<14} {:<22} {:>5}", k.id, k.label, k.entries.len());
    }
    println!();
    println!("  (Local) isaretli       : {}", s.local);
    println!("  option tutan (id|opt)  : {}", s.option);
    println!("    benzersiz temel id   : {}", s.benzersiz_option_temeli);
    println!("  cok satirli template   : {}", s.cok_satirli);
    println!("  2+ degiskenli template : {}", s.cok_degiskenli);
    println!("  degiskensiz (sabit)    : {}", s.sabit);
    Ok(())
}

/// Faz 1: pano metnini ayristirip her mod satirini stats.json'da arar.
///
/// Cikti bilerek satir satir: hangi satir hangi stat id'ye gitti, hangisi
/// gidemedi. Eslesmeyen satir sayisi kalite olcutu.
fn cmd_parse(c: &Cache, dosya: &str) -> Result<()> {
    let metin = if dosya == "-" {
        let mut s = String::new();
        use std::io::Read;
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        std::fs::read_to_string(dosya)?
    };

    let body = c.read("stats")?;
    let root = stats::Root::cozle(&body)?;
    let ix = Indeks::kur(&root);

    // Base type'i bilmeden sinif belirlenemez. Ilk gecis Bilinmiyor ile
    // yapilir, base type bulunur, ikinci gecis dogru sinifla tekrarlanir.
    let ilk = parser::ayristir(&metin, &ix, ItemSinifi::Diger);
    let sinif = poe2_pricecheck_lib::sinif::base_sinifi(&ilk.base);
    let item = if sinif.local_kullanir() {
        parser::ayristir(&metin, &ix, sinif)
    } else {
        ilk
    };

    println!("rarity : {:?}", item.rarity);
    println!("ad     : {}", item.ad);
    println!("base   : {}  (sinif: {:?})", item.base, item.sinif);
    println!(
        "mod    : {} satir, {} eslesmeyen\n",
        item.modlar.len(),
        item.eslesmeyen
    );
    for m in &item.modlar {
        match &m.vurus {
            Some(v) => println!(
                "  [{:<10?}] {:<16} {:<9} {:?}  <- {}",
                m.kaynak, v.stat_id, v.kategori, v.degerler, m.metin
            ),
            None => println!("  [{:<10?}] {:>37}  <- {}", m.kaynak, "ESLESMEDI", m.metin),
        }
    }
    if item.eslesmeyen > 0 {
        println!(
            "\n{} satir eslesmedi (parser iyilestirme adayi)",
            item.eslesmeyen
        );
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `gui` tek argumanla calisir, digerleri iki arguman ister.
    if args.is_empty() {
        usage();
    }

    let cfg = match config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("yapilandirma okunamadi: {e}");
            std::process::exit(1);
        }
    };

    if args[0] == "gui" {
        if let Err(e) = gui::calistir() {
            eprintln!("pencere acilamadi: {e}");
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
            "--say" => cmd_stats_say(&cache),
            _ => usage(),
        };
        if let Err(e) = r {
            eprintln!("hata: {e}");
            std::process::exit(1);
        }
        return;
    }

    if args[0] == "parse" {
        let r = cmd_parse(&cache, &args[1]);
        if let Err(e) = r {
            eprintln!("hata: {e}");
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
        eprintln!("hata: {e}");
        std::process::exit(1);
    }
}
