//! Prepares the hash list for a fetch request.
//!
//! Measured limit (2026-12-06): `/api/trade2/fetch/{hash,...}` accepts at most
//! 10 hashes. With 11 hashes the request is not partially served, it is
//! rejected as a whole: HTTP 400,
//! `{"error":{"code":2,"message":"Invalid query"}}`. Splitting is therefore
//! mandatory and the limit is a constant.

/// Maximum number of hashes in a single request. Measured, not estimated.
pub const MAX_HASHES: usize = 10;

/// Splits a hash list into slices of at most `MAX_HASHES` elements.
///
/// An empty list yields no slices: an empty fetch request is never sent.
pub fn chunk(hashes: &[String]) -> Vec<&[String]> {
    if hashes.is_empty() {
        return Vec::new();
    }
    hashes.chunks(MAX_HASHES).collect()
}

/// Full URL for a single fetch request. The caller feeds it one slice at a
/// time, so the limit can never be exceeded.
pub fn fetch_url(hashes: &[String], query_id: &str) -> Option<String> {
    if hashes.is_empty() || hashes.len() > MAX_HASHES {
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
    fn empty_list_yields_no_chunks() {
        assert!(chunk(&[]).is_empty());
    }

    #[test]
    fn exactly_ten_hashes_is_one_chunk() {
        let g = h(10);
        let c = chunk(&g);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].len(), 10);
    }

    #[test]
    fn eleven_hashes_split_in_two() {
        let g = h(11);
        let c = chunk(&g);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].len(), 10);
        assert_eq!(c[1].len(), 1);
    }

    #[test]
    fn no_chunk_ever_exceeds_the_limit() {
        for n in 0..=35 {
            for c in chunk(&h(n)) {
                assert!(
                    c.len() <= MAX_HASHES,
                    "{n} hashes -> a chunk of {}",
                    c.len()
                );
            }
        }
    }

    #[test]
    fn url_is_never_built_for_eleven_hashes() {
        // Measured failure: 11 hashes -> HTTP 400. The function must never
        // produce that request.
        assert!(fetch_url(&h(11), "q").is_none());
        assert!(fetch_url(&h(10), "q").is_some());
        assert!(fetch_url(&[], "q").is_none());
    }

    #[test]
    fn url_format_is_correct() {
        let u = fetch_url(&h(2), "abc").unwrap();
        assert_eq!(
            u,
            "https://www.pathofexile.com/api/trade2/fetch/h00,h01?query=abc"
        );
    }

    /// The concatenation of all chunks equals the input: no hash is lost and
    /// none is duplicated.
    #[test]
    fn chunks_cover_the_input_exactly() {
        for n in [1usize, 9, 10, 11, 21, 30] {
            let g = h(n);
            let c = chunk(&g);
            let flat: Vec<String> = c.iter().flat_map(|s| s.iter().cloned()).collect();
            assert_eq!(flat, g, "chunking is broken for {n} hashes");
        }
    }
}
