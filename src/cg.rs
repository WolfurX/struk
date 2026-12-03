//! Coingecko pro API client. Every call is kept, so a receipt can name the request behind each
//! figure.

use std::time::Duration;

use serde_json::{Value, json};

use crate::time;

const BASE: &str = "https://pro-api.coingecko.com/api/v3";
const SOLANA: &str = "/onchain/networks/solana";

/// One request made for a check: the path (no key in it) and when it was answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub path: String,
    pub fetched_ts: i64,
}

pub struct Client {
    key: String,
    agent: ureq::Agent,
    pub calls: Vec<Call>,
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).build().into()
}

impl Client {
    /// Reads the key from `COINGECKO_API_KEY`.
    pub fn from_env() -> Result<Self, String> {
        let key = std::env::var("COINGECKO_API_KEY").map_err(|_| "COINGECKO_API_KEY is not set".to_string())?;
        Ok(Client { key: key.trim().to_string(), agent: agent(), calls: Vec::new() })
    }

    pub fn get(&mut self, path: &str) -> Result<Value, String> {
        let mut response = self
            .agent
            .get(format!("{BASE}{path}"))
            .header("x-cg-pro-api-key", &self.key)
            .header("accept", "application/json")
            .call()
            .map_err(|e| format!("{path}: {e}"))?;
        let body: Value = response.body_mut().read_json().map_err(|e| format!("{path}: {e}"))?;
        self.calls.push(Call { path: path.to_string(), fetched_ts: time::now() });
        Ok(body)
    }

    /// The calls made since the last take, as receipt sources.
    pub fn take_sources(&mut self) -> Value {
        std::mem::take(&mut self.calls).iter().map(|c| json!({"path": c.path, "fetched_ts": c.fetched_ts})).collect()
    }
}

/// Candles of `pool` priced for `mint`. Without `token=` the endpoint prices the pool's base
/// token, which is the other token when `mint` is the quote side. `before_timestamp` keeps candles
/// that opened at or before it, the one running at `at_ts` included.
fn candles(pool: &str, mint: &str, timeframe: &str, at_ts: i64, limit: u32) -> String {
    format!("{SOLANA}/pools/{pool}/ohlcv/{timeframe}?aggregate=1&before_timestamp={at_ts}&limit={limit}&currency=usd&token={mint}")
}

/// Everything fetched for one post, in the shape the files under `fixtures/` have.
pub fn gather(client: &mut Client, mint: &str, posted_ts: i64) -> Result<Value, String> {
    let token = client.get(&format!("{SOLANA}/tokens/{mint}?include=top_pools"))?;
    // A token minutes old can lack these two; the claims that need them come out unverifiable.
    let info = client.get(&format!("{SOLANA}/tokens/{mint}/info")).unwrap_or(Value::Null);
    let top_holders = client.get(&format!("{SOLANA}/tokens/{mint}/top_holders?holders=20")).unwrap_or(Value::Null);
    let top_pool = token
        .pointer("/data/relationships/top_pools/data/0/id")
        .and_then(Value::as_str)
        .and_then(|id| id.strip_prefix("solana_"))
        .map(str::to_string);
    let (mut minute, mut hour) = (Value::Null, Value::Null);
    if let Some(pool) = &top_pool {
        minute = client.get(&candles(pool, mint, "minute", posted_ts, 10))?;
        hour = client.get(&candles(pool, mint, "hour", posted_ts, 24))?;
    }
    Ok(json!({
        "post": {"mint": mint, "posted_ts": posted_ts},
        "checked_ts": time::now(),
        "top_pool": top_pool,
        "cg": {"token": token, "info": info, "top_holders": top_holders, "ohlcv_minute": minute, "ohlcv_hour": hour},
    }))
}

/// The newest minute candle of `mint` in `pool` opened at or before `ts`: `(open time, closing price)`.
pub fn close_at(client: &mut Client, pool: &str, mint: &str, ts: i64) -> Result<Option<(i64, f64)>, String> {
    let minute = client.get(&candles(pool, mint, "minute", ts, 1))?;
    Ok(crate::check::close_at(&minute, mint, ts))
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Other Solana tokens that trade under the same symbol: how many the search returns, and the
/// largest three by fully diluted value.
pub fn namesakes(client: &mut Client, symbol: &str, mint: &str) -> Result<Value, String> {
    let found = client.get(&format!("/onchain/search/pools?query={}&network=solana&include=base_token", url_encode(symbol)))?;
    Ok(namesakes_in(&found, symbol, mint))
}

pub fn namesakes_in(found: &Value, symbol: &str, mint: &str) -> Value {
    let same = |s: &str| s.trim_start_matches('$').eq_ignore_ascii_case(symbol.trim_start_matches('$'));
    let list = |key: &str| found[key].as_array().map(Vec::as_slice).unwrap_or(&[]);
    // token id -> (fdv, earliest pool creation)
    let mut tokens: Vec<(String, f64, String)> = Vec::new();
    for pool in list("data") {
        let Some(id) = pool.pointer("/relationships/base_token/data/id").and_then(Value::as_str) else { continue };
        let address = id.strip_prefix("solana_").unwrap_or(id);
        let is_namesake = list("included")
            .iter()
            .any(|t| t["id"].as_str() == Some(id) && t.pointer("/attributes/symbol").and_then(Value::as_str).is_some_and(same));
        if address == mint || !is_namesake {
            continue;
        }
        let fdv = pool.pointer("/attributes/fdv_usd").and_then(|v| v.as_str()?.parse::<f64>().ok()).unwrap_or(0.0);
        let created = pool.pointer("/attributes/pool_created_at").and_then(Value::as_str).unwrap_or("").to_string();
        match tokens.iter_mut().find(|t| t.0 == address) {
            Some(t) => {
                t.1 = t.1.max(fdv);
                if !created.is_empty() && (t.2.is_empty() || created < t.2) {
                    t.2 = created;
                }
            }
            None => tokens.push((address.to_string(), fdv, created)),
        }
    }
    tokens.sort_by(|a, b| b.1.total_cmp(&a.1));
    json!({
        "count": tokens.len(),
        "largest": tokens.iter().take(3).map(|t| json!({"mint": t.0, "fdv_usd": t.1.round(), "first_pool_at": t.2})).collect::<Vec<_>>(),
    })
}
