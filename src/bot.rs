//! Telegram bot: forward or paste a pitch in a private chat and get the verdicts back, with a
//! button that opens the receipt (inside Telegram when the public address is set).

use std::{sync::Mutex, time::Duration};

use serde_json::{Value, json};

use crate::{
    cg, feed,
    ledger::{self, Ledger, Post},
    limits::Limits,
    site, time,
};

const HELP: &str = "Forward me a post that pitches a Solana token, or paste its text. I check each figure it states against Coingecko data for the minute it was posted and send back a receipt.";

/// The post in a Telegram message. A message forwarded from a public channel keeps that channel's
/// name, link and time; anything else counts as pasted at the time it was sent.
pub fn post_from_message(message: &Value) -> Option<Post> {
    let text = message["text"].as_str().or_else(|| message["caption"].as_str())?.trim().to_string();
    let origin = &message["forward_origin"];
    let posted_ts = origin["date"].as_i64().or_else(|| message["date"].as_i64())?;
    let channel = origin["chat"]["username"].as_str().filter(|_| origin["type"] == "channel");
    let (url, author, source) = match (channel, origin["message_id"].as_i64()) {
        (Some(name), Some(id)) => (format!("https://t.me/{name}/{id}"), format!("t.me/{name}"), "telegram_forward"),
        _ => (String::new(), String::new(), "pasted"),
    };
    Some(Post { url, author, posted_ts, text, source: source.to_string() })
}

/// The receipt as chat text.
pub fn reply_text(entry: &Value, track: Option<&ledger::Track>) -> String {
    let receipt = &entry["receipt"];
    let mut lines = vec![format!("{} {}", site::symbol(receipt), receipt["token"]["name"].as_str().unwrap_or(""))];
    for finding in receipt["findings"].as_array().into_iter().flatten() {
        lines.push(format!(
            "{}: {}. Verdict: {}",
            site::kind_label(finding["kind"].as_str().unwrap_or("")),
            site::finding_text(finding, receipt["at_post"]["fdv_usd"].as_f64()),
            if ledger::correction(entry, finding["kind"].as_str().unwrap_or("")).is_some() { "withdrawn" } else { site::verdict_label(finding) }
        ));
    }
    if lines.len() == 1 {
        lines.push("No checkable figure in the post.".to_string());
    }
    if let Some(fdv) = receipt["same_symbol"]["largest"][0]["fdv_usd"].as_f64() {
        if fdv > 2.0 * receipt["at_post"]["fdv_usd"].as_f64().unwrap_or(f64::MAX) {
            lines.push(format!("Another {} trades at {}.", site::symbol(receipt), site::money(fdv)));
        }
    }
    if let (Some(t), Some(m)) = (track.filter(|t| t.calls > 1 && ledger::listed(entry)), track.and_then(|t| t.median)) {
        let who = receipt["post"]["author"].as_str().unwrap_or("This account");
        lines.push(format!(
            "{who}: {} pitches on the ledger; after {} the median token is {} ({} of {} followed down 90% or more).",
            t.calls,
            if t.after_s == 86_400 { "24 h" } else { "1 h" },
            site::pct_text(m),
            t.down90,
            t.followed
        ));
    }
    lines.push(format!("Receipt {}", ledger::id(entry)));
    lines.join("\n")
}

/// One call to the Bot API. Errors name the method only: the URL carries the token.
fn call(token: &str, method: &str, body: &Value) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(70))).build().into();
    let mut response = agent.post(format!("https://api.telegram.org/bot{token}/{method}")).send_json(body).map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("telegram {method}: status {code}"),
        _ => format!("telegram {method}: request failed"),
    })?;
    response.body_mut().read_json().map_err(|_| format!("telegram {method}: unreadable answer"))
}

