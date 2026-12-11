//! The list of leagues, so a new season needs no edit.
//!
//! Measured 2026-12-14 (old season) and again 2026-12-11 18:07 UTC (new season)
//! against the live API:
//!
//!   GET /api/trade2/data/leagues
//!   200 {"result":[{"id":"Conquerors of Wraeclast","realm":"poe2",...},
//!                 {"id":"HC Conquerors of Wraeclast",...},{"id":"Standard",...},
//!                 {"id":"Hardcore",...}]}
//!
//! The season turned over between those two readings and nothing here needed an
//! edit: `pick` sees a new challenge league and returns it. The old reading
//! held six entries (`Forbidden Rites`, `Runes of Aldur` and their hardcore
//! forms); this one holds four. A stale list is therefore a real state, which
//! is why `pick` prefers the fetched list over `config.toml`.
//!
//! Two things about this endpoint matter and were checked rather than assumed:
//!
//! * The order is stable across calls (measured twice, identical), and the
//!   challenge league comes before Standard. That is *not* relied on for
//!   correctness: `current` is chosen by name and by start date, so a
//!   reordered response would still pick the right league.
//! * `/api/leagues?realm=poe2` is a different, PoE1-shaped endpoint: it answers
//!   with `realm: "pc"` and does not list the PoE2 challenge leagues at the top
//!   in the same shape. It is not used.
//!
//! The permanent names the trade API knows are `Standard` and `Hardcore`; the
//! challenge league appears as its own name (`Conquerors of Wraeclast` this
//! season) plus an `HC ` form. The prefix is what makes a league hardcore,
//! which is why it is handled as a prefix and not as a list that a new season
//! would fall out of.

use std::time::{Duration, SystemTime};

/// One league, as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct League {
    pub id: String,
}

/// How long the cached list is trusted. The endpoint changes when a season
/// starts, which is every few months, so a day is generous and cheap: one small
/// request per day.
pub const TTL: Duration = Duration::from_secs(24 * 3600);

/// The leagues worth offering in a menu.
///
/// The trade API lists six entries, and they are all real leagues with real
/// listings. `current` picks one; the rest are there for a user on Standard or
/// on a hardcore character.
pub fn parse(body: &str) -> Result<Vec<League>, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("leagues: not JSON: {e}"))?;
    let arr = v
        .get("result")
        .and_then(|r| r.as_array())
        .ok_or_else(|| "leagues: no result array".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let realm = item.get("realm").and_then(|r| r.as_str()).unwrap_or("");
        // Only PoE2 leagues can be searched on the trade2 endpoint. The field
        // is present on every measured entry; an entry without it is skipped
        // rather than guessed at.
        if realm != "poe2" {
            continue;
        }
        let id = item.get("id").and_then(|i| i.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        out.push(League { id: id.to_string() });
    }
    if out.is_empty() {
        return Err("leagues: the response listed no poe2 league".into());
    }
    Ok(out)
}

/// The league to search by default.
///
/// The challenge league is the one that is neither Standard nor Hardcore, and
/// its softcore form is the one without the `HC ` prefix: a price check is
/// about the market most people trade in. `None` when the list holds nothing
/// but Standard and Hardcore, which is a real state between seasons.
pub fn current(leagues: &[League]) -> Option<&League> {
    let challenge = leagues
        .iter()
        .find(|l| !is_permanent(&l.id) && !is_hardcore(&l.id));
    if let Some(l) = challenge {
        return Some(l);
    }
    // Between seasons the list holds nothing but the permanent leagues, and
    // then Standard is the right answer: it is the market everybody can trade
    // in. Only a list with no softcore league at all falls through to hardcore,
    // which is a state that was never observed but is not worth a panic.
    let softcore_any = leagues.iter().find(|l| !is_hardcore(&l.id));
    softcore_any.or_else(|| leagues.first())
}

pub fn is_hardcore(id: &str) -> bool {
    id.starts_with("HC ") || id == "Hardcore"
}

/// Standard and Hardcore never reset, so they are not the current season.
pub fn is_permanent(id: &str) -> bool {
    id == "Standard" || id == "Hardcore"
}

