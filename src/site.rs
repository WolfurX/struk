//! The ledger as HTML: one index page and one page per receipt. No script; the same pages are
//! served live by `struk serve` and written to disk by `struk site`.

use serde_json::Value;

use crate::{check::FRESH_S, ledger, time};

const CSS: &str = r#"
:root{--paper:#fff;--ink:#14171c;--muted:#565e6a;--line:#d5d9df;--link:#1d3fbb;--ok:#166c2f;--warn:#855600;--bad:#b42318;--soft:#e2a59f;--out:cubic-bezier(.23,1,.32,1);--mono:ui-monospace,"SF Mono","Cascadia Mono","Roboto Mono",Menlo,Consolas,monospace}
*{box-sizing:border-box}
html{-webkit-text-size-adjust:100%;text-size-adjust:100%;-webkit-tap-highlight-color:transparent}
body{margin:0;background:var(--paper);color:var(--ink);font:16px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:60rem;margin:0 auto;padding:1.5rem 1rem 3rem}
a{color:var(--link);text-underline-offset:2px}
a:focus-visible,button:focus-visible,input:focus-visible,textarea:focus-visible{outline:2px solid var(--link);outline-offset:2px}
h1{font:600 1.25rem/1.2 var(--mono);margin:0}
h1 a{color:inherit;text-decoration:none}
h2{font-size:1rem;font-weight:600;margin:2.5rem 0 .5rem}
p{margin:.25rem 0;max-width:65ch}
.hero{font:600 1.75rem/1.15 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;letter-spacing:-.01em;margin:1.5rem 0 .5rem;text-wrap:balance}
.lede{color:var(--muted);max-width:34rem}
.verdict{font:600 1.125rem/1.3 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;margin:0 0 1rem}
.num,.id,td,th{font-family:var(--mono);font-variant-numeric:tabular-nums;font-variant-ligatures:none;font-size:.875rem}
.muted{color:var(--muted)}
.matches,.off,.far_off,.unverifiable{white-space:nowrap}
.matches{color:var(--ok)}.off,.withdrawn{color:var(--warn)}.far_off{color:var(--bad)}.unverifiable{color:var(--muted)}
.up{color:var(--ok)}.down{color:var(--bad)}
.rows{list-style:none;margin:0;padding:0;border-top:1px solid var(--line)}
.rows>li{display:grid;gap:.25rem 1.5rem;padding:.75rem 0;border-bottom:1px solid var(--line)}
.rows>li>*{min-width:0}
.wrap{overflow-wrap:anywhere}
.claims{margin:0;padding:0;list-style:none}
.after{display:flex;flex-wrap:wrap;gap:0 1rem}
table{border-collapse:collapse;width:100%}
th,td{text-align:right;padding:.375rem 0 .375rem 1rem;border-bottom:1px solid var(--line);vertical-align:top}
th{font-weight:400;color:var(--muted)}
th:first-child,td:first-child{text-align:left;padding-left:0;overflow-wrap:anywhere}
.wide{display:none}
.nw{white-space:nowrap}
form{display:grid;gap:.75rem;max-width:40rem;margin-top:1.25rem}
form div{display:flex;flex-wrap:wrap;align-items:center;gap:.5rem 1rem}
label{display:grid;gap:.25rem;font-size:.875rem;min-width:0}
input,textarea{font:16px/1.4 var(--mono);font-variant-ligatures:none;color:var(--ink);background:var(--paper);border:1px solid #7b8492;border-radius:4px;padding:.5rem .625rem;width:100%}
textarea{min-height:6rem;resize:vertical}
button{font:600 1rem/1 system-ui,sans-serif;color:#fff;background:var(--ink);border:0;border-radius:4px;padding:.875rem 1.125rem;justify-self:start;touch-action:manipulation;cursor:pointer}
button:active{background:#3a414c}
button:disabled{background:var(--muted);cursor:default}
.alert{color:var(--bad)}
footer{margin-top:3rem;color:var(--muted);font-size:.875rem}
.top{display:grid;gap:1.5rem;align-items:start;grid-template-areas:"a" "m" "f"}
.top>*{min-width:0}
.top .a{grid-area:a}
.top .m{grid-area:m}
.top .f{grid-area:f}
.top form{margin-top:0}
.slip{max-width:30rem;margin:1.5rem 0 0;scroll-margin-top:6rem;font-family:var(--mono);font-size:.875rem;font-variant-numeric:tabular-nums;font-variant-ligatures:none}
.slip h2{font-size:.875rem;margin:1.25rem 0 .25rem;padding-top:1rem;border-top:1px dashed #7b8492}
.slip dl{margin:0;display:grid;grid-template-columns:9.5rem minmax(0,1fr);gap:.125rem .75rem}
.slip dt{color:var(--muted)}
.slip dd{margin:0;overflow-wrap:anywhere}
.slip ol,.slip ul{margin:0;padding:0;list-style:none}
.slip li{padding:.375rem 0;overflow-wrap:anywhere}
.slip li+li{border-top:1px solid var(--line)}
summary{cursor:pointer;padding:.75rem 0}
form summary{font-size:.875rem}
.slip details{margin-top:1.25rem;border-top:1px dashed #7b8492}
.slip .gap{margin:.5rem 0 .125rem}
.slip .ends{display:none}
.marked{max-width:30rem}
.marked .v{font-size:1.0625rem;font-weight:600;margin:.875rem 0 .25rem}
.post{position:relative;background:#f2f4f7;border-radius:4px;padding:1rem 1.125rem 1.125rem}
.post .by{font-size:.875rem;color:var(--muted);margin:0 0 .5rem;padding-right:4.75rem}
.grade{position:absolute;top:-1rem;right:.625rem;width:4.25rem;height:3.25rem;display:grid;place-items:center;font:400 1.625rem/1 Kalam,"Comic Sans MS",cursive;color:var(--bad);transform:rotate(-7deg)}
.grade svg{position:absolute;inset:0;width:100%;height:100%;overflow:visible}
.grade path{fill:none;stroke:var(--bad);stroke-width:2;stroke-linecap:round;stroke-dasharray:1}
.post ul{list-style:none;margin:0;padding:0}
.post li{display:flex;flex-wrap:wrap;align-items:center;gap:.25rem 1rem;min-height:2.75rem;font:500 1.1875rem/1.4 var(--mono);font-variant-ligatures:none}
.q{position:relative;display:inline-block;overflow-wrap:anywhere}
.strike{position:absolute;left:-.3rem;top:0;width:calc(100% + .6rem);height:100%;overflow:visible;pointer-events:none}
.strike path,.tick path{fill:none;stroke:var(--bad);stroke-width:1.3;stroke-linecap:round;stroke-linejoin:round;stroke-dasharray:1}
.tick{width:1.25rem;height:1rem;flex:none;overflow:visible;vertical-align:-.125rem}
.tick path{stroke:var(--ok);stroke-width:2.6}
.pen{font:400 1.75rem/1 Kalam,"Comic Sans MS",cursive;color:var(--bad);transform:rotate(-2deg);white-space:nowrap}
.gap{position:relative;height:1.75rem;margin:.5rem 0 .25rem;overflow:hidden}
.gap::before{content:"";position:absolute;left:0;right:0;top:50%;border-top:1px solid var(--line)}
.gap u{position:absolute;top:.5rem;bottom:.5rem;left:var(--l);width:max(var(--w),.375rem);background:var(--ink)}
.gap i{position:absolute;inset:0;transform:translateX(var(--x))}
.gap i::after{content:"";position:absolute;left:-1.5px;top:0;bottom:0;width:3px;background:currentColor}
.ends{display:flex;justify-content:space-between;gap:1rem;font-family:var(--mono);font-size:.875rem;font-variant-numeric:tabular-nums}
.ends span:last-child{text-align:right}
.bars{position:relative;display:flex}
.bars i{flex:1 1 0;min-width:0;position:relative}
.bars i::after{content:"";position:absolute;left:0;right:var(--g,1px);top:var(--top);height:var(--h);background:var(--soft)}
.bars i.d::after{background:var(--bad)}
.bars i.u::after{background:var(--ok)}
.chart{height:10rem;margin:.75rem 0 .5rem;padding-left:3.25rem}
.chart b{position:absolute;left:0;right:0;border-top:1px solid var(--line);font:400 .75rem/1 var(--mono);color:var(--muted)}
.chart b span{position:absolute;left:0;top:-.4rem;background:var(--paper);padding-right:.375rem}
.lines{position:relative;height:15rem;padding-right:0}
.lines svg{display:block;width:100%;height:100%;overflow:visible}
.lines polyline{fill:none;stroke:var(--soft);stroke-width:1.5;stroke-linejoin:round;vector-effect:non-scaling-stroke}
.lines .d{stroke:var(--bad);opacity:.5}
.lines .u{stroke:var(--ok)}
.lines .m{stroke:var(--ink);stroke-width:3}
.lines em{position:absolute;right:0;transform:translateY(-135%);font:600 .875rem/1 var(--mono);font-style:normal;background:var(--paper);padding:.125rem 0 .125rem .25rem}
.ticks{display:flex;justify-content:space-between;max-width:none;padding-left:3.25rem;margin:.375rem 0 .5rem;font:400 .75rem/1 var(--mono);color:var(--muted)}
.key .ln::before{height:2px;vertical-align:middle}
.strip{display:inline-flex;width:9rem;height:1.5rem;vertical-align:middle}
.strip i{max-width:.5rem}
.key{display:flex;flex-wrap:wrap;gap:.25rem 1.25rem;font-size:.875rem;color:var(--muted);margin:0 0 .75rem}
.key span::before{content:"";display:inline-block;width:.625rem;height:.625rem;margin-right:.375rem;background:var(--c)}
@media (prefers-reduced-motion:no-preference){
 .slip:target .gap i{animation:part .3s var(--out) .15s backwards}
 .post .strike path,.post .tick path{animation:draw .25s var(--out) calc(.3s + var(--i)*.12s) backwards}
 .post .pen,.grade span{animation:ink .2s var(--out) calc(.45s + var(--i)*.12s) backwards}
 .grade path{animation:draw .3s var(--out) calc(.3s + var(--i)*.12s) backwards}
}
@keyframes part{from{transform:translateX(var(--from))}}
@keyframes draw{from{stroke-dashoffset:1}}
@keyframes ink{from{opacity:0}}
@media (min-width:60rem){
 .top{grid-template-columns:minmax(0,1fr) 24rem;grid-template-rows:auto 1fr;gap:1.5rem 3.5rem;grid-template-areas:"a m" "f m"}
 .marked{margin-top:2.25rem}
}
@media (min-width:48rem){
 .rows>li{grid-template-columns:13rem 8rem minmax(0,1fr) 12rem}
 .after{display:block}
 .wide{display:table-cell}
}
"#;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `$28.7K`, `$1.40M`, `$16.62`
pub fn money(v: f64) -> String {
    match v.abs() {
        a if a >= 1e9 => format!("${:.2}B", v / 1e9),
        a if a >= 1e6 => format!("${:.2}M", v / 1e6),
        a if a >= 1e3 => format!("${:.1}K", v / 1e3),
        a if a >= 1.0 || a == 0.0 => format!("${v:.0}"),
        _ => format!("${v:.2}"),
    }
}

/// A whole number with thousands separators: 961,133,191.
fn grouped(v: f64) -> String {
    let digits = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0.0 { format!("-{out}") } else { out }
}

fn span(s: i64) -> String {
    match s {
        s if s < 120 => format!("{s} s"),
        s if s < 3_600 => format!("{} min", s / 60),
        s if s < 172_800 => format!("{} h", s / 3_600),
        s => format!("{} d", s / 86_400),
    }
}

/// A span spelled out for a sentence: "1 hour", "24 hours", "7 days".
pub fn span_words(s: i64) -> String {
    let (n, unit) = match s {
        s if s < 3_600 => (s / 60, "minute"),
        s if s < 172_800 => (s / 3_600, "hour"),
        s => (s / 86_400, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "market_cap" => "market cap",
        "liquidity" => "liquidity",
        "volume_24h" => "24 h volume",
        "holders" => "holders",
        "top10_pct" => "top 10 holders' share",
        "mint_revoked" => "mint revoked",
        "freeze_revoked" => "freeze revoked",
        _ => "claim",
    }
}

fn figure(kind: &str, v: f64) -> String {
    match kind {
        "holders" => grouped(v),
        "top10_pct" => format!("{v:.1}%"),
        "mint_revoked" | "freeze_revoked" if v > 0.0 => "yes".to_string(),
        "mint_revoked" => "no, more tokens can still be minted".to_string(),
        "freeze_revoked" => "no, wallets can still be frozen".to_string(),
        _ => money(v),
    }
}

pub fn verdict_label(finding: &Value) -> &'static str {
    let flag = finding["kind"].as_str().is_some_and(|k| k.ends_with("_revoked"));
    match (finding["verdict"].as_str().unwrap_or(""), flag) {
        ("matches", _) => "matches",
        ("off", _) => "off",
        ("far_off", true) => "does not match",
        ("far_off", false) => "far off",
        _ => "not checkable",
    }
}

/// "said $28.7K, data shows $28.0K to $28.7K in the 5 min before the post". `at_post` is the value at the post's minute,
/// shown when the window swung so widely that the range alone settles little.
pub fn finding_text(f: &Value, at_post: Option<f64>) -> String {
    let kind = f["kind"].as_str().unwrap_or("");
    let said = if kind.ends_with("_revoked") { String::new() } else { format!("said {}, ", figure(kind, f["claimed"].as_f64().unwrap_or(0.0))) };
    let lag = f["lag_s"].as_i64();
    let saw = match (f["observed"]["low"].as_f64(), f["observed"]["high"].as_f64()) {
        (Some(low), Some(high)) if figure(kind, low) == figure(kind, high) => format!("data shows {}", figure(kind, low)),
        (Some(low), Some(high)) => format!("data shows {} to {}", figure(kind, low), figure(kind, high)),
        _ => "no data to compare with".to_string(),
    };
    let when = match (f["basis"].as_str(), lag, f["observed"].is_null()) {
        (_, _, true) => String::new(),
        (Some("at_post"), Some(l), _) if kind == "market_cap" && l > 359 => format!(", last trade {} before the post", span(l)),
        (Some("at_post"), _, _) if kind == "market_cap" => {
            let swing = match (f["observed"]["low"].as_f64(), f["observed"]["high"].as_f64()) {
                (Some(low), Some(high)) if low > 0.0 && high / low >= 2.0 => match at_post {
                    Some(v) => format!(", it moved {:.1}x in that time; {} at the minute of the post", high / low, money(v)),
                    None => format!(", it moved {:.1}x in that time", high / low),
                },
                _ => String::new(),
            };
            format!(" in the 5 min before the post{swing}")
        }
        (Some("at_post"), _, _) => " in the 24 h before the post, largest pool".to_string(),
        (_, Some(l), _) if l <= FRESH_S => format!(", checked {} after the post", span(l.max(0))),
        (_, Some(l), _) => format!(", checked {} after the post, too late to judge", span(l)),
        _ => String::new(),
    };
    format!("{said}{saw}{when}")
}

/// The verdict as shown: a finding withdrawn by a correction says so instead of its verdict.
fn verdict_html(entry: &Value, f: &Value) -> String {
    match ledger::correction(entry, f["kind"].as_str().unwrap_or("")) {
        Some(note) => format!("<span class=\"withdrawn\">withdrawn: {}</span>", esc(note)),
        None => format!("<span class=\"{}\">{}</span>", esc(f["verdict"].as_str().unwrap_or("unverifiable")), verdict_label(f)),
    }
}

fn finding_line(entry: &Value, f: &Value) -> String {
    format!(
        "<li><span class=\"muted\">{}</span> {} {}</li>",
        kind_label(f["kind"].as_str().unwrap_or("")),
        esc(&finding_text(f, entry["receipt"]["at_post"]["fdv_usd"].as_f64())),
        verdict_html(entry, f)
    )
}

/// A change in percent. One decimal where rounding would mislead: -99.7 is not -100, +0.2 is not 0.
pub fn pct_text(v: f64) -> String {
    if v.abs() < 1.0 || (v.abs() >= 99.5 && v.abs() < 100.0) { format!("{v:+.1}%") } else { format!("{v:+.0}%") }
}

fn pct(v: f64) -> String {
    let class = if v > 0.0 { "up" } else if v < 0.0 { "down" } else { "muted" };
    format!("<span class=\"{class}\">{}</span>", pct_text(v))
}

/// What the token did after the post. Short for a ledger row, spelled out for a receipt.
fn followups(entry: &Value, long: bool) -> Vec<String> {
    let posted = entry["receipt"]["post"]["posted_ts"].as_i64().unwrap_or(0);
    let has_base = entry["receipt"]["at_post"]["fdv_usd"].is_number();
    ledger::FOLLOW_AFTER_S
        .iter()
        .map(|after| {
            let label = format!("{} later", if long { span_words(*after) } else { span(*after) });
            let record = entry["followups"].as_array().into_iter().flatten().find(|f| f["after_s"] == *after);
            let body = match record {
                Some(f) => {
                    let quiet = f["last_trade_ts"].as_i64().is_some_and(|t| t <= posted);
                    match (f["fdv_usd"].as_f64(), f["change_pct"].as_f64(), long) {
                        (Some(fdv), Some(change), true) => format!("{} {}{}", money(fdv), pct(change), if quiet { ", no trade since the post" } else { "" }),
                        (Some(fdv), None, true) => money(fdv),
                        (Some(_), Some(_), false) if quiet => "<span class=\"muted\">no trade</span>".to_string(),
                        (Some(_), Some(change), false) => pct(change),
                        _ => "no price".to_string(),
                    }
                }
                None if !has_base => "no price at the post".to_string(),
                None if long => format!("due {}", time::fmt_utc(posted + after)),
                None => "<span class=\"muted\">pending</span>".to_string(),
            };
            format!("<span class=\"num\"><span class=\"muted\">{label}</span> {body}</span>")
        })
        .collect()
}

/// When each follow-up was recorded and the day digest that covers it.
fn followup_records(entry: &Value) -> String {
    entry["followups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["fdv_usd"].is_number())
        .map(|f| {
            let checked = f["checked_ts"].as_i64().unwrap_or(0);
            let day = time::day(checked);
            // A day's digest exists once the day has closed.
            let digest = if day < time::day(time::now()) {
                format!("in the <a href=\"/d/{day}.json\">{day} digest</a>")
            } else {
                "in the digest written after 00:00 UTC".to_string()
            };
            format!("<li>{} later: recorded {}, {digest}</li>", span(f["after_s"].as_i64().unwrap_or(0)), time::fmt_utc(checked))
        })
        .collect()
}

fn page(title: &str, description: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <meta name=\"theme-color\" content=\"#ffffff\"><link rel=\"icon\" href=\"/icon.svg\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\">\
         <link rel=\"manifest\" href=\"/manifest.webmanifest\"><title>{title}</title><meta name=\"description\" content=\"{description}\">\
         <meta property=\"og:title\" content=\"{title}\"><meta property=\"og:description\" content=\"{description}\"><meta property=\"og:site_name\" content=\"struk\">\
         <meta name=\"twitter:card\" content=\"summary\"><style>{CSS}</style></head><body><main>\
         <header><h1><a href=\"/\">struk</a></h1></header>{body}\
         <footer><p>Data by <a href=\"https://www.coingecko.com/en/api\">Coingecko API</a>. A fingerprint of every result is saved on Solana.</p>\
         <p>How it works, and the code: <a href=\"https://github.com/WolfurX/struk\">github.com/WolfurX/struk</a></p></footer></main></body></html>\n",
        title = esc(title),
        description = esc(description)
    )
}

fn author_html(receipt: &Value) -> String {
    if receipt["post"]["source"] == "pasted" {
        // Neither an account nor a link typed by a visitor is shown as fact.
        return "pasted by a visitor, source not verified".to_string();
    }
    let author = receipt["post"]["author"].as_str().unwrap_or("");
    let shown = if author.is_empty() { "pasted".to_string() } else if author.contains('/') || author.starts_with('@') { author.to_string() } else { format!("@{author}") };
    match receipt["post"]["url"].as_str().filter(|u| u.starts_with("https://")) {
        Some(url) => format!("<a href=\"{}\">{}</a>", esc(url), esc(&shown)),
        None => esc(&shown),
    }
}

pub fn symbol(receipt: &Value) -> String {
    format!("${}", receipt["token"]["symbol"].as_str().unwrap_or("?").trim_start_matches('$'))
}

/// Receipts listed in full on the ledger page; every figure above them covers all.
pub const SHOWN: usize = 100;

/// A same-symbol token is worth a line only when it looks like the original being copied: much
/// larger, and trading well before the post. Fresh tokens share symbols all the time.
fn copied_namesake(receipt: &Value) -> Option<String> {
    let ours = receipt["at_post"]["fdv_usd"].as_f64()?;
    let posted = receipt["post"]["posted_ts"].as_i64()?;
    let n = &receipt["same_symbol"]["largest"][0];
    let fdv = n["fdv_usd"].as_f64()?;
    let first = n["first_pool_at"].as_str().and_then(time::parse)?;
    (fdv > 10.0 * ours && posted - first > 30 * 86_400).then(|| format!("an older {} with a {} market cap", symbol(receipt), money(fdv)))
}

fn track_text(t: &ledger::Track) -> String {
    match t.median {
        Some(m) => format!("the typical token was {} after {} ({} tracked, {} lost 90% or more)", pct(m), span_words(t.after_s), t.followed, t.down90),
        None => "none tracked yet".to_string(),
    }
}

/// One box takes a t.me link or the post's text; the server tells them apart.
const FORM: &str = "<form method=\"post\" action=\"/check\">\
<label>Telegram post link, or the text of any post<textarea name=\"text\" maxlength=\"6000\" placeholder=\"https://t.me/channel/123\" required></textarea></label>\
<details><summary>Pasting an older post? Add when it was posted</summary>\
<label>Date and time, UTC<input name=\"posted\" placeholder=\"YYYY-MM-DD HH:MM\" autocomplete=\"off\"></label></details>\
<div><button type=\"submit\">Check it</button> <a href=\"/r/61363fe46d87.html\">See an example</a></div>\
<p class=\"muted\">A Telegram link joins the public list below. Pasted text gets its own result page and stays off the list.</p></form>\
<script>document.querySelector('form').addEventListener('submit',function(){var b=this.querySelector('button');b.disabled=true;b.textContent='Checking, about 10 seconds'})</script>";

const LEDE: &str = "Paste a post about a Solana token. struk checks its claims against on-chain data, then follows the price for a week.";

/// A claim against the data on one log scale: the data's range as a band, the claim as a mark.
/// Nothing for a flag, a claim of zero or a finding with no data.
fn gap(f: &Value) -> Option<String> {
    let kind = f["kind"].as_str()?;
    let (said, low, high) = (f["claimed"].as_f64()?, f["observed"]["low"].as_f64()?, f["observed"]["high"].as_f64()?);
    if kind.ends_with("_revoked") || said <= 0.0 || low <= 0.0 || high < low {
        return None;
    }
    let (from, to) = ((said.min(low) / 1.6).ln(), (said.max(high) * 1.6).ln());
    let at = |v: f64| (v.ln() - from) / (to - from) * 100.0;
    let shows = if figure(kind, low) == figure(kind, high) { figure(kind, low) } else { format!("{} to {}", figure(kind, low), figure(kind, high)) };
    let class = esc(f["verdict"].as_str().unwrap_or("unverifiable"));
    let said_end = format!("<span class=\"{class}\">said {}</span>", figure(kind, said));
    let data_end = format!("<span>data shows {shows}</span>");
    let ends = if said < low { format!("{said_end}{data_end}") } else { format!("{data_end}{said_end}") };
    Some(format!(
        "<div class=\"gap\" role=\"img\" aria-label=\"Said {}, data shows {shows}\"><u style=\"--l:{:.1}%;--w:{:.1}%\"></u>\
         <i class=\"{class}\" style=\"--x:{:.1}%;--from:{:.1}%\"></i></div><div class=\"ends\">{ends}</div>",
        figure(kind, said),
        at(low),
        at(high) - at(low),
        at(said),
        (at(low) + at(high)) / 2.0,
    ))
}

/// A claim's quote with the pen's mark on it: struck when the data disagrees, ticked when it
/// agrees, bare when it was not judged or the finding was withdrawn.
fn marked_quote(entry: &Value, f: &Value, i: usize) -> String {
    const STROKES: [&str; 3] = ["M1 7 C 22 3 45 10 99 5", "M1 5 C 30 9 62 2 99 7", "M1 6 C 18 8 70 3 99 6"];
    let quote = esc(&crate::feed::unescape(f["quote"].as_str().unwrap_or("")));
    let live = ledger::correction(entry, f["kind"].as_str().unwrap_or("")).is_none();
    match f["verdict"].as_str() {
        Some("off" | "far_off") if live => format!(
            "<span class=\"q\">{quote}<svg class=\"strike\" viewBox=\"0 0 100 12\" preserveAspectRatio=\"none\" aria-hidden=\"true\"><path pathLength=\"1\" d=\"{}\"/></svg></span>",
            STROKES[i % 3]
        ),
        Some("matches") if live => {
            format!("<span class=\"q\">{quote}</span> <svg class=\"tick\" viewBox=\"0 0 22 18\" aria-hidden=\"true\"><path pathLength=\"1\" d=\"M2 10 L8 16 L20 2\"/></svg>")
        }
        _ => format!("<span class=\"q\">{quote}</span>"),
    }
}

/// A recent post beside the form, marked like corrected homework: each claim's own words, the
/// wrong ones struck with the data's figure written next to them, the true ones ticked. Prefers
/// the newest post with both kinds; every line shown was judged and still stands.
fn marked_post(rows: &[Value], now: i64) -> Option<String> {
    // A post with ticks beside its strike shows the idea best (2 a true claim, up to two), then a
    // wrong market cap (1); the newest wins a tie.
    let score = |e: &Value| -> Option<usize> {
        let findings = e["receipt"]["findings"].as_array()?;
        let judged = findings.iter().all(|f| matches!(f["verdict"].as_str(), Some("matches" | "off" | "far_off")) && ledger::correction(e, f["kind"].as_str().unwrap_or("")).is_none());
        let wrong = findings.iter().filter(|f| f["verdict"] != "matches").count();
        let cap = findings.iter().any(|f| f["kind"] == "market_cap" && f["verdict"] != "matches");
        (ledger::listed(e) && judged && (1..=4).contains(&findings.len()) && wrong > 0).then_some(2 * (findings.len() - wrong).min(2) + usize::from(cap))
    };
    let best = rows.iter().filter_map(score).max()?;
    let entry = rows.iter().find(|e| score(e) == Some(best))?;
    let receipt = &entry["receipt"];
    let findings = receipt["findings"].as_array()?;
    let right = findings.iter().filter(|f| f["verdict"] == "matches").count();
    let items: String = receipt["findings"]
        .as_array()?
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let kind = f["kind"].as_str().unwrap_or("");
            let pen = match (f["verdict"] != "matches", f["observed"]["low"].as_f64(), f["observed"]["high"].as_f64()) {
                (true, _, _) if kind.ends_with("_revoked") => "not revoked".to_string(),
                (true, Some(low), Some(high)) if figure(kind, low) == figure(kind, high) => figure(kind, low),
                (true, Some(low), Some(high)) => format!("{} to {}", figure(kind, low), figure(kind, high)),
                _ => String::new(),
            };
            let pen = if pen.is_empty() { pen } else { format!(" <span class=\"pen\">{pen}</span>") };
            format!("<li style=\"--i:{}\">{}{pen}</li>", i.min(4), marked_quote(entry, f, i))
        })
        .collect();
    let next = followups(entry, true).into_iter().next().filter(|_| entry["followups"].as_array().is_some_and(|a| !a.is_empty()));
    Some(format!(
        "<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Kalam&amp;display=swap\">\
         <div class=\"marked m\"><div class=\"post\"><p class=\"by\">{}, {} ago, on {}</p><ul>{items}</ul>\
         <p class=\"grade\" style=\"--i:{}\" aria-hidden=\"true\"><svg viewBox=\"0 0 68 52\" preserveAspectRatio=\"none\"><path pathLength=\"1\" d=\"M36 4 C 14 2 3 14 4 27 C 5 42 20 49 37 48 C 55 47 65 36 64 24 C 63 10 48 3 30 6\"/></svg><span>{right}/{}</span></p></div>\
         <p class=\"v\">{}</p>{}<p><a href=\"/r/{}.html\">See the full check</a></p></div>",
        author_html(receipt),
        span((now - receipt["post"]["posted_ts"].as_i64().unwrap_or(now)).max(0)),
        esc(&symbol(receipt)),
        findings.len().min(4),
        findings.len(),
        verdict_sentence(entry),
        next.map(|n| format!("<p>{n}</p>")).unwrap_or_default(),
        esc(ledger::id(entry)),
    ))
}

/// One bar per change, worst first: down from the middle line for a loss, up for a gain, cut at 100%.
fn bars(changes: &[f64]) -> String {
    let mut sorted = changes.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted
        .iter()
        .map(|c| {
            let h = c.abs().min(100.0) / 2.0;
            let (class, top) = if *c > 0.0 { (" class=\"u\"", 50.0 - h) } else if *c <= -90.0 { (" class=\"d\"", 50.0) } else { ("", 50.0) };
            format!("<i{class} style=\"--top:{top:.1}%;--h:{:.1}%\"></i>", h.max(1.0))
        })
        .collect()
}

/// Every token as one line from its first post through the measured points, 1 hour and 24 hours
/// later, like a price chart that starts at the post; the typical (median) path is drawn bold.
/// Lines stop at +100%, which the axis says. Nothing is drawn for fewer than five tokens.
fn outcome_chart(all: &[ledger::Summary]) -> String {
    // The first listed post of each token that has its 24 hour figure: (posted, change at 1 h, change at 24 h).
    let mut first: std::collections::HashMap<&str, (i64, Option<f64>, f64)> = std::collections::HashMap::new();
    for s in all.iter().filter(|s| s.listed && !s.mint.is_empty()) {
        if let Some(day) = s.change_after(86_400) {
            let slot = first.entry(&s.mint).or_insert((s.posted_ts, s.change_after(3_600), day));
            if s.posted_ts < slot.0 {
                *slot = (s.posted_ts, s.change_after(3_600), day);
            }
        }
    }
    if first.len() < 5 {
        return String::new();
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
    };
    let y = |change: f64| 50.0 - change.clamp(-100.0, 100.0) / 2.0;
    let path = |hour: Option<f64>, day: f64| match hour {
        Some(h) => format!("0,50 50,{:.1} 100,{:.1}", y(h), y(day)),
        None => format!("0,50 100,{:.1}", y(day)),
    };
    // Losers under the winners, the worst last among the losers, so the red field reads as one.
    let mut tokens: Vec<&(i64, Option<f64>, f64)> = first.values().collect();
    tokens.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    type Path<'a> = &'a (i64, Option<f64>, f64);
    let (ups, downs): (Vec<Path>, Vec<Path>) = tokens.into_iter().partition(|t| t.2 > 0.0);
    let lines: String = downs
        .iter()
        .chain(ups.iter())
        .map(|t| {
            let class = if t.2 > 0.0 { " class=\"u\"" } else if t.2 <= -90.0 { " class=\"d\"" } else { "" };
            format!("<polyline{class} points=\"{}\"/>", path(t.1, t.2))
        })
        .collect();
    let hours: Vec<f64> = first.values().filter_map(|t| t.1).collect();
    let (mid_hour, mid_day) = ((!hours.is_empty()).then(|| median(hours)), median(first.values().map(|t| t.2).collect()));
    let (n, lost, up) = (first.len(), first.values().filter(|t| t.2 <= -90.0).count(), ups.len());
    format!(
        "<div class=\"chart lines\" role=\"img\" aria-label=\"{n} tokens from their first post to 24 hours later: the typical one ends at {mid}, {lost} lost 90% or more, {up} went up.\">\
         <b style=\"top:0\"><span>+100%</span></b><b style=\"top:50%\"><span>0%</span></b><b style=\"top:100%\"><span>-100%</span></b>\
         <svg viewBox=\"0 0 100 100\" preserveAspectRatio=\"none\" aria-hidden=\"true\">{lines}<polyline class=\"m\" points=\"{}\"/></svg>\
         <em style=\"top:{:.1}%\">typical {mid}</em></div>\
         <p class=\"ticks\"><span>the post</span><span>1 hour later</span><span>24 hours later</span></p>\
         <p class=\"key\"><span class=\"ln\" style=\"--c:var(--bad)\">lost 90% or more</span><span class=\"ln\" style=\"--c:var(--soft)\">lost less</span><span class=\"ln\" style=\"--c:var(--ok)\">went up</span>\
         Each line is one token, measured 1 hour and 24 hours after its first post.</p>",
        path(mid_hour, mid_day),
        y(mid_day),
        mid = pct_text(mid_day),
    )
}

/// The ledger page. `all` summarises every receipt; `rows` are the newest receipts in full.
/// `form` adds the paste form (live server only); `alert` is shown above it.
pub fn index(all: &[ledger::Summary], rows: &[Value], form: bool, alert: Option<&str>, now: i64) -> String {
    let listed: Vec<&ledger::Summary> = all.iter().filter(|s| s.listed).collect();
    let verdicts = || listed.iter().flat_map(|s| s.verdicts.iter());
    let count = |v: &str| verdicts().filter(|x| *x == v).count();
    let (matches, off, far) = (count("matches"), count("off"), count("far_off"));
    let mut body = format!(
        "<div class=\"top\"><div class=\"a\"><h2 class=\"hero\">Fact checker for crypto KOLs.</h2><p class=\"lede\">{}</p></div><div class=\"f\">",
        if form { LEDE } else { "struk checks the claims in posts about Solana tokens against on-chain data, then follows each price for a week." }
    );
    if let Some(alert) = alert {
        body += &format!("<p class=\"alert\" role=\"alert\">Could not check this pitch: {}</p>", esc(alert));
    }
    if form {
        body += FORM;
    }
    body += "</div>";
    body += &marked_post(rows, now).unwrap_or_default();
    body += "</div>";
    let headline: Vec<String> = [86_400, 3_600]
        .iter()
        .filter_map(|after| {
            let changes = ledger::per_token(all, *after);
            let (n, lost, up) = (changes.len(), changes.iter().filter(|c| **c <= -90.0).count(), changes.iter().filter(|c| **c > 0.0).count());
            let mut sorted = changes;
            sorted.sort_by(f64::total_cmp);
            let mid = (n > 0).then(|| if n % 2 == 1 { sorted[n / 2] } else { (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0 })?;
            Some(format!(
                "<li><b>{}</b> for the typical token, {} after its first post. {lost} of {n} lost 90% or more, {up} went up.</li>",
                pct(mid),
                span_words(*after)
            ))
        })
        .collect();
    if !headline.is_empty() {
        body += &format!("<h2>What the tokens did next</h2>{}<ul class=\"claims\">{}</ul>", outcome_chart(all), headline.join(""));
    }
    let day_ago = now - 86_400;
    let agent_day = ledger::filed_since(all, day_ago, Some("telegram"));
    let last = listed.iter().map(|s| s.checked_ts).max().unwrap_or(0);
    let anchored = listed.iter().filter(|s| s.anchor_cluster.is_some()).count();
    let cluster = listed.iter().find_map(|s| s.anchor_cluster.clone()).unwrap_or_else(|| "devnet".to_string());
    if last > 0 {
        let chain = if cluster == "mainnet-beta" { "Solana".to_string() } else { format!("Solana {}", esc(&cluster)) };
        body += &format!(
            "<p class=\"muted\">struk's agent also checks public Telegram channels on its own: {agent_day} posts in the last 24 hours, the latest {} ago. \
             {anchored} of {} results have a fingerprint saved on {chain}, so a later edit would show.</p>",
            span((now - last).max(0)),
            listed.len()
        );
    }

    let mut authors: Vec<&str> = listed.iter().map(|s| s.author.as_str()).filter(|a| !a.is_empty()).collect();
    authors.sort_unstable();
    authors.dedup();
    let mut tracks: Vec<(&str, ledger::Track)> = authors.into_iter().map(|a| (a, ledger::track(all, a))).collect();
    tracks.sort_by(|a, b| b.1.followed.cmp(&a.1.followed).then(b.1.calls.cmp(&a.1.calls)));
    if !tracks.is_empty() {
        body += "<h2>Track records</h2><p class=\"muted\">How the tokens each account posted about did afterwards, measured from the minute of the post.</p>\
                 <table><thead><tr><th scope=\"col\">Account</th><th scope=\"col\">Posts</th><th scope=\"col\" class=\"wide\">Tracked</th><th scope=\"col\" class=\"wide\">Each token</th><th scope=\"col\">Typical result</th>\
                 <th scope=\"col\" class=\"wide\">Lost 90%+</th><th scope=\"col\">Claims off</th></tr></thead><tbody>";
        for (author, t) in &tracks {
            let change = t.median.map(|m| format!("{} <span class=\"muted nw\">after {}</span>", pct(m), span(t.after_s))).unwrap_or_else(|| "<span class=\"muted\">none yet</span>".to_string());
            let each: Vec<f64> = listed.iter().filter(|s| s.author == *author).filter_map(|s| s.change_after(t.after_s)).collect();
            let strip = if each.is_empty() { String::new() } else { format!("<span class=\"bars strip\" aria-hidden=\"true\">{}</span>", bars(&each)) };
            body += &format!(
                "<tr><td><a href=\"{}\">{}</a></td><td>{}</td><td class=\"wide\">{}</td><td class=\"wide\">{strip}</td><td>{change}</td><td class=\"wide\">{}</td><td>{}</td></tr>",
                esc(&account_url(author)),
                esc(author),
                t.calls,
                t.followed,
                t.down90,
                t.off + t.far_off
            );
        }
        body += "</tbody></table>";
    }

    body += &format!(
        "<h2>Latest checks</h2><p class=\"muted\">{} posts checked. Of {} claims in them, {matches} match the data, {off} are off and {far} far off.{}</p>",
        listed.len(),
        matches + off + far,
        if listed.len() > SHOWN { format!(" The newest {SHOWN} are shown.") } else { String::new() }
    );
    if listed.is_empty() {
        body += "<p>Nothing checked yet. A checked post shows up here with what it said and what the data shows.</p>";
    }
    body += "<ol class=\"rows\">";
    for entry in rows.iter().filter(|e| ledger::listed(e)).take(SHOWN) {
        let receipt = &entry["receipt"];
        let findings: String = receipt["findings"].as_array().into_iter().flatten().map(|f| finding_line(entry, f)).collect();
        let author = receipt["post"]["author"].as_str().unwrap_or("");
        let text = receipt["text_sha256"].as_str().unwrap_or("");
        let posted = receipt["post"]["posted_ts"].as_i64().unwrap_or(0);
        let repeated = listed.iter().any(|s| s.author == author && !text.is_empty() && s.text_sha256 == text && s.posted_ts < posted);
        let findings = if repeated { findings + "<li class=\"muted\">same text as an earlier post of this account</li>" } else { findings };
        let findings = if findings.is_empty() { "<li class=\"muted\">no checkable claim in the post</li>".to_string() } else { findings };
        let namesake = copied_namesake(receipt).map(|n| format!("<li class=\"muted\">possible copy of {}</li>", esc(&n))).unwrap_or_default();
        body += &format!(
            "<li><div><span class=\"num\">{}</span><br>{}</div><div class=\"wrap\"><a href=\"/r/{id}.html\">{}</a></div>\
             <ul class=\"claims num\">{findings}{namesake}</ul><div class=\"after\">{}</div></li>",
            time::fmt_utc(receipt["post"]["posted_ts"].as_i64().unwrap_or(0)),
            author_html(receipt),
            esc(&symbol(receipt)),
            followups(entry, false).join("<br>"),
            id = esc(ledger::id(entry)),
        );
    }
    body += "</ol>";
    page("struk: fact checker for crypto KOLs", LEDE, &body)
}

/// Served for any path the static site does not have.
pub fn not_found() -> String {
    page("struk: no such page", "", "<p>No such page. <a href=\"/\">Back to struk</a></p>")
}

fn account_url(author: &str) -> String {
    if author.starts_with("t.me/") { format!("https://{author}") } else { format!("https://x.com/{}", author.trim_start_matches('@')) }
}

/// One plain sentence on how the post's claims held up.
fn verdict_sentence(entry: &Value) -> String {
    let findings = entry["receipt"]["findings"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let live: Vec<&Value> = findings.iter().filter(|f| ledger::correction(entry, f["kind"].as_str().unwrap_or("")).is_none()).collect();
    let count = |wanted: &[&str]| live.iter().filter(|f| wanted.contains(&f["verdict"].as_str().unwrap_or(""))).count();
    let (matches, wrong) = (count(&["matches"]), count(&["off", "far_off"]));
    let (unchecked, withdrawn) = (live.len() - matches - wrong, findings.len() - live.len());
    match (findings, live.as_slice()) {
        ([], _) => "This post makes no claim that can be checked.".to_string(),
        ([_], []) => "The finding on the one claim in this post was withdrawn.".to_string(),
        ([_], [only]) => format!(
            "The one claim in this post {}.",
            match verdict_label(only) {
                "matches" => "matches the data",
                "off" => "is off",
                "far off" => "is far off",
                "does not match" => "does not match the data",
                _ => "could not be checked",
            }
        ),
        _ if matches == findings.len() => format!("All {matches} claims in this post match the data."),
        _ => {
            let mut parts = Vec::new();
            if matches > 0 {
                parts.push(format!("{matches} {} the data", if matches == 1 { "matches" } else { "match" }));
            }
            if wrong > 0 {
                parts.push(format!("{wrong} {} not{}", if wrong == 1 { "does" } else { "do" }, if matches == 0 { " match the data" } else { "" }));
            }
            if unchecked > 0 {
                parts.push(format!("{unchecked} could not be checked"));
            }
            if withdrawn > 0 {
                parts.push(format!("{withdrawn} withdrawn"));
            }
            format!("{} claims in this post: {}.", findings.len(), parts.join(", "))
        }
    }
}

/// One receipt, laid out like a till slip: the verdict and what happened next in plain words,
/// the proof behind them folded away below.
pub fn receipt_page(entry: &Value, cluster: &str, track: Option<&ledger::Track>) -> String {
    let receipt = &entry["receipt"];
    let id = ledger::id(entry);
    let pool = receipt["token"]["top_pool"].as_str().unwrap_or("");
    let mint = receipt["token"]["mint"].as_str().unwrap_or("");
    let mut body = format!(
        "<div class=\"slip\" id=\"fresh\"><p class=\"verdict\">{}</p><dl>\
         <dt>Posted</dt><dd>{}</dd><dt>By</dt><dd>{}</dd><dt>Token</dt><dd>{} {}</dd><dt>Market cap then</dt><dd>{}</dd></dl>",
        verdict_sentence(entry),
        time::fmt_utc(receipt["post"]["posted_ts"].as_i64().unwrap_or(0)),
        author_html(receipt),
        esc(receipt["token"]["name"].as_str().unwrap_or("")),
        esc(&symbol(receipt)),
        receipt["at_post"]["fdv_usd"].as_f64().map(money).unwrap_or_else(|| "no trade on record".to_string()),
    );

    body += "<h2>The claims</h2><ul>";
    let findings = receipt["findings"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    for (i, f) in findings.iter().enumerate() {
        // The scale is drawn for a finding that was judged and still stands.
        let judged = matches!(f["verdict"].as_str(), Some("matches" | "off" | "far_off")) && ledger::correction(entry, f["kind"].as_str().unwrap_or("")).is_none();
        body += &format!(
            "<li>{}<br><span class=\"muted\">{}</span>{}{}<br>{}</li>",
            kind_label(f["kind"].as_str().unwrap_or("")),
            marked_quote(entry, f, i),
            gap(f).filter(|_| judged).unwrap_or_else(|| "<br>".to_string()),
            esc(&finding_text(f, receipt["at_post"]["fdv_usd"].as_f64())),
            verdict_html(entry, f)
        );
    }
    if findings.is_empty() {
        body += "<li>No checkable claim in the post.</li>";
    }
    body += "</ul>";

    let copy = copied_namesake(receipt);
    if let Some(n) = &copy {
        body += &format!("<h2>Possible copycat</h2><p>This may be a copy of {}.</p>", esc(n));
    }

    body += &format!("<h2>What the token did next</h2><ul>{}</ul>", followups(entry, true).iter().map(|f| format!("<li>{f}</li>")).collect::<String>());

    if let Some(t) = track.filter(|t| t.calls > 1 && ledger::listed(entry)) {
        body += &format!(
            "<h2>This account's other posts</h2><p>{} posts checked; {}. Claims that did not match: {}.</p>",
            t.calls,
            track_text(t),
            t.off + t.far_off
        );
    }

    body += &format!(
        "<details><summary>Proof and technical details</summary><dl><dt>Receipt</dt><dd>{}</dd><dt>Token address</dt><dd>{}</dd><dt>Checked</dt><dd>{}</dd>\
         <dt>Market cap</dt><dd>price times total supply (fully diluted value)</dd></dl>",
        esc(id),
        if pool.is_empty() { esc(mint) } else { format!("<a href=\"https://www.geckoterminal.com/solana/pools/{}\">{}</a>", esc(pool), esc(mint)) },
        time::fmt_utc(receipt["checked_ts"].as_i64().unwrap_or(0)),
    );
    if let Some(m) = receipt["solana"].as_object() {
        let key = |k: &str| m.get(k).and_then(Value::as_str).map(|a| esc(a)).unwrap_or_else(|| "none".to_string());
        let supply = m.get("supply").and_then(Value::as_f64);
        let indexed = receipt["token"]["supply"].as_f64();
        let note = match (supply, indexed) {
            (Some(a), Some(b)) if b > 0.0 && (a / b - 1.0).abs() > 0.01 => format!(" (Coingecko: {})", grouped(b)),
            _ => String::new(),
        };
        body += &format!(
            "<h2>On Solana</h2><dl><dt>Read at</dt><dd>slot {}</dd><dt>Program</dt><dd>{}</dd><dt>Supply</dt><dd>{}{note}</dd>\
             <dt>Mint authority</dt><dd>{}</dd><dt>Freeze authority</dt><dd>{}</dd></dl>",
            m.get("slot").and_then(Value::as_u64).unwrap_or(0),
            esc(m.get("program").and_then(Value::as_str).unwrap_or("")),
            supply.map(grouped).unwrap_or_default(),
            key("mint_authority"),
            key("freeze_authority"),
        );
    }

    let namesakes = receipt["same_symbol"]["largest"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if !namesakes.is_empty() {
        let lead = if copy.is_some() { "" } else { "None of them looks like an original being copied. " };
        body += &format!("<h2>Same symbol</h2><p>{lead}{} other Solana tokens trade as {}. The largest:</p><ul>", receipt["same_symbol"]["count"], esc(&symbol(receipt)));
        for n in namesakes {
            body += &format!(
                "<li>{} market cap, first pool {}<br><span class=\"muted\">{}</span></li>",
                money(n["fdv_usd"].as_f64().unwrap_or(0.0)),
                esc(n["first_pool_at"].as_str().and_then(|d| d.get(..10)).unwrap_or("unknown")),
                esc(n["mint"].as_str().unwrap_or(""))
            );
        }
        body += "</ul>";
    }

    let records = followup_records(entry);
    if !records.is_empty() {
        body += &format!("<h2>Follow-up records</h2><ul>{records}</ul>");
    }

    body += "<h2>Coingecko API calls behind this receipt</h2><ol>";
    for source in receipt["sources"].as_array().into_iter().flatten() {
        body += &format!(
            "<li>{}<br><span class=\"muted\">answered {}</span></li>",
            esc(source["path"].as_str().unwrap_or("")),
            time::fmt_utc(source["fetched_ts"].as_i64().unwrap_or(0))
        );
    }
    body += "</ol>";

    body += &format!("<h2>Fingerprint</h2><dl><dt>SHA-256</dt><dd>{}</dd>", esc(entry["hash"].as_str().unwrap_or("")));
    match entry["anchor"]["signature"].as_str() {
        Some(signature) => {
            let anchored_on = entry["anchor"]["cluster"].as_str().unwrap_or(cluster);
            let query = if anchored_on == "mainnet-beta" { String::new() } else { format!("?cluster={anchored_on}") };
            body += &format!(
                "<dt>Solana</dt><dd><a href=\"https://explorer.solana.com/tx/{}{query}\">{}</a><br><span class=\"muted\">{}, slot {}</span></dd>",
                esc(signature),
                esc(signature),
                esc(anchored_on),
                entry["anchor"]["slot"]
            );
        }
        None => body += "<dt>Solana</dt><dd>queued, written within a few minutes</dd>",
    }
    body += &format!("<dt>Post text</dt><dd>{}<br><span class=\"muted\">SHA-256 of the text; the text itself is not stored</span></dd></dl>", esc(receipt["text_sha256"].as_str().unwrap_or("")));
    body += &format!(
        "<p class=\"muted\">Check it yourself: <a href=\"/r/{id}.json\">download this receipt</a>, hash its <code>receipt</code> object, compare with the memo on Solana. \
         <code>struk verify {id}</code> does all three.</p></details></div>",
        id = esc(id)
    );
    let preview = match findings.first() {
        Some(f) => format!("{} {}: {}.", verdict_sentence(entry), kind_label(f["kind"].as_str().unwrap_or("")), finding_text(f, receipt["at_post"]["fdv_usd"].as_f64())),
        None => verdict_sentence(entry),
    };
    page(&format!("struk: {} fact check", symbol(receipt)), &preview, &body)
}

/// The web app manifest, so the site can be added to a phone's home screen.
pub const MANIFEST: &str = r##"{"name":"struk","short_name":"struk","description":"Fact checker for crypto KOLs","start_url":"/","display":"standalone","background_color":"#ffffff","theme_color":"#ffffff","icons":[{"src":"/icon-192.png","sizes":"192x192","type":"image/png"},{"src":"/icon-512.png","sizes":"512x512","type":"image/png"},{"src":"/icon-512.png","sizes":"512x512","type":"image/png","purpose":"maskable"}]}"##;

/// Files served beside the pages: path, content type, bytes.
pub const ASSETS: [(&str, &str, &[u8]); 5] = [
    ("manifest.webmanifest", "application/manifest+json", MANIFEST.as_bytes()),
    ("icon.svg", "image/svg+xml", include_bytes!("../assets/icon.svg")),
    ("icon-192.png", "image/png", include_bytes!("../assets/icon-192.png")),
    ("icon-512.png", "image/png", include_bytes!("../assets/icon-512.png")),
    ("apple-touch-icon.png", "image/png", include_bytes!("../assets/icon-180.png")),
];
