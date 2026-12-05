//! Claim checks. Each takes Coingecko responses as fetched and the claim, and returns what the
//! data shows; nothing here calls the network.

use serde_json::{Value, json};

use crate::time;

/// A candle counts as "around the post" when it opened at most this long before it: the five
/// minutes before the post's own minute. Pitches are written a little before they are sent, and
/// these tokens move tens of percent a minute, so one closing price would be too strict a test.
const WINDOW_S: i64 = 300 + 59;
/// A claim within this fraction outside the observed range still matches.
const NEAR: f64 = 0.15;
/// A claim more than this factor outside the observed range is far off.
const FAR: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Matches,
    Off,
    FarOff,
    /// The data cannot settle the claim (no trade at or before the post, no supply).
    Unverifiable,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Matches => "matches",
            Verdict::Off => "off",
            Verdict::FarOff => "far_off",
            Verdict::Unverifiable => "unverifiable",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapFinding {
    pub verdict: Verdict,
    pub claimed_usd: f64,
    /// Fully diluted value (total supply times price) over the window, low and high.
    pub observed_usd: Option<(f64, f64)>,
    /// Seconds between the newest trade candle and the post.
    pub last_trade_age_s: Option<i64>,
}

/// Coingecko sends numbers both bare and as strings.
fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Checks a "market cap is X" claim against the token's fully diluted value around the post.
///
/// `token` is the response of `/onchain/networks/{network}/tokens/{mint}`, `minute` the response
/// of `/onchain/networks/{network}/pools/{pool}/ohlcv/minute` for its top pool.
pub fn check_market_cap(token: &Value, minute: &Value, posted_ts: i64, claimed_usd: f64) -> CapFinding {
    let unverifiable = CapFinding { verdict: Verdict::Unverifiable, claimed_usd, observed_usd: None, last_trade_age_s: None };
    if !prices(minute, token.pointer("/data/attributes/address").and_then(Value::as_str).unwrap_or("")) {
        return unverifiable;
    }

    let Some(supply) = token.pointer("/data/attributes/normalized_total_supply").and_then(num).filter(|s| *s > 0.0) else {
        return unverifiable;
    };
    // Rows are [open time, open, high, low, close, volume].
    let mut candles: Vec<(i64, f64, f64)> = minute
        .pointer("/data/attributes/ohlcv_list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row.get(0)?.as_i64()?, num(row.get(2)?)?, num(row.get(3)?)?)))
        .filter(|(ts, _, low)| *ts <= posted_ts && *low > 0.0)
        .collect();
    candles.sort_by_key(|c| std::cmp::Reverse(c.0));
    let Some(newest) = candles.first().copied() else {
        return unverifiable;
    };
    // With no trade in the window, the last trade before it still sets the price.
    let in_window = candles.iter().filter(|c| posted_ts - c.0 <= WINDOW_S).count().max(1);
    let window = &candles[..in_window];
    let low = window.iter().map(|c| c.2).fold(f64::INFINITY, f64::min) * supply;
    let high = window.iter().map(|c| c.1).fold(0.0, f64::max) * supply;

    CapFinding { verdict: band(claimed_usd, low, high), claimed_usd, observed_usd: Some((low, high)), last_trade_age_s: Some(posted_ts - newest.0) }
}

/// A figure read at check time only tells what was true at the post when the check came this soon
/// after it.
pub const FRESH_S: i64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    MarketCap,
    Liquidity,
    Volume24h,
    Holders,
    Top10Pct,
    MintRevoked,
    FreezeRevoked,
}

