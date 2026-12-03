//! Coingecko pro API client. Every call is kept, so a receipt can name the request behind each
//! figure.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

const BASE: &str = "https://pro-api.coingecko.com/api/v3";

/// One request made for a check: the path (no key in it) and when it was answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub path: String,
    pub fetched_ts: i64,
}

pub struct Client {
    key: String,
    pub calls: Vec<Call>,
}

impl Client {
    /// Reads the key from `COINGECKO_API_KEY`.
    pub fn from_env() -> Result<Self, String> {
        let key = std::env::var("COINGECKO_API_KEY").map_err(|_| "COINGECKO_API_KEY is not set".to_string())?;
        Ok(Client { key: key.trim().to_string(), calls: Vec::new() })
    }

    pub fn get(&mut self, path: &str) -> Result<Value, String> {
        let mut response = ureq::get(format!("{BASE}{path}"))
            .header("x-cg-pro-api-key", &self.key)
            .header("accept", "application/json")
            .call()
            .map_err(|e| format!("{path}: {e}"))?;
        let body: Value = response.body_mut().read_json().map_err(|e| format!("{path}: {e}"))?;
        let fetched_ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        self.calls.push(Call { path: path.to_string(), fetched_ts });
        Ok(body)
    }
}

/// Everything fetched for one post, in the shape the files under `fixtures/` have.
pub fn gather(client: &mut Client, mint: &str, posted_ts: i64) -> Result<Value, String> {
    let token = client.get(&format!("/onchain/networks/solana/tokens/{mint}?include=top_pools"))?;
    let info = client.get(&format!("/onchain/networks/solana/tokens/{mint}/info"))?;
    let top_pool = token
        .pointer("/data/relationships/top_pools/data/0/id")
        .and_then(Value::as_str)
        .and_then(|id| id.strip_prefix("solana_"))
        .map(str::to_string);
    let (mut minute, mut hour) = (Value::Null, Value::Null);
    if let Some(pool) = &top_pool {
        // A candle that opens in the post's own minute is still "at the post".
        let before = posted_ts + 60;
        let candles = format!("/onchain/networks/solana/pools/{pool}/ohlcv");
        minute = client.get(&format!("{candles}/minute?aggregate=1&before_timestamp={before}&limit=5&currency=usd"))?;
        hour = client.get(&format!("{candles}/hour?aggregate=1&before_timestamp={before}&limit=24&currency=usd"))?;
    }
    Ok(json!({
        "post": {"mint": mint, "posted_ts": posted_ts},
        "top_pool": top_pool,
        "cg": {"token": token, "info": info, "ohlcv_minute": minute, "ohlcv_hour": hour},
    }))
}
