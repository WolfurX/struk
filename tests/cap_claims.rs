//! Market-cap claims from real posts, checked against recorded Coingecko responses.
//! Expected verdicts in `claims.json` were worked out outside this crate.

use std::fs;

use serde_json::Value;
use struk::check::{Verdict, check_market_cap};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2026-12-03");

fn load(name: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(format!("{DIR}/{name}")).unwrap()).unwrap()
}

fn check(fixture: &str, claimed_usd: f64) -> struk::check::CapFinding {
    let doc = load(fixture);
    check_market_cap(&doc["cg"]["token"], &doc["cg"]["ohlcv_minute"], doc["post"]["posted_ts"].as_i64().unwrap(), claimed_usd)
}

#[test]
fn sampled_claims_get_their_expected_verdicts() {
    let claims = load("claims.json");
    let claims = claims["claims"].as_array().unwrap();
    assert_eq!(claims.len(), 18);
    let wrong: Vec<String> = claims
        .iter()
        .filter_map(|c| {
            let fixture = c["fixture"].as_str().unwrap();
            let got = check(fixture, c["claimed_usd"].as_f64().unwrap()).verdict.as_str();
            let want = c["expect"].as_str().unwrap();
            (got != want).then(|| format!("{fixture}: got {got}, want {want}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn observed_range_is_supply_times_the_window_low_and_high() {
    // Hand-worked from the two candles before this post: lows 2.9554e-5 and 2.9938e-5, highs
    // 2.9938e-5 and 3.0229e-5, supply 949,053,903.
    let finding = check("20-phil.json", 28_700.0);
    let (low, high) = finding.observed_usd.unwrap();
    assert!((low - 28_049.0).abs() < 1.0, "{low}");
    assert!((high - 28_689.0).abs() < 1.0, "{high}");
    assert_eq!(finding.last_trade_age_s, Some(120));
}

#[test]
fn a_quiet_token_is_priced_at_its_last_trade() {
    // Last trade 9,495 s before the post: outside the window, still the price.
    let finding = check("05-gatto.json", 29_000.0);
    assert_eq!(finding.verdict, Verdict::Matches);
    assert_eq!(finding.last_trade_age_s, Some(9_495));
}

#[test]
fn no_candle_at_or_before_the_post_is_unverifiable() {
    // This pool's recorded minute list is empty; the other fixture has no pool at all.
    for fixture in ["16-noir.json", "03-synergyuni.json"] {
        let finding = check(fixture, 10_000.0);
        assert_eq!(finding.verdict, Verdict::Unverifiable, "{fixture}");
        assert_eq!(finding.observed_usd, None);
    }
}