fn answer(ledger: &Ledger, client: &mut cg::Client, limits: &Mutex<Limits>, message: &Value) -> (String, Option<String>) {
    let chat = message["chat"]["id"].as_i64().unwrap_or(0);
    let Some(post) = post_from_message(message) else { return (HELP.to_string(), None) };
    if post.text.starts_with('/') || !feed::looks_like_pitch(&post.text) {
        return (HELP.to_string(), None);
    }
    let track = |entry: &Value| ledger::track(&ledger.summaries(), entry["receipt"]["post"]["author"].as_str().unwrap_or(""));
    if let Some(entry) = ledger.find_post(&post.url) {
        return (reply_text(&entry, Some(&track(&entry))), Some(ledger::id(&entry).to_string()));
    }
    if let Err(why) = limits.lock().map_err(|_| "limits unavailable".to_string()).and_then(|mut l| l.take(&format!("tg:{chat}"), time::now())) {
        return (format!("Not checked: {why}."), None);
    }
    if let Err(why) = crate::limits::day_has_room(ledger, time::now()) {
        return (format!("Not checked: {why}."), None);
    }
    match ledger::process(client, &post).and_then(|entry| ledger.save(&entry).map(|()| entry)) {
        Ok(entry) => (reply_text(&entry, Some(&track(&entry))), Some(ledger::id(&entry).to_string())),
        Err(why) => (format!("Could not check this pitch: {why}."), None),
    }
}

/// Serves private chats until the process is stopped. `STRUK_TELEGRAM_TOKEN` is the bot's token,
/// `STRUK_PUBLIC_URL` the https address of the web app for the receipt button.
pub fn run(ledger: &Ledger, client: &mut cg::Client) -> Result<(), String> {
    let token = std::env::var("STRUK_TELEGRAM_TOKEN").map_err(|_| "STRUK_TELEGRAM_TOKEN is not set".to_string())?;
    let public = std::env::var("STRUK_PUBLIC_URL").ok().map(|u| u.trim_end_matches('/').to_string()).filter(|u| u.starts_with("https://"));
    let limits = Mutex::new(Limits::from_env());
    let mut offset = 0;
    loop {
        let updates = match call(&token, "getUpdates", &json!({"offset": offset, "timeout": 50, "allowed_updates": ["message"]})) {
            Ok(updates) => updates,
            Err(e) => {
                println!("{} {e}", time::fmt_utc(time::now()));
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
        };
        for update in updates["result"].as_array().into_iter().flatten() {
            offset = offset.max(update["update_id"].as_i64().unwrap_or(0) + 1);
            let message = &update["message"];
            let Some(chat) = message["chat"]["id"].as_i64().filter(|_| message["chat"]["type"] == "private") else { continue };
            let _ = call(&token, "sendChatAction", &json!({"chat_id": chat, "action": "typing"}));
            let (text, receipt) = answer(ledger, client, &limits, message);
            let mut reply = json!({"chat_id": chat, "text": text, "link_preview_options": {"is_disabled": true}});
            if let (Some(id), Some(base)) = (&receipt, &public) {
                reply["reply_markup"] = json!({"inline_keyboard": [[{"text": "Open receipt", "web_app": {"url": format!("{base}/r/{id}.html")}}]]});
            }
            match call(&token, "sendMessage", &reply) {
                Ok(_) => println!("{} bot answered{}", time::fmt_utc(time::now()), receipt.map(|id| format!(" with receipt {id}")).unwrap_or_default()),
                Err(e) => println!("{} {e}", time::fmt_utc(time::now())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forward_from_a_channel_keeps_its_source_and_time() {
        // Shaped like the Bot API's Message; names and text are made up.
        let forwarded = json!({
            "date": 1_796_400_000,
            "chat": {"id": 7, "type": "private"},
            "text": "Test Coin $TEST MC: $15.8k CA: So11111111111111111111111111111111111111112",
            "forward_origin": {"type": "channel", "date": 1_796_273_880, "message_id": 41, "chat": {"username": "examplecalls"}},
        });
        let post = post_from_message(&forwarded).unwrap();
        assert_eq!((post.url.as_str(), post.author.as_str(), post.posted_ts), ("https://t.me/examplecalls/41", "t.me/examplecalls", 1_796_273_880));
        assert_eq!(post.source, "telegram_forward");
        // Pasted text, or a forward from a person: no source, the time it was sent.
        let pasted = json!({"date": 1_796_400_000, "caption": " pasted pitch ", "forward_origin": {"type": "user", "date": 1_796_300_000}});
        let post = post_from_message(&pasted).unwrap();
        assert_eq!((post.url.as_str(), post.posted_ts, post.text.as_str(), post.source.as_str()), ("", 1_796_300_000, "pasted pitch", "pasted"));
        assert_eq!(post_from_message(&json!({"date": 1, "sticker": {}})), None);
    }
}
