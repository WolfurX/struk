//! The other claim kinds, the ledger arithmetic and the same-symbol search, against recorded
//! Coingecko responses. Expected figures were read from the fixture files or worked by hand.

use std::fs;

use serde_json::{Value, json};
use struk::{
    cg,
    check::{Basis, Claim, Kind, Verdict, check},
    ledger::{self, Post},
    read::Reading,
    site,
};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/2026-12-03");

fn load(name: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(format!("{DIR}/{name}")).unwrap()).unwrap()
}

/// The fixture as if it had been fetched `lag_s` after its post.
fn checked_after(name: &str, lag_s: i64) -> Value {
    let mut doc = load(name);
    doc["checked_ts"] = json!(doc["post"]["posted_ts"].as_i64().unwrap() + lag_s);
    doc
}

fn claim(kind: Kind, value: f64) -> Claim {
    Claim { kind, value, quote: String::new() }
}

#[test]
fn a_fresh_check_judges_liquidity_and_holders() {
    // Recorded for this token: reserve $4,519.77, 112 holders.
    let doc = checked_after("20-phil.json", 120);
    let liquidity = |v| check(&claim(Kind::Liquidity, v), &doc);
    assert_eq!(liquidity(5_000.0).verdict, Verdict::Matches); // within 15%
    assert_eq!(liquidity(9_000.0).verdict, Verdict::Off); // under 2 x 4,519.77 = 9,039.54
    assert_eq!(liquidity(9_100.0).verdict, Verdict::FarOff);
    let holders = check(&claim(Kind::Holders, 124.0), &doc);
    assert_eq!((holders.verdict, holders.observed, holders.basis, holders.lag_s), (Verdict::Matches, Some((112.0, 112.0)), Basis::AtCheck, Some(120)));
    // Holders get a 50% band (sources disagree by up to 45%): 168 is the edge, 2x is 224.
    let holders = |v| check(&claim(Kind::Holders, v), &doc).verdict;
    assert_eq!((holders(168.0), holders(169.0), holders(224.0), holders(225.0)), (Verdict::Matches, Verdict::Off, Verdict::Off, Verdict::FarOff));
}

#[test]
fn a_late_check_shows_the_figure_and_judges_nothing() {
    // The fixture itself was fetched about ten hours after its post.
    let finding = check(&claim(Kind::Liquidity, 9_100.0), &load("20-phil.json"));
    assert_eq!(finding.verdict, Verdict::Unverifiable);
    assert!((finding.observed.unwrap().0 - 4_519.77).abs() < 0.01);
    assert_eq!(finding.lag_s, Some(36_004)); // 14:58:04 minus 04:58:00
}

#[test]
fn an_authority_that_still_exists_contradicts_at_any_lag() {
    let fresh = checked_after("20-phil.json", 60);
    assert_eq!(check(&claim(Kind::MintRevoked, 1.0), &fresh).verdict, Verdict::Matches);
    // Gone now says nothing about ten hours ago.
    let mut late = load("20-phil.json");
    assert_eq!(check(&claim(Kind::FreezeRevoked, 1.0), &late).verdict, Verdict::Unverifiable);
    late["cg"]["info"]["data"]["attributes"]["freeze_authority"] = json!("yes");
    assert_eq!(check(&claim(Kind::FreezeRevoked, 1.0), &late).verdict, Verdict::FarOff);
    // No holder data at all for this token.
    assert_eq!(check(&claim(Kind::MintRevoked, 1.0), &checked_after("18-qusd.json", 60)).verdict, Verdict::Unverifiable);
}

#[test]
fn top_ten_share_leaves_the_pool_out() {
    let mut doc = checked_after("20-phil.json", 60);
    let share = |label: Option<&str>, pct: &str| json!({"label": label, "percentage": pct});
    let mut holders = vec![share(Some("LP"), "30.0")];
    holders.extend(["3", "3", "3", "3", "2", "2", "2", "2", "1", "1", "1"].map(|p| share(None, p)));
    doc["cg"]["top_holders"] = json!({"data": {"attributes": {"holders": holders}}});
    // Ten largest without the pool: 4 x 3 + 4 x 2 + 2 x 1 = 22. With it the figure would be 51.
    let finding = check(&claim(Kind::Top10Pct, 22.5), &doc);
    assert_eq!((finding.verdict, finding.observed), (Verdict::Matches, Some((22.0, 22.0))));
    // The fixtures were recorded without the holder list.
    assert_eq!(check(&claim(Kind::Top10Pct, 22.5), &checked_after("09-qi.json", 60)).observed, None);
}