impl Kind {
    pub const ALL: [Kind; 7] =
        [Kind::MarketCap, Kind::Liquidity, Kind::Volume24h, Kind::Holders, Kind::Top10Pct, Kind::MintRevoked, Kind::FreezeRevoked];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::MarketCap => "market_cap",
            Kind::Liquidity => "liquidity",
            Kind::Volume24h => "volume_24h",
            Kind::Holders => "holders",
            Kind::Top10Pct => "top10_pct",
            Kind::MintRevoked => "mint_revoked",
            Kind::FreezeRevoked => "freeze_revoked",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Yes-or-no kinds carry no figure.
    pub fn is_flag(self) -> bool {
        matches!(self, Kind::MintRevoked | Kind::FreezeRevoked)
    }
}

/// One statement a post makes about its token. `quote` is the run of the post it was read from.
#[derive(Debug, Clone, PartialEq)]
pub struct Claim {
    pub kind: Kind,
    pub value: f64,
    pub quote: String,
}

/// Whether the observed figure is from the post's own minute or from the time of the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    AtPost,
    AtCheck,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub claim: Claim,
    pub verdict: Verdict,
    pub observed: Option<(f64, f64)>,
    pub basis: Basis,
    /// Seconds between the post and the data: the age of the last trade for `AtPost`, how long
    /// after the post the figure was read for `AtCheck`.
    pub lag_s: Option<i64>,
}

impl Finding {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.claim.kind.as_str(),
            "claimed": self.claim.value,
            "quote": self.claim.quote,
            "verdict": self.verdict.as_str(),
            "observed": self.observed.map(|(low, high)| json!({"low": low, "high": high})),
            "basis": match self.basis { Basis::AtPost => "at_post", Basis::AtCheck => "at_check" },
            "lag_s": self.lag_s,
        })
    }
}

/// Holder counts differ between sources: measured on six fresh tokens in one minute (2026-12-05),
/// Coingecko's count was 0.87 to 1.45 times the on-chain owner count. A stated count within this
/// fraction matches.
const HOLDERS_NEAR: f64 = 0.5;

fn band(claimed: f64, low: f64, high: f64) -> Verdict {
    band_near(claimed, low, high, NEAR)
}

fn band_near(claimed: f64, low: f64, high: f64, near: f64) -> Verdict {
    if claimed >= low * (1.0 - near) && claimed <= high * (1.0 + near) {
        Verdict::Matches
    } else if claimed >= low / FAR && claimed <= high * FAR {
        Verdict::Off
    } else {
        Verdict::FarOff
    }
}

/// When the responses in `doc` were fetched.
pub fn checked_ts(doc: &Value) -> Option<i64> {
    doc["checked_ts"].as_i64().or_else(|| doc["fetched_at"].as_str().and_then(time::parse))
}

/// Whether a candle response is priced for `mint`. The response names the token it priced as
/// `meta.base`; a pool's candles are the other token's prices when `mint` is its quote side.
pub fn prices(candles: &Value, mint: &str) -> bool {
    candles.pointer("/meta/base/address").and_then(Value::as_str).is_none_or(|priced| priced == mint)
}

/// The newest minute candle of `mint` opened at or before `ts`: its open time and closing price.
pub fn close_at(minute: &Value, mint: &str, ts: i64) -> Option<(i64, f64)> {
    minute
        .pointer("/data/attributes/ohlcv_list")
        .filter(|_| prices(minute, mint))?
        .as_array()?
        .iter()
        .filter_map(|row| Some((row.get(0)?.as_i64()?, num(row.get(4)?)?)))
        .filter(|(open, close)| *open <= ts && *close > 0.0)
        .max_by_key(|c| c.0)
}

/// Share of supply held by the ten largest holders, the pool's own account left out (wallet
/// trackers leave it out too; Coingecko's `top_10` field counts it).
fn top10_without_pool(top_holders: &Value) -> Option<f64> {
    let holders = top_holders.pointer("/data/attributes/holders")?.as_array()?;
    let shares: Vec<f64> =
        holders.iter().filter(|h| h["label"].as_str() != Some("LP")).filter_map(|h| num(&h["percentage"])).take(10).collect();
    (!shares.is_empty()).then(|| shares.iter().sum())
}

