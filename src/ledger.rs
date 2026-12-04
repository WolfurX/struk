//! Receipts and what happened after them. One JSON file per receipt under the ledger directory:
//! `{"receipt": .., "hash": .., "followups": [..], "anchor": ..}`. The hash covers `receipt` only,
//! so follow-ups and the Solana anchor are added without changing it.

use std::{fs, path::{Path, PathBuf}};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{cg, check, read::Reading, time};

/// How long after a post its price is looked at again.
pub const FOLLOW_AFTER_S: [i64; 3] = [3_600, 86_400, 604_800];

/// A post as the feeds and the paste form hand it over.
#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    pub url: String,
    pub author: String,
    pub posted_ts: i64,
    pub text: String,
    /// Where the post came from: `telegram` (read from the channel's public page), `telegram_forward`
    /// (forwarded to the bot, origin stated by Telegram), `operator` (a file the operator put in),
    /// `pasted` (typed into the form or the bot by anyone; its account and link are not verified).
    pub source: String,
}

/// Receipts of pasted text have their own page but are not listed: anyone can type any handle.
pub fn listed(entry: &Value) -> bool {
    entry["receipt"]["post"]["source"] != "pasted"
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The fingerprint of a receipt: SHA-256 of its JSON with keys in sorted order (how serde_json
/// writes a map).
pub fn hash(receipt: &Value) -> String {
    sha256_hex(receipt.to_string().as_bytes())
}

/// Builds the receipt for a post from what was read out of it and what Coingecko returned.
/// The post's text is not kept, only its SHA-256.
pub fn receipt(post: &Post, reading: &Reading, doc: &Value, namesakes: &Value, sources: Value) -> Value {
    let token = &doc["cg"]["token"]["data"]["attributes"];
    let supply = token["normalized_total_supply"].as_str().and_then(|s| s.parse::<f64>().ok());
    let at_post = check::close_at(&doc["cg"]["ohlcv_minute"], token["address"].as_str().unwrap_or(""), post.posted_ts)
        .zip(supply)
        .map(|((open, close), supply)| json!({"fdv_usd": (close * supply).round(), "last_trade_age_s": post.posted_ts - open}));
    let findings: Vec<Value> = reading.claims.iter().map(|c| check::check(c, doc).to_json()).collect();
    json!({
        "v": 1,
        "post": {"url": post.url, "author": post.author, "posted_ts": post.posted_ts, "source": post.source},
        "text_sha256": sha256_hex(post.text.as_bytes()),
        "token": {
            "mint": doc["post"]["mint"],
            "name": token["name"],
            "symbol": token["symbol"],
            "top_pool": doc["top_pool"],
            "supply": supply,
        },
        "checked_ts": doc["checked_ts"],
        "at_post": at_post,
        "findings": findings,
        "claims_dropped": reading.dropped,
        "same_symbol": namesakes,
        "sources": sources,
    })
}

/// Reads a post, fetches its token's data, checks every claim and returns the ledger entry.
pub fn process(client: &mut cg::Client, post: &Post) -> Result<Value, String> {
    let reading = crate::read::read(&post.text)?;
    let mint = reading.mint.clone().ok_or("the post names no Solana token address")?;
    client.calls.clear();
    let mut doc = cg::gather(client, &mint, post.posted_ts)
        .map_err(|e| if e.contains("status: 404") { "Coingecko has no data for this token address".to_string() } else { e })?;
    doc["post"]["mint"] = json!(mint);
    let symbol = doc["cg"]["token"]["data"]["attributes"]["symbol"].as_str().unwrap_or("").to_string();
    let namesakes = if symbol.is_empty() { Value::Null } else { cg::namesakes(client, &symbol, &mint).unwrap_or(Value::Null) };
    let receipt = receipt(post, &reading, &doc, &namesakes, client.take_sources());
    Ok(json!({"hash": hash(&receipt), "receipt": receipt, "followups": [], "anchor": null}))
}

pub fn id(entry: &Value) -> &str {
    entry["hash"].as_str().and_then(|h| h.get(..12)).unwrap_or("")
}

pub struct Ledger {
    dir: PathBuf,
}

impl Ledger {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.as_ref().display()))?;
        Ok(Ledger { dir: dir.as_ref().to_path_buf() })
    }

    pub fn save(&self, entry: &Value) -> Result<(), String> {
        let path = self.dir.join(format!("{}.json", id(entry)));
        let text = serde_json::to_string_pretty(entry).map_err(|e| e.to_string())?;
        // Written beside and renamed into place, so a reader in another process never sees half a file.
        let part = self.dir.join(format!(".{}.part", id(entry)));
        fs::write(&part, text + "\n").and_then(|()| fs::rename(&part, &path)).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Every entry, newest post first.
    pub fn entries(&self) -> Vec<Value> {
        let mut entries: Vec<Value> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|f| serde_json::from_str(&fs::read_to_string(f.path()).ok()?).ok())
            .collect();
        entries.sort_by_key(|e: &Value| std::cmp::Reverse(e["receipt"]["post"]["posted_ts"].as_i64()));
        entries
    }

    pub fn find(&self, id_prefix: &str) -> Option<Value> {
        self.entries().into_iter().find(|e| !id_prefix.is_empty() && e["hash"].as_str().is_some_and(|h| h.starts_with(id_prefix)))
    }

    pub fn has_post(&self, url: &str) -> bool {
        self.find_post(url).is_some()
    }

    /// How many receipts were checked at or after `since`, optionally only those of one source.
    pub fn filed_since(&self, since: i64, source: Option<&str>) -> usize {
        self.entries()
            .iter()
            .filter(|e| e["receipt"]["checked_ts"].as_i64().is_some_and(|t| t >= since))
            .filter(|e| source.is_none_or(|s| e["receipt"]["post"]["source"] == s))
            .count()
    }

    /// The receipt already filed for the post at `url`.
    pub fn find_post(&self, url: &str) -> Option<Value> {
        self.entries().into_iter().find(|e| !url.is_empty() && listed(e) && e["receipt"]["post"]["url"] == url)
    }
}

