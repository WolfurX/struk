use std::{
    env, fs,
    io::Read,
    path::Path,
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use struk::{
    anchor::{self, Keypair},
    bot,
    cg::{Client, gather},
    check::check_market_cap,
    feed,
    ledger::{self, Ledger, Post},
    limits::Limits,
    read, site, time,
};

const USAGE: &str = "usage:
  struk run --channels <a,b> [--once] [--interval 300] [--max-new 5] [--site <dir>]
                                        the agent: read new posts from public Telegram channels and inbox/,
                                        check them, follow up on old receipts, write fingerprints to Solana
  struk post <post.json>                check one post ({url, author, posted_at, text}) and add it to the ledger
  struk serve [addr]                    the ledger as a web page with a paste form (default 127.0.0.1:8795)
  struk bot                             the Telegram bot: forward it a pitch, it answers with the receipt
  struk site <dir>                      write the ledger pages as static files
  struk follow                          record the follow-ups that are due
  struk correct <id> <kind> <note>      withdraw one finding of a receipt, with the reason (kept outside its hash)
  struk anchor                          write the fingerprints not yet on Solana
  struk verify <receipt id>             recompute a receipt's fingerprint and find it on Solana
  struk keygen                          create the keypair that pays for fingerprints
  struk read <post.json>                only read the claims out of a post
  struk check <mint> <posted_unix_ts> <claimed_cap_usd>   check one market-cap claim live
  struk check-cap <recorded.json> <claimed_cap_usd>       the same against recorded responses (fixtures/)

environment: COINGECKO_API_KEY, ANTHROPIC_API_KEY, STRUK_LEDGER (default ./ledger), STRUK_MODEL,
             STRUK_CLUSTER (devnet), SOLANA_RPC_URL, STRUK_KEYPAIR (~/.config/struk/anchor.json),
             STRUK_DAILY_CAP (300 receipts a day in all), STRUK_AGENT_DAILY (200) and STRUK_AGENT_HOURLY (10)
             for the agent's own share, STRUK_ORIGIN_KEY (serve only behind a proxy that
             sends it), STRUK_TELEGRAM_TOKEN and STRUK_PUBLIC_URL (bot)";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(Value::Null) => ExitCode::SUCCESS,
        Ok(out) => {
            println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

fn open_ledger() -> Result<Ledger, String> {
    Ledger::open(env::var("STRUK_LEDGER").unwrap_or_else(|_| "ledger".to_string()))
}

fn run(args: &[&str]) -> Result<Value, String> {
    match args {
        ["run", rest @ ..] => agent(rest),
        ["post", path] => {
            let post = load_post(path)?;
            let ledger = open_ledger()?;
            if let Some(entry) = ledger.find_post(&post.url) {
                return Err(format!("already on the ledger as receipt {}", ledger::id(&entry)));
            }
            let entry = ledger::process(&mut Client::from_env()?, &post)?;
            ledger.save(&entry)?;
            Ok(entry)
        }
        ["correct", id, kind, note] => {
            let ledger = open_ledger()?;
            let mut entry = ledger.find(id).ok_or_else(|| format!("no receipt starts with {id}"))?;
            if !entry["receipt"]["findings"].as_array().is_some_and(|f| f.iter().any(|f| f["kind"] == *kind)) {
                return Err(format!("receipt {id} has no {kind} finding"));
            }
            let record = json!({"kind": kind, "note": note, "ts": time::now()});
            match entry["corrections"].as_array_mut() {
                Some(list) => list.push(record),
                None => entry["corrections"] = json!([record]),
            }
            ledger.save(&entry)?;
            Ok(json!({"id": ledger::id(&entry), "corrections": entry["corrections"]}))
        }
        ["bot"] => bot::run(&open_ledger()?, &mut Client::from_env()?).map(|()| Value::Null),
        ["serve"] => serve("127.0.0.1:8795"),
        ["serve", addr] => serve(addr),
        ["site", dir] => {
            let n = write_site(&open_ledger()?, Path::new(dir))?;
            Ok(json!({"pages": n}))
        }
        ["follow"] => Ok(json!({"followups": follow_due(&open_ledger()?, &mut Client::from_env()?)})),
        ["anchor"] => {
            let ledger = open_ledger()?;
            Ok(json!({"anchored": anchor_pending(&ledger)?, "digests_anchored": digest_and_anchor(&ledger)?}))
        }
        ["verify", id] => verify(id),
        ["keygen"] => {
            let keypair = Keypair::create()?;
            Ok(json!({"address": keypair.address()}))
        }
        ["read", path] => {
            let reading = read::read(&load_post(path)?.text)?;
            Ok(json!({
                "mint": reading.mint,
                "claims": reading.claims.iter().map(|c| json!({"kind": c.kind.as_str(), "value": c.value, "quote": c.quote})).collect::<Vec<_>>(),
                "dropped": reading.dropped,
            }))
        }
        ["check", mint, posted_ts, claimed] => {
            let posted_ts: i64 = posted_ts.parse().map_err(|_| format!("posted_unix_ts is not a number: {posted_ts}"))?;
            let mut client = Client::from_env()?;
            let doc = gather(&mut client, mint, posted_ts)?;
            let mut receipt = cap_receipt(&doc, number(claimed)?)?;
            receipt["sources"] = client.take_sources();
            Ok(receipt)
        }
        ["check-cap", path, claimed] => {
            let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let doc: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            cap_receipt(&doc, number(claimed)?)
        }
        _ => Err(USAGE.to_string()),
    }
}

fn number(s: &str) -> Result<f64, String> {
    s.parse().map_err(|_| format!("claimed_cap_usd is not a number: {s}"))
}

fn cap_receipt(doc: &Value, claimed_usd: f64) -> Result<Value, String> {
    let posted_ts = doc.pointer("/post/posted_ts").and_then(Value::as_i64).ok_or("no post.posted_ts")?;
    let finding = check_market_cap(&doc["cg"]["token"], &doc["cg"]["ohlcv_minute"], posted_ts, claimed_usd);
    Ok(json!({
        "post": doc["post"],
        "claim": {"kind": "market_cap", "usd": finding.claimed_usd},
        "verdict": finding.verdict.as_str(),
        "observed_fdv_usd": finding.observed_usd.map(|(low, high)| json!({"low": low.round(), "high": high.round()})),
        "last_trade_age_s": finding.last_trade_age_s,
    }))
}

fn post_from(v: &Value) -> Result<Post, String> {
    let posted_ts = v["posted_ts"]
        .as_i64()
        .or_else(|| v["posted_at"].as_str().and_then(time::parse))
        .ok_or("the post needs posted_at (UTC time) or posted_ts")?;
    Ok(Post {
        url: v["url"].as_str().unwrap_or("").to_string(),
        author: v["author"].as_str().unwrap_or("").to_string(),
        posted_ts,
        text: v["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or("the post has no text")?.to_string(),
        source: v["source"].as_str().unwrap_or("operator").to_string(),
    })
}

fn load_post(path: &str) -> Result<Post, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    post_from(&serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?)
}

fn log(line: &str) {
    println!("{} {line}", time::fmt_utc(time::now()));
}

fn follow_due(ledger: &Ledger, client: &mut Client) -> usize {
    let now = time::now();
    let mut added = 0;
    // One receipt in memory at a time.
    for id in ledger.ids() {
        let Some(mut entry) = ledger.find(&id) else { continue };
        if ledger::due(&entry, now).is_empty() {
            continue;
        }
        match ledger::follow(client, &mut entry, now).and_then(|n| ledger.save(&entry).map(|()| n)) {
            Ok(n) => {
                added += n;
                log(&format!("follow-up {} +{n}", ledger::id(&entry)));
            }
            Err(e) => log(&format!("follow-up {} failed: {e}", ledger::id(&entry))),
        }
    }
    added
}

/// At most this many fingerprints are written per call, so a backlog drains over a few rounds.
const ANCHOR_BATCH: usize = 40;

/// Writes the fingerprint of every entry that has none on the configured cluster yet (a devnet
/// fingerprint is kept under `earlier_anchors` when the cluster changes), then confirms each landed.
fn anchor_pending(ledger: &Ledger) -> Result<usize, String> {
    let (cluster, url) = anchor::cluster();
    let mut pending: Vec<ledger::Summary> = ledger.summaries().into_iter().filter(|s| s.anchor_cluster.as_deref() != Some(cluster.as_str())).collect();
    if pending.is_empty() {
        return Ok(0);
    }
    // Newest first, so fresh receipts are never stuck behind a backlog.
    pending.truncate(ANCHOR_BATCH);
    let keypair = Keypair::load()?;
    let mut sent = Vec::new();
    for id in pending.iter().map(|s| s.id.clone()) {
        let Some(mut entry) = ledger.find(&id) else { continue };
        let memo = anchor::memo_text(entry["hash"].as_str().unwrap_or(""));
        // A memo sent earlier and not yet confirmed may have landed since: look before paying again.
        if let Some(earlier) = entry["pending_anchor"]["signature"].as_str().filter(|_| entry["pending_anchor"]["cluster"] == cluster.as_str()).map(str::to_string) {
            if let Ok(Some((slot, _))) = anchor::transaction_logs(&url, &earlier) {
                if !entry["anchor"].is_null() {
                    let old = entry["anchor"].take();
                    match entry["earlier_anchors"].as_array_mut() {
                        Some(list) => list.push(old),
                        None => entry["earlier_anchors"] = json!([old]),
                    }
                }
                entry["anchor"] = json!({"cluster": cluster, "signature": earlier, "memo": memo, "payer": keypair.address(), "slot": slot});
                entry.as_object_mut().map(|o| o.remove("pending_anchor"));
                ledger.save(&entry)?;
                log(&format!("fingerprint {} confirmed late on {cluster} at slot {slot}", ledger::id(&entry)));
                continue;
            }
        }
        match anchor::send_memo(&url, &keypair, &memo) {
            Ok(signature) => {
                if !entry["anchor"].is_null() {
                    let earlier = entry["anchor"].take();
                    match entry["earlier_anchors"].as_array_mut() {
                        Some(list) => list.push(earlier),
                        None => entry["earlier_anchors"] = json!([earlier]),
                    }
                }
                entry["anchor"] = json!({"cluster": cluster, "signature": signature, "memo": memo, "payer": keypair.address()});
                // An earlier signature that never landed is replaced by this one.
                entry.as_object_mut().map(|o| o.remove("pending_anchor"));
                sent.push(entry);
            }
            Err(e) => {
                log(&format!("fingerprint {} not sent: {e}", ledger::id(&entry)));
                break;
            }
        }
        thread::sleep(Duration::from_millis(400));
    }
    // Only a transaction the cluster confirms goes into the ledger.
    let mut anchored = 0;
    for mut entry in sent {
        let signature = entry["anchor"]["signature"].as_str().unwrap_or("").to_string();
        let landed = (0..15).find_map(|_| {
            thread::sleep(Duration::from_secs(2));
            anchor::transaction_logs(&url, &signature).ok().flatten()
        });
        match landed {
            Some((slot, _)) => {
                entry["anchor"]["slot"] = json!(slot);
                ledger.save(&entry)?;
                anchored += 1;
                log(&format!("fingerprint {} on {cluster} at slot {slot}", ledger::id(&entry)));
            }
            None => {
                // Remember the signature, so the next round checks it before sending again.
                let pending = json!({"cluster": entry["anchor"]["cluster"], "signature": signature});
                if let Some(mut stored) = ledger.find(ledger::id(&entry)) {
                    stored["pending_anchor"] = pending;
                    ledger.save(&stored)?;
                }
                log(&format!("fingerprint {} sent but not confirmed, will check it next round", ledger::id(&entry)));
            }
        }
    }
    Ok(anchored)
}

/// Writes the digests of closed days and the fingerprints of digests not yet on the configured
/// cluster. One memo a day covers every follow-up recorded that day.
fn digest_and_anchor(ledger: &Ledger) -> Result<usize, String> {
    for day in ledger.write_digests(time::now())? {
        log(&format!("digest {day} written"));
    }
    let (cluster, url) = anchor::cluster();
    let pending: Vec<Value> = ledger
        .digest_days()
        .iter()
        .filter_map(|d| ledger.digest(d))
        .filter(|f| f["anchor"]["cluster"].as_str() != Some(cluster.as_str()))
        .collect();
    if pending.is_empty() {
        return Ok(0);
    }
    let keypair = Keypair::load()?;
    let mut anchored = 0;
    for mut file in pending {
        let memo = ledger::digest_memo(&file);
        let signature = anchor::send_memo(&url, &keypair, &memo)?;
        let landed = (0..15).find_map(|_| {
            thread::sleep(Duration::from_secs(2));
            anchor::transaction_logs(&url, &signature).ok().flatten()
        });
        let Some((slot, _)) = landed else {
            log(&format!("digest {} sent but not confirmed, will retry", file["digest"]["day"]));
            continue;
        };
        if !file["anchor"].is_null() {
            let earlier = file["anchor"].take();
            file["earlier_anchors"] = json!([earlier]);
        }
        file["anchor"] = json!({"cluster": cluster, "signature": signature, "memo": memo, "payer": keypair.address(), "slot": slot});
        ledger.save_digest(&file)?;
        anchored += 1;
        log(&format!("digest {} on {cluster} at slot {slot}", file["digest"]["day"].as_str().unwrap_or("")));
    }
    Ok(anchored)
}

fn memo_on_chain(cluster: &str, signature: &str, memo: &str) -> Result<Value, String> {
    let url = env::var("SOLANA_RPC_URL").unwrap_or_else(|_| format!("https://api.{cluster}.solana.com"));
    let logs = anchor::transaction_logs(&url, signature)?;
    Ok(json!({
        "cluster": cluster,
        "signature": signature,
        "slot": logs.as_ref().map(|l| l.0),
        "memo_holds_hash": logs.is_some_and(|(_, lines)| lines.iter().any(|l| l.contains(memo))),
    }))
}

fn verify(id_prefix: &str) -> Result<Value, String> {
    let entry = open_ledger()?.find(id_prefix).ok_or_else(|| format!("no receipt starts with {id_prefix}"))?;
    let recomputed = ledger::hash(&entry["receipt"]);
    let mut out = json!({"id": ledger::id(&entry), "hash_recomputed": recomputed, "hash_matches": entry["hash"] == recomputed.as_str()});
    if let Some(signature) = entry["anchor"]["signature"].as_str() {
        out["solana"] = memo_on_chain(entry["anchor"]["cluster"].as_str().unwrap_or("devnet"), signature, &anchor::memo_text(&recomputed))?;
    }
    // Each follow-up: listed in its day's digest, the digest intact, the digest's memo on chain.
    let ledger = open_ledger()?;
    let mut followups = Vec::new();
    for f in entry["followups"].as_array().into_iter().flatten() {
        let mut row = json!({"after_s": f["after_s"], "change_pct": f["change_pct"]});
        match ledger::followup_in_digest(&ledger, ledger::id(&entry), f) {
            Some((day, listed, intact)) => {
                row["digest"] = json!(day);
                row["listed_in_digest"] = json!(listed);
                row["digest_intact"] = json!(intact);
                if let Some(file) = ledger.digest(&day).filter(|f| f["anchor"]["signature"].is_string()) {
                    row["digest_on_chain"] = memo_on_chain(
                        file["anchor"]["cluster"].as_str().unwrap_or("devnet"),
                        file["anchor"]["signature"].as_str().unwrap_or(""),
                        &ledger::digest_memo(&file),
                    )?;
                }
            }
            None => row["digest"] = json!("not yet: written after the day closes"),
        }
        followups.push(row);
    }
    out["followups"] = json!(followups);
    Ok(out)
}

/// The newest receipts in full, for the rows of the ledger page.
fn newest(ledger: &Ledger, all: &[ledger::Summary]) -> Vec<Value> {
    all.iter().filter(|s| s.listed).take(site::SHOWN).filter_map(|s| ledger.find(&s.id)).collect()
}

fn write_site(ledger: &Ledger, dir: &Path) -> Result<usize, String> {
    let all = ledger.summaries();
    let (cluster, _) = anchor::cluster();
    let write = |path: std::path::PathBuf, html: String| fs::write(&path, html).map_err(|e| format!("{}: {e}", path.display()));
    fs::create_dir_all(dir.join("r")).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Pages of receipts that left the ledger go too.
    for page in fs::read_dir(dir.join("r")).into_iter().flatten().flatten() {
        let stem = page.path().file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if !all.iter().any(|s| s.id == stem) {
            let _ = fs::remove_file(page.path());
        }
    }
    write(dir.join("index.html"), site::index(&all, &newest(ledger, &all), false, None, time::now()))?;
    write(dir.join("404.html"), site::not_found())?;
    fs::create_dir_all(dir.join("d")).map_err(|e| format!("{}: {e}", dir.display()))?;
    for day in ledger.digest_days() {
        if let Some(file) = ledger.digest(&day) {
            write(dir.join("d").join(format!("{day}.json")), serde_json::to_string_pretty(&file).map_err(|e| e.to_string())? + "\n")?;
        }
    }
    for (name, _, bytes) in site::ASSETS {
        fs::write(dir.join(name), bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    for summary in &all {
        let Some(entry) = ledger.find(&summary.id) else { continue };
        let track = ledger::track(&all, &summary.author);
        write(dir.join("r").join(format!("{}.html", summary.id)), site::receipt_page(&entry, &cluster, Some(&track)))?;
        let raw = serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?;
        write(dir.join("r").join(format!("{}.json", summary.id)), raw + "\n")?;
    }
    Ok(all.len() + 2)
}

/// The agent loop. Each round: new posts from the channels and from `inbox/`, follow-ups that are
/// due, fingerprints not yet on Solana, then the pages. A failure on one post is logged and the
/// round goes on.
fn agent(args: &[&str]) -> Result<Value, String> {
    let flag = |name: &str| args.iter().position(|a| *a == name).and_then(|i| args.get(i + 1)).copied();
    let channels: Vec<&str> = flag("--channels").map(|c| c.split(',').filter(|c| !c.is_empty()).collect()).unwrap_or_default();
    let interval: u64 = flag("--interval").and_then(|s| s.parse().ok()).unwrap_or(300);
    let max_new: usize = flag("--max-new").and_then(|s| s.parse().ok()).unwrap_or(5);
    let once = args.contains(&"--once");
    let ledger = open_ledger()?;
    let mut client = Client::from_env()?;
    loop {
        let mut posts: Vec<Post> = Vec::new();
        for name in &channels {
            match feed::channel(name) {
                // Only posts fresh enough for the figures read now to speak for the post's minute.
                Ok(found) => posts.extend(found.into_iter().filter(|p| time::now() - p.posted_ts <= struk::check::FRESH_S)),
                Err(e) => log(&format!("feed {name} failed: {e}")),
            }
        }
        let seen: std::collections::HashSet<String> = ledger.summaries().into_iter().map(|s| s.url).collect();
        posts.retain(|p| feed::looks_like_pitch(&p.text) && !seen.contains(&p.url));
        posts.sort_by_key(|p| std::cmp::Reverse(p.posted_ts));
        posts.truncate(max_new.min(struk::limits::agent_room(&ledger, time::now())));
        let inbox = inbox_posts();
        for (post, file) in posts.into_iter().map(|p| (p, None)).chain(inbox.into_iter().map(|(p, f)| (p, Some(f)))) {
            match ledger::process(&mut client, &post).and_then(|entry| ledger.save(&entry).map(|()| entry)) {
                Ok(entry) => {
                    let verdicts: Vec<String> = entry["receipt"]["findings"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|f| format!("{}={}", f["kind"].as_str().unwrap_or(""), f["verdict"].as_str().unwrap_or("")))
                        .collect();
                    log(&format!("receipt {} {} {}", ledger::id(&entry), post.url, verdicts.join(" ")));
                }
                Err(e) => log(&format!("skipped {}: {e}", post.url)),
            }
            if let Some(file) = file {
                let _ = fs::create_dir_all("inbox/done").and_then(|()| fs::rename(&file, Path::new("inbox/done").join(file.file_name().unwrap_or_default())));
            }
        }
        follow_due(&ledger, &mut client);
        if let Err(e) = anchor_pending(&ledger) {
            log(&format!("fingerprints not written: {e}"));
        }
        if let Err(e) = digest_and_anchor(&ledger) {
            log(&format!("digests not written: {e}"));
        }
        if let Some(dir) = flag("--site") {
            if let Err(e) = write_site(&ledger, Path::new(dir)) {
                log(&format!("pages not written: {e}"));
            }
        }
        if once {
            return Ok(Value::Null);
        }
        thread::sleep(Duration::from_secs(interval));
    }
}

/// Posts dropped into `inbox/` as JSON files, with the file each came from.
fn inbox_posts() -> Vec<(Post, std::path::PathBuf)> {
    fs::read_dir("inbox")
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((load_post(p.to_str()?).map_err(|e| log(&format!("inbox: {e}"))).ok()?, p)))
        .collect()
}

fn form_field(body: &str, name: &str) -> String {
    let raw = body.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')).unwrap_or("");
    let bytes = raw.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() && raw.is_char_boundary(i + 1) && raw.is_char_boundary(i + 3) => {
                match u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).trim().replace("\r\n", "\n")
}

type Reply = tiny_http::Response<std::io::Cursor<Vec<u8>>>;

fn reply(body: impl Into<Vec<u8>>, status: u16, content_type: &str) -> Reply {
    let header = tiny_http::Header::from_bytes("content-type", content_type).expect("ascii header");
    tiny_http::Response::from_data(body).with_status_code(status).with_header(header)
}

fn html(body: String, status: u16) -> Reply {
    reply(body, status, "text/html; charset=utf-8")
}

/// Serves the ledger and the paste form. With `STRUK_ORIGIN_KEY` set, only requests that carry it
/// in `x-struk-origin` are answered (the proxy in front adds it), and the caller's address is taken
/// from `x-struk-client`.
/// The ledger as the server shows it, rebuilt at most every `FRESH_FOR` (a check that files a new
/// receipt drops it at once). Page views then read one receipt file, not the whole ledger.
struct View {
    built: std::time::Instant,
    summaries: Arc<Vec<ledger::Summary>>,
    index: Arc<String>,
}

const FRESH_FOR: Duration = Duration::from_secs(30);

fn view(cache: &Mutex<Option<View>>, ledger: &Ledger) -> (Arc<Vec<ledger::Summary>>, Arc<String>) {
    let mut slot = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(v) = slot.as_ref().filter(|v| v.built.elapsed() < FRESH_FOR) {
        return (v.summaries.clone(), v.index.clone());
    }
    let summaries = Arc::new(ledger.summaries());
    let index = Arc::new(site::index(&summaries, &newest(ledger, &summaries), true, None, time::now()));
    *slot = Some(View { built: std::time::Instant::now(), summaries: summaries.clone(), index: index.clone() });
    (summaries, index)
}

fn serve(addr: &str) -> Result<Value, String> {
    let server = Arc::new(tiny_http::Server::http(addr).map_err(|e| format!("{addr}: {e}"))?);
    let limits = Arc::new(Mutex::new(Limits::from_env()));
    let cache: Arc<Mutex<Option<View>>> = Arc::new(Mutex::new(None));
    let origin_key = env::var("STRUK_ORIGIN_KEY").ok().filter(|k| !k.is_empty());
    open_ledger()?;
    log(&format!("serving http://{addr}"));
    // A check takes seconds; the other workers keep answering page views meanwhile.
    let workers: Vec<_> = (0..6)
        .map(|_| {
            let (server, limits, origin_key, cache) = (server.clone(), limits.clone(), origin_key.clone(), cache.clone());
            thread::spawn(move || {
                while let Ok(mut request) = server.recv() {
                    let response = respond(&mut request, &limits, origin_key.as_deref(), &cache);
                    let _ = request.respond(response);
                }
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
    Ok(Value::Null)
}

fn respond(request: &mut tiny_http::Request, limits: &Mutex<Limits>, origin_key: Option<&str>, cache: &Mutex<Option<View>>) -> Reply {
    let header = |name: &'static str| request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_string());
    if origin_key.is_some_and(|key| header("x-struk-origin").as_deref() != Some(key)) {
        return reply("not here", 403, "text/plain");
    }
    let caller = header("x-struk-client")
        .filter(|c| !c.is_empty())
        .or_else(|| request.remote_addr().map(|a| a.ip().to_string()))
        .unwrap_or_default();
    let Ok(ledger) = open_ledger() else { return reply("ledger unavailable", 500, "text/plain") };
    let (cluster, _) = anchor::cluster();
    let path = request.url().split('?').next().unwrap_or("/").to_string();
    let index = |alert: Option<&str>, status: u16| {
        let (summaries, _) = view(cache, &ledger);
        html(site::index(&summaries, &newest(&ledger, &summaries), true, alert, time::now()), status)
    };
    match (request.method(), path.as_str()) {
        (tiny_http::Method::Get | tiny_http::Method::Head, "/") => html(view(cache, &ledger).1.to_string(), 200),
        (tiny_http::Method::Get | tiny_http::Method::Head, p) if p.starts_with("/d/") && p.ends_with(".json") => {
            match ledger.digest(p.trim_start_matches("/d/").trim_end_matches(".json")) {
                Some(file) => reply(serde_json::to_string_pretty(&file).unwrap_or_default() + "\n", 200, "application/json"),
                None => html(site::not_found(), 404),
            }
        }
        // Receipts are addressed by their full 12-character id only: no prefix lookups from outside.
        (tiny_http::Method::Get | tiny_http::Method::Head, p) if p.starts_with("/r/") && p.ends_with(".json") => {
            match Some(p.trim_start_matches("/r/").trim_end_matches(".json")).filter(|id| id.len() == 12).and_then(|id| ledger.find(id)) {
                Some(entry) => reply(serde_json::to_string_pretty(&entry).unwrap_or_default() + "\n", 200, "application/json"),
                None => html(site::not_found(), 404),
            }
        }
        (tiny_http::Method::Get | tiny_http::Method::Head, p) if p.starts_with("/r/") => {
            match Some(p.trim_start_matches("/r/").trim_end_matches(".html")).filter(|id| id.len() == 12).and_then(|id| ledger.find(id)) {
                Some(entry) => {
                    let (summaries, _) = view(cache, &ledger);
                    let author = entry["receipt"]["post"]["author"].as_str().unwrap_or("");
                    let track = ledger::track(&summaries, author);
                    html(site::receipt_page(&entry, &cluster, Some(&track)), 200)
                }
                None => html(site::not_found(), 404),
            }
        }
        (tiny_http::Method::Get | tiny_http::Method::Head, p) => match site::ASSETS.iter().find(|a| a.0 == p.trim_start_matches('/')) {
            Some((_, content_type, bytes)) => reply(*bytes, 200, content_type),
            None => html(site::not_found(), 404),
        },
        (tiny_http::Method::Post, "/check") => {
            let mut body = String::new();
            let _ = request.as_reader().take(64 * 1024).read_to_string(&mut body);
            let posted = form_field(&body, "posted");
            let text = form_field(&body, "text");
            // The page has one box: a t.me link alone in it counts as the link.
            let url = Some(form_field(&body, "url")).filter(|u| !u.is_empty()).unwrap_or_else(|| {
                Some(text.trim()).filter(|t| feed::message_link(t).is_some()).unwrap_or_default().to_string()
            });
            let bare_link = !text.trim().contains(char::is_whitespace) && (text.trim().starts_with("https://") || text.trim().starts_with("http://"));
            // Typed text is the visitor's word only: no account is taken from the form, and the
            // receipt is marked as pasted. A t.me link is read from Telegram instead (below).
            let post = json!({
                "url": url,
                "author": "",
                "posted_ts": if posted.is_empty() { Some(time::now()) } else { time::parse(&posted) },
                "text": text,
                "source": "pasted",
            });
            // The fragment marks an arrival from a check: the slip feeds out once (`:target` in the page's CSS).
            let to_receipt = |entry: &Value| {
                let to = tiny_http::Header::from_bytes("location", format!("/r/{}.html#fresh", ledger::id(entry))).expect("ascii header");
                html(String::new(), 303).with_header(to)
            };
            let link = feed::message_link(&url);
            // A post already in the ledger is not checked twice, however its link was typed.
            if let Some(entry) = link.as_ref().and_then(|(channel, id)| ledger.find_post(&feed::canonical(channel, *id))) {
                return to_receipt(&entry);
            }
            // Limits come before any outbound request.
            let allowed = limits
                .lock()
                .map_err(|_| "limits unavailable".to_string())
                .and_then(|mut l| l.take(&caller, time::now()))
                .and_then(|()| struk::limits::visitor_room(&ledger, time::now()));
            if let Err(why) = allowed {
                return index(Some(&why), 429);
            }
            let post = match link {
                Some((channel, id)) => match feed::message(&channel, id) {
                    Ok(post) => {
                        if let Some(entry) = ledger.find_post(&post.url) {
                            return to_receipt(&entry);
                        }
                        // Read from Telegram, but sent in by a visitor: listed, outside the agent's budget.
                        Post { source: "telegram_link".to_string(), ..post }
                    }
                    Err(e) => return index(Some(&e), 422),
                },
                None => match post_from(&post) {
                    Ok(post) if post.text.chars().count() <= 6_000 => post,
                    Ok(_) => return index(Some("the text is longer than 6,000 characters"), 422),
                    Err(_) if post["posted_ts"].is_null() => return index(Some("the time is not in the form 2026-12-04 01:30"), 422),
                    Err(_) => return index(Some("paste a t.me link or the text of the post"), 422),
                },
            };
            if bare_link && post.source == "pasted" {
                return index(Some("only Telegram post links (https://t.me/channel/123) can be opened; for anything else paste the text of the post"), 422);
            }
            if !feed::looks_like_pitch(&post.text) {
                return index(Some("the text needs a Solana token address and a dollar figure"), 422);
            }
            let checked = Client::from_env().and_then(|mut client| ledger::process(&mut client, &post)).and_then(|entry| ledger.save(&entry).map(|()| entry));
            match checked {
                Ok(entry) => {
                    log(&format!("receipt {} from the form", ledger::id(&entry)));
                    *cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                    to_receipt(&entry)
                }
                Err(e) => index(Some(&e), 422),
            }
        }
        _ => html(site::not_found(), 404),
    }
}
