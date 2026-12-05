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
        "solana": doc["solana"],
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
    // The mint account straight from Solana; a node that does not answer leaves it out.
    doc["solana"] = crate::chain::read_mint(&crate::chain::mainnet_rpc(), &mint).unwrap_or(Value::Null);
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

    /// The ids of every receipt on disk (file names, nothing parsed).
    pub fn ids(&self) -> Vec<String> {
        fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| f.file_name().to_str()?.strip_suffix(".json").filter(|n| !n.starts_with('.')).map(str::to_string))
            .collect()
    }

    /// One receipt by its id (the file name), or by an id prefix.
    pub fn find(&self, id_prefix: &str) -> Option<Value> {
        let ok = !id_prefix.is_empty() && id_prefix.len() <= 64 && id_prefix.bytes().all(|b| b.is_ascii_hexdigit());
        if !ok {
            return None;
        }
        let name = if id_prefix.len() >= 12 { id_prefix[..12].to_string() } else { self.ids().into_iter().find(|i| i.starts_with(id_prefix))? };
        let entry: Value = serde_json::from_str(&fs::read_to_string(self.dir.join(format!("{name}.json"))).ok()?).ok()?;
        entry["hash"].as_str().is_some_and(|h| h.starts_with(id_prefix)).then_some(entry)
    }

    /// Every entry, newest post first. Holds the whole ledger in memory: for tools and tests, not
    /// for the server or the agent loop, which read summaries and one entry at a time.
    pub fn entries(&self) -> Vec<Value> {
        let mut entries: Vec<Value> = self.ids().iter().filter_map(|id| self.find(id)).collect();
        entries.sort_by_key(|e: &Value| std::cmp::Reverse(e["receipt"]["post"]["posted_ts"].as_i64()));
        entries
    }

        fn digest_path(&self, day: &str) -> PathBuf {
        self.dir.join("digests").join(format!("{day}.json"))
    }

    /// The digest of one UTC day (`2026-12-04`), as saved.
    pub fn digest(&self, day: &str) -> Option<Value> {
        let ok = day.len() == 10 && day.bytes().all(|b| b.is_ascii_digit() || b == b'-');
        serde_json::from_str(&fs::read_to_string(self.digest_path(day)).ok().filter(|_| ok)?).ok()
    }

    pub fn save_digest(&self, file: &Value) -> Result<(), String> {
        let day = file["digest"]["day"].as_str().ok_or("digest without a day")?;
        let path = self.digest_path(day);
        fs::create_dir_all(self.dir.join("digests")).map_err(|e| e.to_string())?;
        let part = self.dir.join("digests").join(format!(".{day}.part"));
        let text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())? + "\n";
        fs::write(&part, text).and_then(|()| fs::rename(&part, &path)).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Days that have a digest file, oldest first.
    pub fn digest_days(&self) -> Vec<String> {
        let mut days: Vec<String> = fs::read_dir(self.dir.join("digests"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| f.file_name().to_str()?.strip_suffix(".json").filter(|n| !n.starts_with('.')).map(str::to_string))
            .collect();
        days.sort();
        days
    }

    /// Writes the digest of every closed UTC day before `now` that has follow-ups and no digest
    /// yet. Returns the days written.
    pub fn write_digests(&self, now: i64) -> Result<Vec<String>, String> {
        let today = time::day(now);
        let mut by_day: std::collections::BTreeMap<String, Vec<Value>> = std::collections::BTreeMap::new();
        for id in self.ids() {
            let Some(entry) = self.find(&id) else { continue };
            for f in entry["followups"].as_array().into_iter().flatten() {
                let day = time::day(f["checked_ts"].as_i64().unwrap_or(0));
                if day < today && !self.digest_path(&day).exists() {
                    by_day.entry(day).or_default().push(json!({"id": id, "after_s": f["after_s"], "sha256": hash(f)}));
                }
            }
        }
        let mut written = Vec::new();
        for (day, mut items) in by_day {
            items.sort_by(|a, b| (a["id"].as_str(), a["after_s"].as_i64()).cmp(&(b["id"].as_str(), b["after_s"].as_i64())));
            let digest = json!({"v": 1, "day": day, "followups": items});
            self.save_digest(&json!({"hash": hash(&digest), "digest": digest, "anchor": null}))?;
            written.push(day);
        }
        Ok(written)
    }
}

/// The memo that fingerprints one day's follow-ups.
pub fn digest_memo(file: &Value) -> String {
    format!("struk:v1:day:{}:{}", file["digest"]["day"].as_str().unwrap_or(""), file["hash"].as_str().unwrap_or(""))
}

/// Checks one follow-up against its day's digest: (the digest's day, whether the record's hash is
/// listed there, whether the digest's own hash is intact).
pub fn followup_in_digest(ledger: &Ledger, id: &str, f: &Value) -> Option<(String, bool, bool)> {
    let day = time::day(f["checked_ts"].as_i64()?);
    let file = ledger.digest(&day)?;
    let listed = file["digest"]["followups"].as_array()?.iter().any(|x| x["id"] == id && x["after_s"] == f["after_s"] && x["sha256"] == hash(f).as_str());
    let intact = file["hash"] == hash(&file["digest"]).as_str();
    Some((day, listed, intact))
}