/// The follow-ups of `entry` that are due at `now` and not yet recorded.
pub fn due(entry: &Value, now: i64) -> Vec<i64> {
    let posted = entry["receipt"]["post"]["posted_ts"].as_i64().unwrap_or(i64::MAX / 2);
    let done = |after: i64| entry["followups"].as_array().is_some_and(|f| f.iter().any(|x| x["after_s"] == after));
    let checkable = entry["receipt"]["at_post"]["fdv_usd"].is_number() && entry["receipt"]["token"]["top_pool"].is_string();
    FOLLOW_AFTER_S.into_iter().filter(|after| checkable && now >= posted + after && !done(*after)).collect()
}

/// One follow-up: the fully diluted value `after_s` after the post against the value at the post.
/// A token with no trade since the post keeps its last price; `last_trade_ts` shows that.
pub fn followup(entry: &Value, after_s: i64, price: Option<(i64, f64)>, checked_ts: i64) -> Value {
    let base = entry["receipt"]["at_post"]["fdv_usd"].as_f64().unwrap_or(0.0);
    let supply = entry["receipt"]["token"]["supply"].as_f64().unwrap_or(0.0);
    let fdv = price.map(|(_, close)| (close * supply).round());
    json!({
        "after_s": after_s,
        "fdv_usd": fdv,
        "change_pct": fdv.filter(|_| base > 0.0).map(|f| ((f / base - 1.0) * 1000.0).round() / 10.0),
        "last_trade_ts": price.map(|p| p.0),
        "checked_ts": checked_ts,
    })
}

/// Records every due follow-up of `entry`. Returns how many were added.
pub fn follow(client: &mut cg::Client, entry: &mut Value, now: i64) -> Result<usize, String> {
    let posted = entry["receipt"]["post"]["posted_ts"].as_i64().unwrap_or(0);
    let mint = entry["receipt"]["token"]["mint"].as_str().unwrap_or("").to_string();
    let due = due(entry, now);
    for after in &due {
        let price = cg::close_at(client, &mint, posted + after)?;
        let record = followup(entry, *after, price, time::now());
        entry["followups"].as_array_mut().ok_or("entry has no followups list")?.push(record);
    }
    Ok(due.len())
}