#[test]
fn day_volume_is_the_top_pool_hourly_sum_before_the_post() {
    // Summed outside this crate from the recorded hourly candles: 41,715.18 over 24 candles, the
    // newest opened 3,480 s before the post.
    let finding = check(&claim(Kind::Volume24h, 45_000.0), &load("20-phil.json"));
    assert_eq!((finding.verdict, finding.basis, finding.lag_s), (Verdict::Matches, Basis::AtPost, Some(3_480)));
    assert!((finding.observed.unwrap().0 - 41_715.18).abs() < 0.01);
    assert_eq!(check(&claim(Kind::Volume24h, 45_000.0), &load("03-synergyuni.json")).verdict, Verdict::Unverifiable);
}

#[test]
fn market_cap_goes_through_the_same_door() {
    let finding = check(&claim(Kind::MarketCap, 1_400_000.0), &load("09-qi.json"));
    assert_eq!((finding.verdict, finding.basis), (Verdict::FarOff, Basis::AtPost));
}

fn phil_entry() -> Value {
    let doc = load("20-phil.json");
    let post = Post { url: "https://example.com/post/1".into(), author: "example".into(), posted_ts: 1_796_273_880, text: "made-up text".into(), source: "operator".into() };
    let reading = Reading { mint: None, claims: vec![claim(Kind::MarketCap, 28_700.0), claim(Kind::Holders, 124.0)], dropped: 0 };
    let receipt = ledger::receipt(&post, &reading, &doc, &Value::Null, json!([{"path": "/onchain/x", "fetched_ts": 1_796_309_884}]));
    json!({"hash": ledger::hash(&receipt), "receipt": receipt, "followups": [], "anchor": null})
}

#[test]
fn a_receipt_carries_the_value_at_the_post_and_a_stable_fingerprint() {
    let entry = phil_entry();
    let receipt = &entry["receipt"];
    // Close of the newest candle at the post, 3.0229220e-5, times supply 949,053,902.84.
    assert_eq!(receipt["at_post"], json!({"fdv_usd": 28_689.0, "last_trade_age_s": 120}));
    assert_eq!(receipt["findings"][0]["verdict"], "matches");
    assert_eq!(receipt["findings"][1]["verdict"], "unverifiable");
    assert_eq!(receipt["text_sha256"].as_str().unwrap().len(), 64);
    assert!(receipt.to_string().find("made-up text").is_none());
    assert_eq!(entry["hash"], ledger::hash(&phil_entry()["receipt"]).as_str());
    // Reading the receipt back from disk text gives the same fingerprint.
    let reread: Value = serde_json::from_str(&serde_json::to_string_pretty(receipt).unwrap()).unwrap();
    assert_eq!(entry["hash"], ledger::hash(&reread).as_str());
}

#[test]
fn follow_ups_come_due_once_and_compare_with_the_value_at_the_post() {
    let mut entry = phil_entry();
    let posted = 1_796_273_880;
    assert_eq!(ledger::due(&entry, posted + 3_599), Vec::<i64>::new());
    assert_eq!(ledger::due(&entry, posted + 90_000), vec![3_600, 86_400]);
    // Half the price an hour later: 1.5114610e-5 x 949,053,902.84 = 14,344.58.
    let record = ledger::followup(&entry, 3_600, Some((posted + 3_540, 1.511_461e-5)), posted + 4_000);
    assert_eq!((record["fdv_usd"].as_f64(), record["change_pct"].as_f64()), (Some(14_345.0), Some(-50.0)));
    entry["followups"] = json!([record]);
    assert_eq!(ledger::due(&entry, posted + 90_000), vec![86_400]);
    // No candle at all: recorded, with no figure.
    assert_eq!(ledger::followup(&entry, 86_400, None, 0)["change_pct"], Value::Null);
}

