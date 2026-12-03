use std::{env, fs, io::Read, path::Path, process::ExitCode, thread, time::Duration};

use serde_json::{Value, json};
use struk::{
    anchor::{self, Keypair},
    cg::{Client, gather},
    check::check_market_cap,
    feed,
    ledger::{self, Ledger, Post},
    read, site, time,
};

const USAGE: &str = "usage:
  struk run --channels <a,b> [--once] [--interval 300] [--max-new 5] [--site <dir>]
                                        the agent: read new posts from public Telegram channels and inbox/,
                                        check them, follow up on old receipts, write fingerprints to Solana
  struk post <post.json>                check one post ({url, author, posted_at, text}) and add it to the ledger
  struk serve [addr]                    the ledger as a web page with a paste form (default 127.0.0.1:8795)
  struk site <dir>                      write the ledger pages as static files
  struk follow                          record the follow-ups that are due
  struk anchor                          write the fingerprints not yet on Solana
  struk verify <receipt id>             recompute a receipt's fingerprint and find it on Solana
  struk keygen                          create the keypair that pays for fingerprints
  struk read <post.json>                only read the claims out of a post
  struk check <mint> <posted_unix_ts> <claimed_cap_usd>   check one market-cap claim live
  struk check-cap <recorded.json> <claimed_cap_usd>       the same against recorded responses (fixtures/)