impl Ledger {
    /// A small summary of every receipt, newest post first. Files are read one at a time, so
    /// memory grows with the summaries, not with the receipts.
    pub fn summaries(&self) -> Vec<Summary> {
        let mut all: Vec<Summary> = self.ids().iter().filter_map(|id| self.find(id)).map(|e| Summary::of(&e)).collect();
        all.sort_by_key(|s| std::cmp::Reverse(s.posted_ts));
        all
    }

    /// The listed receipt already filed for the post at `url`.
    pub fn find_post(&self, url: &str) -> Option<Value> {
        if url.is_empty() {
            return None;
        }
        // Channel names are not case-sensitive on Telegram.
        let id = self.summaries().into_iter().find(|s| s.listed && s.url.eq_ignore_ascii_case(url))?.id;
        self.find(&id)
    }
}

/// What the ledger page, the limits and the track records need from one receipt.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub id: String,
    pub posted_ts: i64,
    pub checked_ts: i64,
    pub url: String,
    pub author: String,
    pub source: String,
    pub mint: String,
    pub listed: bool,
    pub verdicts: Vec<String>,
    /// `(after_s, change_pct)` of each follow-up that has a price.
    pub followups: Vec<(i64, f64)>,
    pub anchor_cluster: Option<String>,
    pub text_sha256: String,
}

impl Summary {
    pub fn of(entry: &Value) -> Summary {
        let r = &entry["receipt"];
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        Summary {
            id: id(entry).to_string(),
            posted_ts: r["post"]["posted_ts"].as_i64().unwrap_or(0),
            checked_ts: r["checked_ts"].as_i64().unwrap_or(0),
            url: text(&r["post"]["url"]),
            author: text(&r["post"]["author"]),
            source: text(&r["post"]["source"]),
            mint: text(&r["token"]["mint"]),
            listed: listed(entry),
            // A finding withdrawn by a correction counts as no verdict.
            verdicts: r["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| if correction(entry, f["kind"].as_str().unwrap_or("")).is_some() { "withdrawn".to_string() } else { text(&f["verdict"]) })
                .collect(),
            text_sha256: text(&r["text_sha256"]),
            followups: entry["followups"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| Some((f["after_s"].as_i64()?, f["change_pct"].as_f64()?)))
                .collect(),
            anchor_cluster: entry["anchor"]["cluster"].as_str().map(str::to_string),
        }
    }

    pub fn change_after(&self, after_s: i64) -> Option<f64> {
        self.followups.iter().find(|f| f.0 == after_s).map(|f| f.1)
    }
}

/// A correction recorded against one finding of a receipt, outside its hash: the receipt stays as
/// it was fingerprinted, and the page says the finding is withdrawn and why.
pub fn correction<'a>(entry: &'a Value, kind: &str) -> Option<&'a str> {
    entry["corrections"].as_array()?.iter().find(|c| c["kind"] == kind).and_then(|c| c["note"].as_str())
}

/// How many receipts were checked at or after `since`, optionally only those of one source.
pub fn filed_since(all: &[Summary], since: i64, source: Option<&str>) -> usize {
    all.iter().filter(|s| s.checked_ts >= since).filter(|s| source.is_none_or(|w| s.source == w)).count()
}

/// What happened after one account's posts.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub calls: usize,
    /// Follow-ups at `after_s` with a price, their median change and how many lost 90% or more.
    pub after_s: i64,
    pub followed: usize,
    pub median: Option<f64>,
    pub down90: usize,
    pub off: usize,
    pub far_off: usize,
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (n > 0).then(|| if n % 2 == 1 { values[n / 2] } else { (values[n / 2 - 1] + values[n / 2]) / 2.0 })
}

/// The record of the listed posts in `all` that satisfy `keep`, judged at 24 h when any post has
/// got that far, else at 1 h.
pub fn track_of(all: &[Summary], keep: impl Fn(&Summary) -> bool) -> Track {
    let mine: Vec<&Summary> = all.iter().filter(|s| s.listed && keep(s)).collect();
    let at = |after: i64| mine.iter().filter_map(|s| s.change_after(after)).collect::<Vec<f64>>();
    let (after_s, changes) = match at(86_400) {
        day if !day.is_empty() => (86_400, day),
        _ => (3_600, at(3_600)),
    };
    let verdicts = || mine.iter().flat_map(|s| s.verdicts.iter());
    Track {
        calls: mine.len(),
        after_s,
        followed: changes.len(),
        down90: changes.iter().filter(|c| **c <= -90.0).count(),
        median: median(changes),
        off: verdicts().filter(|v| *v == "off").count(),
        far_off: verdicts().filter(|v| *v == "far_off").count(),
    }
}

pub fn track(all: &[Summary], author: &str) -> Track {
    track_of(all, |s| s.author == author)
}

/// Per token rather than per post: the change after `after_s` from the first listed post about
/// each token. Several channels often pitch the same token; this counts it once.
pub fn per_token(all: &[Summary], after_s: i64) -> Vec<f64> {
    let mut first: std::collections::HashMap<&str, (i64, f64)> = std::collections::HashMap::new();
    for s in all.iter().filter(|s| s.listed && !s.mint.is_empty()) {
        if let Some(change) = s.change_after(after_s) {
            let slot = first.entry(&s.mint).or_insert((s.posted_ts, change));
            if s.posted_ts < slot.0 {
                *slot = (s.posted_ts, change);
            }
        }
    }
    first.into_values().map(|v| v.1).collect()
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
