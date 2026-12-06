//! Where posts come from without anyone pasting them: the public web preview of a Telegram
//! channel (`https://t.me/s/<channel>`), which needs no account.

use crate::{cg, ledger::Post, time};

pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(end) = rest.find(';').filter(|e| *e <= 9) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// HTML of a message body to plain text: `<br>` becomes a line break, other tags go.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else { break };
        if rest[open + 1..].starts_with("br") {
            out.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    if !rest.contains('<') {
        out.push_str(rest);
    }
    unescape(&out).trim().to_string()
}

/// The inner HTML of the `<div>` that starts at `html[at..]`, nested divs included.
fn div_body(html: &str, at: usize) -> Option<&str> {
    let start = at + html[at..].find('>')? + 1;
    let (mut depth, mut pos) = (1, start);
    while depth > 0 {
        let close = pos + html[pos..].find("</div")?;
        match html[pos..close].find("<div") {
            Some(open) => {
                depth += 1;
                pos += open + 4;
            }
            None => {
                depth -= 1;
                pos = close + 5;
            }
        }
    }
    Some(&html[start..pos - 5])
}

/// The posts on a channel's preview page, oldest first. A message marked "edited" is left out:
/// its text is no longer what stood there at its timestamp (some bots rewrite a message as the
/// price moves).
pub fn parse_channel(html: &str) -> Vec<Post> {
    parse_messages(html).into_iter().filter(|(_, edited)| !edited).map(|(post, _)| post).collect()
}

/// Every text message on the page, each with whether it is marked edited.
fn parse_messages(html: &str) -> Vec<(Post, bool)> {
    let mut posts = Vec::new();
    for block in html.split("data-post=\"").skip(1) {
        let Some(id) = block.split('"').next() else { continue };
        let edited = block.contains("tgme_widget_message_meta\">edited");
        // The message's own text: a reply quotes its parent first, in `js-message_reply_text`.
        let text = block.find("<div class=\"tgme_widget_message_text js-message_text\"").and_then(|at| div_body(block, at)).map(plain);
        let posted = block.rfind("<time datetime=\"").and_then(|at| time::parse(block[at + 16..].split('"').next()?));
        if let (Some(text), Some(posted_ts), Some((channel, _))) = (text, posted, id.split_once('/')) {
            let post = Post { url: format!("https://t.me/{id}"), author: format!("t.me/{channel}"), posted_ts, text, source: "telegram".to_string() };
            posts.push((post, edited));
        }
    }
    posts
}

fn page(url: &str) -> Result<String, String> {
    let mut response = cg::agent().get(url).header("user-agent", "Mozilla/5.0 (struk)").call().map_err(|e| format!("{url}: {e}"))?;
    response.body_mut().read_to_string().map_err(|e| format!("{url}: {e}"))
}

pub fn channel(name: &str) -> Result<Vec<Post>, String> {
    Ok(parse_channel(&page(&format!("https://t.me/s/{name}"))?))
}

/// The channel name and message number in a `t.me` link.
pub fn message_link(url: &str) -> Option<(String, u64)> {
    let path = url.trim().strip_prefix("https://t.me/")?.trim_start_matches("s/");
    let (channel, id) = path.split('?').next()?.trim_end_matches('/').split_once('/')?;
    let plain = !channel.is_empty() && channel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    plain.then(|| id.parse().ok().map(|id| (channel.to_string(), id)))?
}

/// The one spelling of a message link that the ledger keeps.
pub fn canonical(channel: &str, id: u64) -> String {
    format!("https://t.me/{channel}/{id}")
}

/// One message of a public channel, read from Telegram's own page rather than taken on trust.
pub fn message(channel: &str, id: u64) -> Result<Post, String> {
    let html = page(&format!("https://t.me/s/{channel}?before={}", id + 1))?;
    let wanted = format!("https://t.me/{channel}/{id}");
    match parse_messages(&html).into_iter().find(|(post, _)| post.url.eq_ignore_ascii_case(&wanted)) {
        Some((_, true)) => Err("that message was edited after it was posted, so its text no longer belongs to its time".to_string()),
        Some((post, false)) => Ok(post),
        None => Err("Telegram shows no text message at that link (the channel must be public)".to_string()),
    }
}