#[test]
fn same_symbol_search_groups_pools_by_token() {
    // A made-up search response: two pools of one large namesake, one small namesake, one pool
    // of the token itself and one unrelated token.
    let pool = |token: &str, fdv: &str, created: &str| {
        json!({"attributes": {"fdv_usd": fdv, "pool_created_at": created}, "relationships": {"base_token": {"data": {"id": format!("solana_{token}")}}}})
    };
    let token = |address: &str, symbol: &str| json!({"id": format!("solana_{address}"), "attributes": {"symbol": symbol}});
    let found = json!({
        "data": [pool("BIG", "45000000", "2026-08-12T10:51:40Z"), pool("BIG", "46000000", "2026-07-23T19:07:17Z"), pool("SMALL", "9000", "2026-12-01T00:00:00Z"),
                 pool("SELF", "10000", "2026-12-03T00:00:00Z"), pool("OTHER", "700", "2026-11-01T00:00:00Z")],
        "included": [token("BIG", "STONK"), token("SMALL", "stonk"), token("SELF", "STONK"), token("OTHER", "STONKS")],
    });
    assert_eq!(
        cg::namesakes_in(&found, "$STONK", "SELF"),
        json!({"count": 2, "largest": [
            {"mint": "BIG", "fdv_usd": 46_000_000.0, "first_pool_at": "2026-07-23T19:07:17Z"},
            {"mint": "SMALL", "fdv_usd": 9_000.0, "first_pool_at": "2026-12-01T00:00:00Z"},
        ]})
    );
}

#[test]
fn pages_render_the_entry_with_the_attribution() {
    let mut entry = phil_entry();
    entry["followups"] = json!([ledger::followup(&entry, 3_600, Some((1_796_277_420, 1.511_461e-5)), 0)]);
    let summaries = [ledger::Summary::of(&entry)];
    let index = site::index(&summaries, &[entry.clone()], false, None, 1_796_400_000);
    assert!(index.contains("Data by <a href=\"https://www.coingecko.com/en/api\">Coingecko API</a>"));
    assert!(index.contains("said $28.7K, data shows $28.0K to $28.7K in the 5 min before the post"));
    assert!(index.contains("-50%"));
    assert!(!index.contains("<form"));
    // A receipt of pasted text keeps its own page and stays off the ledger.
    let mut pasted = entry.clone();
    pasted["receipt"]["post"]["source"] = json!("pasted");
    assert!(!site::index(&[ledger::Summary::of(&pasted)], &[pasted.clone()], false, None, 1_796_400_000).contains("example.com/post/1"));
    let own_page = site::receipt_page(&pasted, "devnet", None);
    assert!(own_page.contains("pasted by a visitor") && !own_page.contains("href=\"https://example.com/post/1\""));
    let page = site::receipt_page(&entry, "devnet", None);
    assert!(page.contains("$14.3K") && page.contains("queued, written within a few minutes") && page.contains("/onchain/x"));
    // The receipt opens with the verdict in a sentence; the proof sits in a closed section below it.
    assert!(page.contains("<p class=\"verdict\">2 claims in this post: 1 matches the data, 1 could not be checked.</p>"));
    assert!(page.find("<details>").unwrap() < page.find("/onchain/x").unwrap());
    assert_eq!([site::money(0.0), site::money(16.62), site::money(0.4), site::money(28_689.0), site::money(1_400_000.0)], ["$0", "$17", "$0.40", "$28.7K", "$1.40M"]);
}

#[test]
fn every_recorded_token_keeps_its_fingerprint_through_a_file() {
    // Fully diluted values are products of long decimals; one that changed in its last digit on
    // the way through a file would no longer match the hash on chain.
    for entry in fs::read_dir(DIR).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        if name == "claims.json" {
            continue;
        }
        let doc = load(&name);
        let post = Post { url: String::new(), author: String::new(), posted_ts: doc["post"]["posted_ts"].as_i64().unwrap(), text: String::new(), source: String::new() };
        let claims = [1_234.5, 98_765.4321, 3_333_333.3].map(|v| claim(Kind::MarketCap, v)).into_iter().chain([claim(Kind::Liquidity, 9_999.9), claim(Kind::Volume24h, 1.0)]).collect();
        let receipt = ledger::receipt(&post, &Reading { mint: None, claims, dropped: 0 }, &doc, &Value::Null, json!([]));
        let reread: Value = serde_json::from_str(&serde_json::to_string_pretty(&receipt).unwrap()).unwrap();
        assert_eq!(ledger::hash(&receipt), ledger::hash(&reread), "{name}");
    }
}

