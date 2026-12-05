//! Fetch istegi icin hash listesi hazirlama.
//!
//! Olculen kisit (2026-12-06): `/api/trade2/fetch/{hash,...}` en fazla 10 hash
//! kabul ediyor. 11 hash gonderildiginde 11 sonuc degil, istegin TAMAMI
//! reddediliyor: HTTP 400, `{"error":{"code":2,"message":"Invalid query"}}`.
//! Bu yuzden bolme zorunlu ve sinir sabit.

/// Tek istekte gonderilebilecek en fazla hash. Olculdu, tahmin degil.
pub const AZAMI_HASH: usize = 10;

/// Hash listesini en fazla `AZAMI_HASH` elemanli dilimlere boler.
///
/// Bos liste icin bos dilim listesi doner: bos fetch istegi atilmaz.
pub fn dilimle(hashes: &[String]) -> Vec<&[String]> {
    if hashes.is_empty() {
        return Vec::new();
    }
    hashes.chunks(AZAMI_HASH).collect()
}

/// Tek bir fetch istegi icin tam URL. Cagiran, `dilimle` ciktisini tek tek
/// verir; boylece sinir asla asilmaz.
pub fn fetch_url(hashes: &[String], query_id: &str) -> Option<String> {
    if hashes.is_empty() || hashes.len() > AZAMI_HASH {
        return None;
    }
    Some(format!(
        "https://www.pathofexile.com/api/trade2/fetch/{}?query={}",
        hashes.join(","),
        query_id
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("h{i:02}")).collect()
    }

    #[test]
    fn bos_liste_bos_dilim_verir() {
        assert!(dilimle(&[]).is_empty());
    }

    #[test]
    fn tam_on_hash_tek_dilim() {
        let g = h(10);
        let d = dilimle(&g);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].len(), 10);
    }

    #[test]
    fn onbir_hash_ikiye_bolunur() {
        let g = h(11);
        let d = dilimle(&g);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].len(), 10);
        assert_eq!(d[1].len(), 1);
    }

    #[test]
    fn hicbir_dilim_siniri_asmaz() {
        for n in 0..=35 {
            for d in dilimle(&h(n)) {
                assert!(
                    d.len() <= AZAMI_HASH,
                    "{n} hash -> {} elemanli dilim",
                    d.len()
                );
            }
        }
    }

    #[test]
    fn url_onbir_hash_uretmez() {
        // Olculen hata: 11 hash -> HTTP 400. Fonksiyon bunu hic uretmemeli.
        assert!(fetch_url(&h(11), "q").is_none());
        assert!(fetch_url(&h(10), "q").is_some());
        assert!(fetch_url(&[], "q").is_none());
    }

    #[test]
    fn url_bicimi_dogru() {
        let u = fetch_url(&h(2), "abc").unwrap();
        assert_eq!(
            u,
            "https://www.pathofexile.com/api/trade2/fetch/h00,h01?query=abc"
        );
    }

    /// Butun bolumlerin birlesimi girdiyle ayni: hash kaybolmaz, tekrarlanmaz.
    #[test]
    fn dilimler_girdiyi_aynen_kapsar() {
        for n in [1usize, 9, 10, 11, 21, 30] {
            let g = h(n);
            let d = dilimle(&g);
            let duz: Vec<String> = d.iter().flat_map(|s| s.iter().cloned()).collect();
            assert_eq!(duz, g, "{n} hash icin bolumleme bozuk");
        }
    }
}