/// A post worth a read: it carries something shaped like a Solana address and a figure.
pub fn looks_like_pitch(text: &str) -> bool {
    let address = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| (32..=44).contains(&w.len()) && w.bytes().any(|b| b.is_ascii_digit()) && w.bytes().any(|b| b.is_ascii_uppercase()));
    address && text.contains('$')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_page_gives_its_posts() {
        // Markup cut down from a t.me/s page; names and text are made up.
        let html = r#"<div class="tgme_widget_message_wrap"><div class="tgme_widget_message" data-post="examplecalls/41" data-view="x">
<div class="tgme_widget_message_text js-message_text" dir="auto"><b>Test Coin</b> &#036;TEST<br/><br/>CA: <code>So11111111111111111111111111111111111111112</code><br/>MC: $15.8k &amp; rising<div class="inner">x</div></div>
<a class="tgme_widget_message_date" href="https://t.me/examplecalls/41"><time datetime="2026-12-03T04:58:00+00:00" class="time">04:58</time></a></div></div>
<div class="tgme_widget_message_wrap"><div class="tgme_widget_message" data-post="examplecalls/42"><div class="media">photo only</div>
<time datetime="2026-12-03T05:00:00+00:00"></time></div></div>
<div class="tgme_widget_message_wrap"><div class="tgme_widget_message" data-post="examplecalls/43">
<div class="tgme_widget_message_text js-message_text" dir="auto">Test Coin $TEST MC: $82.5k CA: So11111111111111111111111111111111111111112</div>
<span class="tgme_widget_message_meta">edited &nbsp;<a class="tgme_widget_message_date" href="https://t.me/examplecalls/43"><time datetime="2026-12-03T05:01:00+00:00" class="time">05:01</time></a></span></div></div>"#;
        let posts = parse_channel(html);
        // 42 has no text, 43 was edited after it was posted.
        assert_eq!(posts.len(), 1);
        assert_eq!(parse_messages(html).iter().map(|(p, edited)| (p.url.as_str(), *edited)).collect::<Vec<_>>(), [("https://t.me/examplecalls/41", false), ("https://t.me/examplecalls/43", true)]);
        assert_eq!(message_link("https://t.me/examplecalls/41"), Some(("examplecalls".to_string(), 41)));
        assert_eq!(message_link("https://t.me/s/examplecalls/41?single"), Some(("examplecalls".to_string(), 41)));
        assert_eq!(message_link("https://t.me/examplecalls"), None);
        assert_eq!(message_link("https://example.com/t.me/x/1"), None);
        assert_eq!(posts[0].url, "https://t.me/examplecalls/41");
        assert_eq!(posts[0].author, "t.me/examplecalls");
        assert_eq!(posts[0].posted_ts, 1_796_273_880);
        assert_eq!(posts[0].text, "Test Coin $TEST\n\nCA: So11111111111111111111111111111111111111112\nMC: $15.8k & risingx");
        assert!(looks_like_pitch(&posts[0].text));
        assert!(!looks_like_pitch("gm, market is up $2 today"));
    }

    #[test]
    fn a_reply_is_read_by_its_own_text_not_the_quoted_one() {
        // A reply's block quotes its parent before its own text (shape of t.me/s/kolsignal, 2026-12-06):
        // the parent's figures are an earlier call, not what the reply states at its own time.
        let html = r#"<div class="tgme_widget_message_wrap"><div class="tgme_widget_message" data-post="examplecalls/50">
<a class="tgme_widget_message_reply" href="https://t.me/examplecalls/44"><div class="tgme_widget_message_author">Example Calls</div>
<div class="tgme_widget_message_text js-message_reply_text" dir="auto">Test Coin $TEST CA: So11111111111111111111111111111111111111112 MC: $13.1k</div></a>
<div class="tgme_widget_message_text js-message_text" dir="auto">#TEST 44.4x $13.1k to $583.2k</div>
<a class="tgme_widget_message_date" href="https://t.me/examplecalls/50"><time datetime="2026-12-06T08:15:00+00:00" class="time">08:15</time></a></div></div>"#;
        let posts = parse_channel(html);
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].text, "#TEST 44.4x $13.1k to $583.2k");
    }
}