#[test]
fn candles_priced_for_the_other_token_of_the_pool_judge_nothing() {
    // Recorded 2026-12-03: a token whose top pool lists it as the quote side. The pool's candle
    // endpoint returned the base token's price (about $150 a unit), which times this token's
    // supply reads as $150 billion against a stated $19.2K.
    let mint = "GZgFCKuf33hb3EMW3RyCGbvAFEE37JZHxKWtqWgUSTNK";
    let doc = |priced: &str, row: Value| {
        json!({
            "post": {"posted_ts": 1_796_340_240_i64},
            "checked_ts": 1_796_340_300_i64,
            "cg": {
                "token": {"data": {"attributes": {"address": mint, "normalized_total_supply": "1000000000.0"}}},
                "ohlcv_minute": {"data": {"attributes": {"ohlcv_list": [row]}}, "meta": {"base": {"address": priced}}},
            },
        })
    };
    let other = doc("NVDAVuiB7hwd3m5Wa1JuHNovPaPG6BH1QNztbKFxNjv", json!([1_796_340_240_i64, 149.987, 150.883, 149.976, 149.983, 2165.4]));
    let finding = check(&claim(Kind::MarketCap, 19_200.0), &other);
    assert_eq!((finding.verdict, finding.observed), (Verdict::Unverifiable, None));
    assert_eq!(struk::check::close_at(&other["cg"]["ohlcv_minute"], mint, 1_796_340_240), None);
    // The same minute from the token's own candle endpoint: low 2.4812e-5, high 2.8743e-5, so $24.8K to $28.7K.
    let own = doc(mint, json!([1_796_340_240_i64, 2.855_780_7e-5, 2.874_272e-5, 2.481_223_6e-5, 2.572_666e-5, 2181.2]));
    let finding = check(&claim(Kind::MarketCap, 19_200.0), &own);
    assert_eq!(finding.verdict, Verdict::Off);
    let (low, high) = finding.observed.unwrap();
    assert!((low - 24_812.0).abs() < 1.0 && (high - 28_743.0).abs() < 1.0, "{low} {high}");
}

#[test]
fn track_records_and_per_token_results_count_what_they_say() {
    // Made-up summaries: channel A pitched token X twice (first at t=100) and token Y once;
    // channel B pitched X later. Changes after 24 h: A/X -95 then -99, A/Y +10, B/X -50.
    let s = |author: &str, mint: &str, posted: i64, day: Option<f64>, hour: f64, verdict: &str| ledger::Summary {
        id: format!("{author}{posted}"),
        posted_ts: posted,
        checked_ts: posted,
        url: format!("https://t.me/{author}/{posted}"),
        author: author.to_string(),
        source: "telegram".to_string(),
        mint: mint.to_string(),
        listed: true,
        verdicts: vec![verdict.to_string()],
        followups: [Some((3_600, hour)), day.map(|d| (86_400, d))].into_iter().flatten().collect(),
        anchor_cluster: None,
        text_sha256: String::new(),
    };
    let all = vec![
        s("a", "X", 100, Some(-95.0), -40.0, "matches"),
        s("a", "X", 200, Some(-99.0), -60.0, "far_off"),
        s("a", "Y", 300, Some(10.0), 5.0, "off"),
        s("b", "X", 400, Some(-50.0), -10.0, "matches"),
        s("c", "Z", 500, None, -20.0, "matches"),
    ];
    let a = ledger::track(&all, "a");
    // Median of -99, -95, +10 is -95; two of three at -90 or below.
    assert_eq!((a.calls, a.after_s, a.followed, a.median, a.down90, a.off, a.far_off), (3, 86_400, 3, Some(-95.0), 2, 1, 1));
    // No 24 h follow-up yet: judged at 1 h.
    let c = ledger::track(&all, "c");
    assert_eq!((c.after_s, c.followed, c.median), (3_600, 1, Some(-20.0)));
    // Per token, each counted once at its first pitch: X -95 (t=100), Y +10.
    let mut day = ledger::per_token(&all, 86_400);
    day.sort_by(f64::total_cmp);
    assert_eq!(day, vec![-95.0, 10.0]);
    // A pasted receipt is not listed and counts for nobody.
    let mut pasted = s("a", "W", 600, Some(-100.0), -100.0, "far_off");
    pasted.listed = false;
    let with_pasted: Vec<_> = all.iter().cloned().chain([pasted]).collect();
    assert_eq!(ledger::track(&with_pasted, "a"), a);
}

