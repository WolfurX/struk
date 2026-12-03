use std::{env, fs, process::ExitCode};

use serde_json::{Value, json};
use struk::check::check_market_cap;

/// `struk check-cap <recorded.json> <claimed_usd>`: check a market-cap claim against a recorded
/// set of Coingecko responses (the shape under `fixtures/`).
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let [cmd, path, claimed] = args.as_slice() else {
        eprintln!("usage: struk check-cap <recorded.json> <claimed_usd>");
        return ExitCode::from(2);
    };
    if cmd != "check-cap" {
        eprintln!("unknown command {cmd}");
        return ExitCode::from(2);
    }
    let Ok(claimed) = claimed.parse::<f64>() else {
        eprintln!("claimed_usd is not a number: {claimed}");
        return ExitCode::from(2);
    };
    let doc: Value = match fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(1);
        }
    };
    let Some(posted_ts) = doc.pointer("/post/posted_ts").and_then(Value::as_i64) else {
        eprintln!("{path}: no post.posted_ts");
        return ExitCode::from(1);
    };
    let finding = check_market_cap(&doc["cg"]["token"], &doc["cg"]["ohlcv_minute"], posted_ts, claimed);
    println!(
        "{}",
        json!({
            "post": doc["post"]["url"],
            "claim": {"kind": "market_cap", "usd": finding.claimed_usd},
            "verdict": finding.verdict.as_str(),
            "observed_fdv_usd": finding.observed_usd.map(|(low, high)| json!({"low": low.round(), "high": high.round()})),
            "last_trade_age_s": finding.last_trade_age_s,
        })
    );
    ExitCode::SUCCESS
}
