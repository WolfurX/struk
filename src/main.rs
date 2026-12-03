use std::{env, fs, process::ExitCode};

use serde_json::{Value, json};
use struk::{
    cg::{Client, gather},
    check::check_market_cap,
};

const USAGE: &str = "usage:
  struk check <mint> <posted_unix_ts> <claimed_cap_usd>   check a market-cap claim live (needs COINGECKO_API_KEY)
  struk check-cap <recorded.json> <claimed_cap_usd>       the same against recorded responses (the shape under fixtures/)";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(receipt) => {
            println!("{receipt}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &[&str]) -> Result<Value, String> {
    match args {
        ["check", mint, posted_ts, claimed] => {
            let posted_ts: i64 = posted_ts.parse().map_err(|_| format!("posted_unix_ts is not a number: {posted_ts}"))?;
            let mut client = Client::from_env()?;
            let doc = gather(&mut client, mint, posted_ts)?;
            let mut receipt = receipt(&doc, number(claimed)?)?;
            receipt["sources"] = client.calls.iter().map(|c| json!({"path": c.path, "fetched_ts": c.fetched_ts})).collect();
            Ok(receipt)
        }
        ["check-cap", path, claimed] => {
            let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            let doc: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            receipt(&doc, number(claimed)?)
        }
        _ => Err(USAGE.to_string()),
    }
}

fn number(s: &str) -> Result<f64, String> {
    s.parse().map_err(|_| format!("claimed_cap_usd is not a number: {s}"))
}

fn receipt(doc: &Value, claimed_usd: f64) -> Result<Value, String> {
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