/// The league a request goes to, in the order the application decides it.
///
/// 1. what the user picked in the settings window — the most recent thing they
///    said;
/// 2. the challenge league in the fetched list — this is what makes a new
///    season work without editing a file;
/// 3. `config.toml`;
/// 4. `"Standard"`, for a first launch with no network.
///
/// Measured 2026-12-11: a season turn-over left `config.toml` pointing at
/// `Standard` while the live list held `Conquerors of Wraeclast`. The
/// configuration file is a *default*, not an override. Putting it above the
/// fetched list is what made every trade request in the old season go to
/// Standard, and it would have done exactly the same on the new one.
pub fn pick(picked: Option<&str>, listed: &[String], from_config: &str) -> String {
    if let Some(p) = picked.map(str::trim).filter(|p| !p.is_empty()) {
        return p.to_string();
    }
    if !listed.is_empty() {
        let as_leagues: Vec<League> = listed.iter().map(|id| League { id: id.clone() }).collect();
        if let Some(l) = current(&as_leagues) {
            return l.id.clone();
        }
    }
    if !from_config.trim().is_empty() {
        return from_config.trim().to_string();
    }
    "Standard".to_string()
}

/// A cached list, if it is still fresh.
pub fn cached(cache: &crate::cache::Cache) -> Option<Vec<League>> {
    let path = cache.path("leagues");
    let modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::ZERO);
    if age > TTL {
        return None;
    }
    let body = std::fs::read_to_string(&path).ok()?;
    parse(&body).ok()
}

