//! Claim checks. Each takes Coingecko responses as fetched and the claim, and returns what the
//! data shows; nothing here calls the network.

use serde_json::Value;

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

    let verdict = if claimed_usd >= low * (1.0 - NEAR) && claimed_usd <= high * (1.0 + NEAR) {
        Verdict::Matches
    } else if claimed_usd >= low / FAR && claimed_usd <= high * FAR {
        Verdict::Off
    } else {
        Verdict::FarOff
    };
    CapFinding { verdict, claimed_usd, observed_usd: Some((low, high)), last_trade_age_s: Some(posted_ts - newest.0) }
}