/// Checks one claim against everything fetched for its post (`doc` has the shape of the files
/// under `fixtures/`).
pub fn check(claim: &Claim, doc: &Value) -> Finding {
    let finding = |verdict, observed, basis, lag_s| Finding { claim: claim.clone(), verdict, observed, basis, lag_s };
    let Some(posted_ts) = doc.pointer("/post/posted_ts").and_then(Value::as_i64) else {
        return finding(Verdict::Unverifiable, None, Basis::AtPost, None);
    };
    let cg = &doc["cg"];
    let lag = checked_ts(doc).map(|t| t - posted_ts);
    // A figure read at check time is judged only when the check was fresh.
    let near = if claim.kind == Kind::Holders { HOLDERS_NEAR } else { NEAR };
    let at_check = |observed: Option<f64>| match (observed, lag) {
        (Some(v), Some(l)) if l <= FRESH_S => finding(band_near(claim.value, v, v, near), Some((v, v)), Basis::AtCheck, lag),
        (v, _) => finding(Verdict::Unverifiable, v.map(|v| (v, v)), Basis::AtCheck, lag),
    };
    // An authority that still exists now existed at the post too; one that is gone now may have
    // been dropped after it.
    // The mint account read from Solana decides when there is one; Coingecko's token info otherwise.
    let on_chain = |field: &str| doc["solana"].as_object().map(|m| if m.get(field).is_some_and(|v| !v.is_null()) { "yes" } else { "no" });
    let authority = |field: &str| match (on_chain(field).or_else(|| cg["info"].pointer(&format!("/data/attributes/{field}")).and_then(Value::as_str)), lag) {
        (Some("yes"), _) => finding(Verdict::FarOff, Some((0.0, 0.0)), Basis::AtCheck, lag),
        (Some("no"), Some(l)) if l <= FRESH_S => finding(Verdict::Matches, Some((1.0, 1.0)), Basis::AtCheck, lag),
        (Some("no"), _) => finding(Verdict::Unverifiable, Some((1.0, 1.0)), Basis::AtCheck, lag),
        _ => finding(Verdict::Unverifiable, None, Basis::AtCheck, lag),
    };
    match claim.kind {
        Kind::MarketCap => {
            let cap = check_market_cap(&cg["token"], &cg["ohlcv_minute"], posted_ts, claim.value);
            finding(cap.verdict, cap.observed_usd, Basis::AtPost, cap.last_trade_age_s)
        }
        Kind::Volume24h => {
            // Top pool only, summed from the hourly candles that opened in the 24 hours before the post.
            let mint = cg["token"].pointer("/data/attributes/address").and_then(Value::as_str).unwrap_or("");
            let hours: Vec<(i64, f64)> = cg["ohlcv_hour"]
                .pointer("/data/attributes/ohlcv_list")
                .filter(|_| prices(&cg["ohlcv_hour"], mint))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|row| Some((row.get(0)?.as_i64()?, num(row.get(5)?)?)))
                .filter(|(open, _)| *open <= posted_ts && posted_ts - *open < 86_400)
                .collect();
            match hours.iter().map(|h| h.0).max() {
                Some(newest) => {
                    let total: f64 = hours.iter().map(|h| h.1).sum();
                    finding(band(claim.value, total, total), Some((total, total)), Basis::AtPost, Some(posted_ts - newest))
                }
                None => finding(Verdict::Unverifiable, None, Basis::AtPost, None),
            }
        }
        Kind::Liquidity => at_check(cg["token"].pointer("/data/attributes/total_reserve_in_usd").and_then(num)),
        Kind::Holders => at_check(cg["info"].pointer("/data/attributes/holders/count").and_then(num)),
        Kind::Top10Pct => at_check(top10_without_pool(&cg["top_holders"])),
        Kind::MintRevoked => authority("mint_authority"),
        Kind::FreezeRevoked => authority("freeze_authority"),
    }
}