#[test]
fn a_correction_withdraws_a_finding_without_touching_the_receipt() {
    let doc = load("09-qi.json");
    let post = Post { url: "https://example.com/post/2".into(), author: "example".into(), posted_ts: doc["post"]["posted_ts"].as_i64().unwrap(), text: "made-up".into(), source: "operator".into() };
    let reading = Reading { mint: None, claims: vec![claim(Kind::MarketCap, 1_400_000.0)], dropped: 0 };
    let receipt = ledger::receipt(&post, &reading, &doc, &Value::Null, json!([]));
    let mut entry = json!({"hash": ledger::hash(&receipt), "receipt": receipt, "followups": [], "anchor": null});
    assert_eq!(ledger::Summary::of(&entry).verdicts, ["far_off"]);
    entry["corrections"] = json!([{"kind": "market_cap", "note": "an entry price, not the cap at the post", "ts": 0}]);
    // The fingerprint still matches; the summary no longer counts the verdict; the page says why.
    assert_eq!(entry["hash"], ledger::hash(&entry["receipt"]).as_str());
    assert_eq!(ledger::Summary::of(&entry).verdicts, ["withdrawn"]);
    assert!(site::receipt_page(&json!({"receipt": entry["receipt"]}), "devnet", None).contains("The one claim in this post is far off."));
    let page = site::receipt_page(&entry, "devnet", None);
    assert!(page.contains("withdrawn: an entry price, not the cap at the post") && page.contains("The finding on the one claim in this post was withdrawn."));
    assert_eq!([site::pct_text(-99.7), site::pct_text(-100.0), site::pct_text(0.2), site::pct_text(-56.75)], ["-99.7%", "-100%", "+0.2%", "-57%"]);
}

#[test]
fn the_mint_account_from_solana_decides_authority_claims() {
    // Coingecko's recorded info says the authorities are gone; a mint account read from the chain
    // two minutes after the post says the freeze authority is still set.
    let mut doc = checked_after("20-phil.json", 120);
    assert_eq!(check(&claim(Kind::FreezeRevoked, 1.0), &doc).verdict, Verdict::Matches);
    doc["solana"] = json!({"slot": 1, "mint_authority": null, "freeze_authority": "So11111111111111111111111111111111111111112"});
    assert_eq!(check(&claim(Kind::FreezeRevoked, 1.0), &doc).verdict, Verdict::FarOff);
    assert_eq!(check(&claim(Kind::MintRevoked, 1.0), &doc).verdict, Verdict::Matches);
}

#[test]
fn a_day_digest_covers_each_follow_up_recorded_that_day() {
    let dir = std::env::temp_dir().join(format!("struk-digest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ledger = ledger::Ledger::open(&dir).unwrap();
    let mut entry = phil_entry();
    // Recorded 2026-12-03 05:58 and 2026-12-04 04:58 UTC.
    entry["followups"] = json!([
        ledger::followup(&entry, 3_600, Some((1_796_277_420, 1.511_461e-5)), 1_796_277_480),
        ledger::followup(&entry, 86_400, Some((1_796_360_220, 1.0e-5)), 1_796_360_280),
    ]);
    ledger.save(&entry).unwrap();
    let id = ledger::id(&entry).to_string();
    // On 12-04 only 12-03 is closed; on 12-05 both are, and 12-03 is not written twice.
    assert_eq!(ledger.write_digests(1_796_360_300).unwrap(), ["2026-12-03"]);
    assert_eq!(ledger.write_digests(1_796_450_000).unwrap(), ["2026-12-04"]);
    assert!(ledger.write_digests(1_796_450_000).unwrap().is_empty());
    let first = &entry["followups"][0];
    assert_eq!(ledger::followup_in_digest(&ledger, &id, first), Some(("2026-12-03".to_string(), true, true)));
    // A follow-up changed after the fact no longer matches its digest.
    let mut edited = first.clone();
    edited["change_pct"] = json!(-10.0);
    assert_eq!(ledger::followup_in_digest(&ledger, &id, &edited), Some(("2026-12-03".to_string(), false, true)));
    let file = ledger.digest("2026-12-03").unwrap();
    assert_eq!(ledger::digest_memo(&file), format!("struk:v1:day:2026-12-03:{}", file["hash"].as_str().unwrap()));
    assert!(ledger.ids().iter().all(|i| i.len() == 12), "the digests folder is not a receipt");
    let _ = fs::remove_dir_all(&dir);
}