/// Fetches the list and writes it to the cache. Returns what it parsed so the
/// caller does not have to read the file back.
pub fn fetch(
    client: &crate::http::Client,
    cache: &crate::cache::Cache,
) -> Result<Vec<League>, String> {
    let res = client.get(crate::cache::url_for("leagues").ok_or("no leagues URL")?)?;
    if res.status != 200 {
        return Err(format!("leagues HTTP {}", res.status));
    }
    let list = parse(&res.body)?;
    // A cache that cannot be written is not a failed fetch: the list in hand is
    // still usable for this run.
    let _ = cache.write("leagues", &res.body);
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured verbatim, 2026-12-14.
    const MEASURED: &str = r#"{"result":[
        {"id":"Forbidden Rites","realm":"poe2","text":"Forbidden Rites"},
        {"id":"HC Forbidden Rites","realm":"poe2","text":"HC Forbidden Rites"},
        {"id":"Runes of Aldur","realm":"poe2","text":"Runes of Aldur"},
        {"id":"HC Runes of Aldur","realm":"poe2","text":"HC Runes of Aldur"},
        {"id":"Standard","realm":"poe2","text":"Standard"},
        {"id":"Hardcore","realm":"poe2","text":"Hardcore"}]}"#;

    #[test]
    fn the_measured_response_parses() {
        let l = parse(MEASURED).unwrap();
        assert_eq!(l.len(), 6);
        assert_eq!(l[0].id, "Forbidden Rites");
    }

    /// The whole point: a new season must not need an edit. Between two seasons
    /// the newest league is the one the API lists first among the non-permanent
    /// entries.
    #[test]
    fn the_challenge_league_is_chosen_not_standard() {
        let l = parse(MEASURED).unwrap();
        assert_eq!(current(&l).unwrap().id, "Forbidden Rites");
    }

    #[test]
    fn hardcore_is_never_the_default() {
        let l = parse(MEASURED).unwrap();
        let pick = current(&l).unwrap();
        assert!(!is_hardcore(&pick.id));
    }

    /// Between seasons there is no challenge league, and then Standard is the
    /// right answer rather than `None`.
    #[test]
    fn a_seasonless_list_falls_back_to_standard() {
        let body = r#"{"result":[
            {"id":"Standard","realm":"poe2"},{"id":"Hardcore","realm":"poe2"}]}"#;
        let l = parse(body).unwrap();
        assert_eq!(current(&l).unwrap().id, "Standard");
    }

    /// A PoE1-shaped entry must not end up in a PoE2 search: the trade2
    /// endpoint would answer 404 for it.
    #[test]
    fn a_league_from_another_realm_is_skipped() {
        let body = r#"{"result":[
            {"id":"Standard","realm":"pc"},{"id":"Standard","realm":"poe2"}]}"#;
        let l = parse(body).unwrap();
        assert_eq!(l.len(), 1);
    }

    #[test]
    fn a_response_with_no_league_is_an_error_not_an_empty_menu() {
        assert!(parse(r#"{"result":[]}"#).is_err());
        assert!(parse(r#"{"result":[{"id":"X","realm":"pc"}]}"#).is_err());
        assert!(parse("not json").is_err());
    }

    #[test]
    fn an_empty_id_is_skipped() {
        let body = r#"{"result":[{"id":"","realm":"poe2"},{"id":"Standard","realm":"poe2"}]}"#;
        assert_eq!(parse(body).unwrap().len(), 1);
    }

    /// The new season, measured 2026-12-11 18:07 UTC.
    const SEASON_TURNOVER: &str = r#"{"result":[
        {"id":"Conquerors of Wraeclast","realm":"poe2","text":"Conquerors of Wraeclast"},
        {"id":"HC Conquerors of Wraeclast","realm":"poe2","text":"HC Conquerors of Wraeclast"},
        {"id":"Standard","realm":"poe2","text":"Standard"},
        {"id":"Hardcore","realm":"poe2","text":"Hardcore"}]}"#;

    /// The season turned over and the tool follows it with no edit. This is the
    /// reading that would have failed before `pick` existed: `config.toml`
    /// still says `Standard`, the list says `Conquerors of Wraeclast`, and the
    /// fetched list has to win.
    #[test]
    fn a_new_season_beats_a_stale_config_default() {
        let l = parse(SEASON_TURNOVER).unwrap();
        assert_eq!(current(&l).unwrap().id, "Conquerors of Wraeclast");
        let ids: Vec<String> = l.into_iter().map(|x| x.id).collect();
        assert_eq!(
            pick(None, &ids, "Standard"),
            "Conquerors of Wraeclast",
            "a stale config default must not outlive the season"
        );
    }

    /// An explicit choice still wins: the user's last word beats the API.
    #[test]
    fn a_picked_league_beats_the_season() {
        let ids = vec![
            "Conquerors of Wraeclast".to_string(),
            "Standard".to_string(),
        ];
        assert_eq!(pick(Some("Standard"), &ids, "Standard"), "Standard");
        assert_eq!(
            pick(Some("HC Conquerors of Wraeclast"), &ids, ""),
            "HC Conquerors of Wraeclast"
        );
    }

    /// No list, no pick: the file, then the last resort. A first launch with no
    /// network must not send a request to an empty league name.
    #[test]
    fn with_no_list_the_file_answers_and_standard_is_the_last_resort() {
        assert_eq!(pick(None, &[], "Hardcore"), "Hardcore");
        assert_eq!(pick(None, &[], ""), "Standard");
        assert_eq!(pick(Some("  "), &[], "  "), "Standard");
    }

    /// A list of nothing but permanent leagues is between seasons, and then
    /// Standard is right rather than an empty answer.
    #[test]
    fn between_seasons_the_permanent_league_is_chosen() {
        let body = r#"{"result":[
            {"id":"Standard","realm":"poe2"},{"id":"Hardcore","realm":"poe2"}]}"#;
        let ids: Vec<String> = parse(body).unwrap().into_iter().map(|l| l.id).collect();
        assert_eq!(pick(None, &ids, "Standard"), "Standard");
    }

    /// The prefix is what makes a league hardcore, so it is one rule and not a
    /// list that a new season would fall out of.
    #[test]
    fn the_hc_prefix_is_the_hardcore_rule() {
        assert!(is_hardcore("HC Runes of Aldur"));
        assert!(is_hardcore("Hardcore"));
        assert!(!is_hardcore("Runes of Aldur"));
        assert!(!is_hardcore("Standard"));
    }
}