environment: COINGECKO_API_KEY, ANTHROPIC_API_KEY, STRUK_LEDGER (default ./ledger), STRUK_MODEL,
             STRUK_CLUSTER (devnet), SOLANA_RPC_URL, STRUK_KEYPAIR (~/.config/struk/anchor.json)";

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
            let entry = ledger::process(&mut Client::from_env()?, &load_post(path)?)?;
            open_ledger()?.save(&entry)?;
            Ok(entry)
        }
        ["serve"] => serve("127.0.0.1:8795"),
        ["serve", addr] => serve(addr),
        ["site", dir] => {
            let n = write_site(&open_ledger()?, Path::new(dir))?;
            Ok(json!({"pages": n}))
        }
        ["follow"] => Ok(json!({"followups": follow_due(&open_ledger()?, &mut Client::from_env()?)})),
        ["anchor"] => Ok(json!({"anchored": anchor_pending(&open_ledger()?)?})),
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
    for mut entry in ledger.entries() {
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

/// Writes the fingerprint of every entry that has none on Solana yet, then confirms each landed.
fn anchor_pending(ledger: &Ledger) -> Result<usize, String> {
    let pending: Vec<Value> = ledger.entries().into_iter().filter(|e| e["anchor"].is_null()).collect();
    if pending.is_empty() {
        return Ok(0);
    }
    let keypair = Keypair::load()?;
    let (cluster, url) = anchor::cluster();
    let mut sent = Vec::new();
    for mut entry in pending {
        let memo = anchor::memo_text(entry["hash"].as_str().unwrap_or(""));
        match anchor::send_memo(&url, &keypair, &memo) {
            Ok(signature) => {
                entry["anchor"] = json!({"cluster": cluster, "signature": signature, "memo": memo, "payer": keypair.address()});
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
            None => log(&format!("fingerprint {} sent but not confirmed, will retry", ledger::id(&entry))),
        }
    }
    Ok(anchored)
}

fn verify(id_prefix: &str) -> Result<Value, String> {
    let entry = open_ledger()?.find(id_prefix).ok_or_else(|| format!("no receipt starts with {id_prefix}"))?;
    let recomputed = ledger::hash(&entry["receipt"]);
    let mut out = json!({"id": ledger::id(&entry), "hash_recomputed": recomputed, "hash_matches": entry["hash"] == recomputed.as_str()});
    if let Some(signature) = entry["anchor"]["signature"].as_str() {
        let cluster = entry["anchor"]["cluster"].as_str().unwrap_or("devnet");
        let url = env::var("SOLANA_RPC_URL").unwrap_or_else(|_| format!("https://api.{cluster}.solana.com"));
        let logs = anchor::transaction_logs(&url, signature)?;
        out["solana"] = json!({
            "cluster": cluster,
            "signature": signature,
            "slot": logs.as_ref().map(|l| l.0),
            "memo_holds_hash": logs.is_some_and(|(_, lines)| lines.iter().any(|l| l.contains(&anchor::memo_text(&recomputed)))),
        });
    }
    Ok(out)
}

fn write_site(ledger: &Ledger, dir: &Path) -> Result<usize, String> {
    let entries = ledger.entries();
    let (cluster, _) = anchor::cluster();
    let write = |path: std::path::PathBuf, html: String| fs::write(&path, html).map_err(|e| format!("{}: {e}", path.display()));
    fs::create_dir_all(dir.join("r")).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Pages of receipts that left the ledger go too.
    for page in fs::read_dir(dir.join("r")).into_iter().flatten().flatten() {
        let stem = page.path().file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if !entries.iter().any(|e| ledger::id(e) == stem) {
            let _ = fs::remove_file(page.path());
        }
    }
    write(dir.join("index.html"), site::index(&entries, false, None))?;
    write(dir.join("404.html"), site::not_found())?;
    for entry in &entries {
        write(dir.join("r").join(format!("{}.html", ledger::id(entry))), site::receipt_page(entry, &cluster))?;
    }
    Ok(entries.len() + 2)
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
        posts.retain(|p| feed::looks_like_pitch(&p.text) && !ledger.has_post(&p.url));
        posts.sort_by_key(|p| std::cmp::Reverse(p.posted_ts));
        posts.truncate(max_new);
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

fn serve(addr: &str) -> Result<Value, String> {
    let server = tiny_http::Server::http(addr).map_err(|e| format!("{addr}: {e}"))?;
    let ledger = open_ledger()?;
    let (cluster, _) = anchor::cluster();
    log(&format!("serving http://{addr}"));
    let html = |body: String, status: u16| {
        let header = tiny_http::Header::from_bytes("content-type", "text/html; charset=utf-8").expect("static header");
        tiny_http::Response::from_string(body).with_status_code(status).with_header(header)
    };
    for mut request in server.incoming_requests() {
        let path = request.url().split('?').next().unwrap_or("/").to_string();
        let response = match (request.method(), path.as_str()) {
            (tiny_http::Method::Get, "/") => html(site::index(&ledger.entries(), true, None), 200),
            (tiny_http::Method::Get, p) if p.starts_with("/r/") => {
                match ledger.find(p.trim_start_matches("/r/").trim_end_matches(".html")) {
                    Some(entry) => html(site::receipt_page(&entry, &cluster), 200),
                    None => html(site::index(&ledger.entries(), true, Some("no such receipt")), 404),
                }
            }
            (tiny_http::Method::Post, "/check") => {
                let mut body = String::new();
                let _ = request.as_reader().take(64 * 1024).read_to_string(&mut body);
                let posted = form_field(&body, "posted");
                let post = json!({
                    "url": form_field(&body, "url"),
                    "author": form_field(&body, "author").trim_start_matches('@'),
                    "posted_ts": if posted.is_empty() { Some(time::now()) } else { time::parse(&posted) },
                    "text": form_field(&body, "text"),
                });
                let checked = post_from(&post)
                    .map_err(|e| if post["posted_ts"].is_null() { "the time is not in the form 2026-12-04 01:30".to_string() } else { e })
                    .and_then(|post| ledger::process(&mut Client::from_env()?, &post))
                    .and_then(|entry| ledger.save(&entry).map(|()| entry));
                match checked {
                    Ok(entry) => {
                        log(&format!("receipt {} from the form", ledger::id(&entry)));
                        let to = tiny_http::Header::from_bytes("location", format!("/r/{}.html", ledger::id(&entry))).expect("ascii header");
                        html(String::new(), 303).with_header(to)
                    }
                    Err(e) => html(site::index(&ledger.entries(), true, Some(&e)), 422),
                }
            }
            _ => html(site::index(&ledger.entries(), true, Some("no such page")), 404),
        };
        let _ = request.respond(response);
    }
    Ok(Value::Null)
}
