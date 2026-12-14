# struk

A fact checker for crypto KOLs. An agent reads posts that pitch Solana tokens in public Telegram channels and on X, checks every figure each post states against Coingecko data for the minute it was posted, writes a receipt whose fingerprint goes to Solana, and comes back after 1 hour, 24 hours and 7 days to record what the token did. Each account builds up a track record.

"Struk" is Indonesian for a till receipt.

- **Live app:** https://struk-3ui.pages.dev (paste a `t.me` link or a post's text, read the latest checks and every account's record)
- **Telegram:** [@wolfur_neutron_bot](https://t.me/wolfur_neutron_bot) (shown as "struk"): forward it a pitch from a public channel and it answers with the receipt; its menu button opens the app inside Telegram
- **Demo video (2:37):** https://youtu.be/9ND8SYvXyO8

Built for the Coingecko Long Tail hackathon, from 2026-12-03. This is the server and agent behind [struk for Seeker](https://github.com/WolfurX/struk-seeker), the Android app entered in the Seeker Mobile Apps track. Data by [Coingecko API](https://www.coingecko.com/en/api).

![The front page](docs/ledger.png)

## Who it is for

Someone in a Telegram call channel looking at "$PEPE2 at 30K MC, CA below, don't miss it". Before acting they want two answers: is the number true right now, and what happened to this channel's earlier calls. struk answers both, with the data behind each figure, and keeps answering on its own around the clock.

## What the agent found so far

Counted from the snapshot in `ledger/` at tag [`results-2026-12-14`](https://github.com/WolfurX/struk/tree/results-2026-12-14), taken 2026-12-14 06:36 UTC: 2,027 public posts, 2,003 from 6 Telegram channels and 24 from 17 accounts on X, posted 2026-12-02 to 12-14. The live ledger keeps growing; later snapshots in `ledger/` will not match these figures.

| Each token counted once, from its first pitch | After 1 hour | After 24 hours | After 7 days |
|---|---|---|---|
| Tokens followed | 1,314 | 1,189 | 379 |
| Median change in value | -61% | -88% | -92% |
| Down 90% or more | 320 | 542 | 203 |
| Higher than at the pitch | 297 | 113 | 43 |

- The stated numbers were mostly true: of 2,111 judged claims, 1,972 match the data at the post's minute, 73 are off and 66 far off (146 more were withdrawn, see below). The channels are largely bots that print live figures. The figures were right; what came after is the finding.
- All six channels have pitches 24 hours old: four lost a median of 93.5% to 98.1% in that time, the other two 82% and 69% (track records on the live page; 130 to 892 pitches each so far).
- The largest single gap: a post on X stating "$1.4M MC" for a token worth $61.8K to $64.3K in the 5 minutes before the post ([receipt](https://struk-3ui.pages.dev/r/61363fe46d87.html)).
- Spot-checked against an outside source: for ten tokens, DexScreener's current values agree with struk's follow-ups within a few percent. The tokens that fell 90% or more are pools where everyone has sold; their liquidity equals their whole value.

Neither set of posts is a random sample: the channels are six that the agent follows, and the X posts came from a search for pitches with numbers in them. Every receipt on the live ledger can be downloaded as JSON from its page.

## Try it

**Without installing anything:** open the live app, paste a `t.me` link to a pitch, or open [an example receipt](https://struk-3ui.pages.dev/r/61363fe46d87.html).

**From the source,** with Rust 1.85 or newer:

```sh
git clone https://github.com/WolfurX/struk && cd struk
cargo build --release
cargo test        # 29 tests; no keys, no network: they run on recorded Coingecko responses

# No key needed: check a $519K claim against recorded Coingecko responses
./target/release/struk check-cap fixtures/2026-12-03/24-buffett.json 519000

# No key needed: recompute a receipt's fingerprint and find it on Solana
./target/release/struk verify 61363fe46d87
```

With a Coingecko pro API key (`cp .env.example .env`, fill it in, `set -a; . ./.env; set +a`):

```sh
# Check one market cap claim live: token address, post time (Unix seconds), claimed cap in dollars
./target/release/struk check FQftUUDNGYaBxMsnF4EABxpFiePrhzKRzYcQVauB8C5m 1796309008 1400000
```

With an Anthropic API key as well, the full pipeline runs: `struk post <post.json>` checks a post and files a receipt (`{"url": "...", "author": "...", "posted_at": "2026-12-03T14:43:28Z", "text": "..."}`), `struk serve` opens the app on http://127.0.0.1:8795, and `struk run --channels kolsignal --once` is one round of the agent. `struk keygen` creates the keypair that pays for fingerprints (fund it on devnet at faucet.solana.com). Every command is listed by `struk` with no arguments.

## What it does

1. **Finds posts on its own.** The agent reads the public preview of six Telegram call channels every five minutes, at most 10 new posts an hour, so the feed stays live all day. People add more through the app, the bot or a JSON file in `inbox/`.
2. **Reads the claims.** Claude (Sonnet 5.5 on the live app) lists the figures the post states: market cap, liquidity, 24 hour volume, holders, top 10 share, mint and freeze authority. Code then drops every claim whose quote is not in the post word for word, or whose figure is not in its quote. Entry prices, targets and earlier values are left out.
3. **Checks each claim against Coingecko.** Market cap and volume are checked at the post's own minute. Liquidity, holders, top 10 share and authorities are read at check time and judged only when the check comes within 15 minutes of the post.
4. **Files a receipt.** What the post said, what the data showed, a verdict, the value at the post, an older and much larger token trading under the same symbol if there is one, and the exact Coingecko API calls behind it, with their answer times. The post's text is not stored, only its SHA-256.
5. **Writes the fingerprint to Solana.** The SHA-256 of the receipt goes on chain as a memo transaction.
6. **Follows up.** At +1 h, +24 h and +7 d it records the token's value against the value at the post, and each account's track record updates.

<img src="docs/receipt.png" alt="A result page with its proof section open" width="420"> <img src="docs/phone.png" alt="The front page on a phone" width="260">

## How Coingecko API is used

Every figure struk shows comes from the Coingecko pro API's onchain endpoints (Solana network), and each receipt lists the calls it made.

| Endpoint | What it feeds |
|---|---|
| `/onchain/networks/solana/tokens/{address}?include=top_pools` | Supply (for fully diluted value), reserve across the token's pools (the liquidity check), its top pool |
| `/onchain/networks/solana/tokens/{address}/ohlcv/minute?before_timestamp=` | The value range in the 5 minutes before the post (market cap check), the value at the post, every follow-up |
| `/onchain/networks/solana/tokens/{address}/ohlcv/hour?before_timestamp=` | Volume in the 24 hourly candles up to the post's hour |
| `/onchain/networks/solana/tokens/{address}/info` | Holder count, mint and freeze authority |
| `/onchain/networks/solana/tokens/{address}/top_holders` | Top 10 share with the pool's own account left out |
| `/onchain/search/pools?query={symbol}&network=solana` | Other tokens trading under the same symbol |

The candle history is what makes the product possible: a claim is checked against the minute it was made, hours or days later, and the same call answers "what happened next". Receipts filed before 2026-12-03 23:40 UTC cite the pool OHLCV endpoint; the token endpoint replaced it because the pool endpoint prices a pool's base token, which is the other token when the pitched one is the quote side.

Most long-tail tokens have no `market_cap_usd` on Coingecko, so struk compares a stated market cap with fully diluted value (total supply times price) and says so on the receipt.

## How Solana is used

- **The subject.** Every token struk checks is a Solana token, resolved by its mint address, with its pools, holders and authorities read from Solana onchain data through Coingecko.
- **The proof.** Each receipt's SHA-256 is written to Solana as a memo transaction (`struk:v1:<sha256>`, SPL Memo program), built and signed in `src/anchor.rs` without an SDK. Every receipt on the ledger has one, so a receipt cannot be changed afterwards without the hash on chain giving it away.
- **The follow-ups.** The results above rest on follow-ups, which sit outside each receipt's hash. Once a UTC day closes, the agent writes a digest listing the SHA-256 of every follow-up recorded that day (`/d/2026-12-04.json` on the app, `ledger/digests/` here) and writes the digest's hash to Solana in one memo. A follow-up changed afterwards no longer matches its digest.
- **The mint account.** Each new receipt reads the token's mint account from Solana at a named slot (supply, mint and freeze authority), and that reading decides "mint authority revoked" claims.
- **The check.** Anyone can recompute it. `struk verify <id>` checks the receipt's memo and each follow-up against its day's digest and that digest's memo. `struk verify <id>` downloads nothing it does not need: it hashes the stored receipt, fetches the transaction from a public RPC node and confirms the memo holds the hash. Without struk:

```sh
curl -s https://struk-3ui.pages.dev/r/61363fe46d87.json | python3 -c 'import sys,json,hashlib; e=json.load(sys.stdin); h=hashlib.sha256(json.dumps(e["receipt"],sort_keys=True,separators=(",",":"),ensure_ascii=False).encode()).hexdigest(); print(h==e["hash"], e["anchor"]["cluster"], e["anchor"]["signature"])'
```

then open the signature on [Solana Explorer](https://explorer.solana.com/) and read the memo.

Fingerprints are on mainnet since 2026-12-05 12:39 UTC, paid by the anchor address `6iEXfUYoumim6yKHZpuDMvyeZWbsH6gWTaEjonDwQwpe` (5,000 lamports a receipt). Receipts and digests filed before then were fingerprinted on devnet first and written again on mainnet; the devnet fingerprint stays in each file under `earlier_anchors` (open those with `?cluster=devnet`). `STRUK_CLUSTER` picks the cluster for a local run (devnet unless set).

## Why the answers can be trusted

- **The model only points; code decides.** Claude's one job is to say which run of the post states which figure. A claim survives only if its quote is in the post and the figure parses out of the quote (`src/read.rs`, `ground`). Verdicts are arithmetic on Coingecko responses (`src/check.rs`). A post that tells the model to report 999 gets nothing it does not say.
- **No figure without a source.** Receipts carry the API paths and answer times. Tests run on recorded responses in `fixtures/`.
- **Late data is not passed off as data from the post's minute.** A figure that can only be read at check time gets no verdict when the check is more than 15 minutes after the post; the receipt shows the figure and how late it is.
- **Sources are checked, not taken on trust.** The agent and the `t.me` links read posts from Telegram's own page; messages marked edited are skipped. Text pasted into the app gets a receipt of its own but is never listed under an account, since anyone can type any handle.
- **Mistakes are corrected in the open.** `struk correct <id> <kind> <note>` withdraws a finding and says why, outside the receipt's hash. 146 so far. The largest group, 140 findings on 134 receipts (2026-12-06): a Telegram reply quotes the post it answers, and the reader took that quoted block for the reply's own text, so a reply such as "44.4x $13.1k to $583.2k" was filed as stating "MC: $13.1k", its parent's figure from an earlier time. The reader now takes the message's own text only, and every Telegram receipt was checked against its post; each withdrawal names the quoted post. "Entry>> 14k Mcap" on X was read as the market cap at the post and is most likely the author's earlier entry price ([receipt](https://struk-3ui.pages.dev/r/8f180262762e.html)); the reading instruction was changed the same day. Five holder counts were judged "off" by less than the sources themselves differ: measured in one minute on six fresh tokens, Coingecko's holder count was 0.87 to 1.45 times the on-chain owner count, so holder claims now match within 50%.

## The verdict rule

For a stated market cap, the observed range is supply times the low and the high of the minute candles that opened within 359 seconds before the post (the post's own minute and the five before it). Posts are written a little before they are sent and these tokens move tens of percent a minute. If no trade falls in the window, the last trade before it sets the price.

- `matches`: within 15% outside the range
- `off`: within 2x
- `far_off`: beyond 2x
- `unverifiable`: no supply, or no trade at or before the post

When the window itself swung 2x or more, the receipt says so and shows the value at the post's minute beside it, so a match over a wide range reads as what it is. The other numeric kinds use the same bands around the single figure observed.

## How well the reading step works

25 posts from X were labelled by hand for four kinds of claim (48 figures). With the current instruction `claude-sonnet-5-5` returns all 48, plus 2 market cap figures the labels had left out, both stated in the posts. One hand label was itself wrong (the "Entry>> 14k" post above) and is counted as corrected. `claude-opus-5-5` and `claude-haiku-5-5` scored 47 to 48 on an earlier wording. The sample was used to tune the wording, so it is not a held-out test.

## The live app

- A small Linux box runs three processes from the same binary: `struk serve` (the app), `struk run` (the agent) and `struk bot` (Telegram). A Cloudflare Pages worker sits in front and serves a static copy of the ledger if the box is down. Details: [deploy/README.md](deploy/README.md).
- Limits, all failing closed: five checks per caller in ten minutes, 400 receipts a day in total; the agent takes at most 10 an hour and 200 a day, visitors share the other 200.
- The server reads one receipt at a time and caches small summaries, so memory stays near 8 MB at 3,000 receipts.

## Limits

- Fully diluted value stands in for market cap.
- Liquidity, holders and top 10 share cannot be read back in time; they are judged only on fresh posts. Holder counts differ between data sources by up to about 45%; struk uses Coingecko's and judges within 50%.
- The post-minute candle can include trades from the seconds after the post, and the 24 hour volume includes the hour the post falls in.
- A post without a contract address is skipped. struk does not guess a token from a ticker.
- The Telegram feed reads only what a channel shows on its public preview page.

## Layout

```
src/check.rs    claim kinds and verdicts (no network)
src/read.rs     Claude reading step and the grounding check
src/cg.rs       Coingecko client; keeps every call for the receipt
src/ledger.rs   receipts, summaries, track records, follow-ups, corrections
src/anchor.rs   Solana memo transaction, built by hand
src/chain.rs    reads a token's mint account from Solana
src/feed.rs     Telegram public preview reader
src/site.rs     ledger and receipt pages
src/bot.rs      Telegram bot
src/limits.rs   per-caller, hourly and daily limits
src/main.rs     commands, the agent loop and the server
deploy/         the Cloudflare front worker and how the live app is hosted
fixtures/       recorded Coingecko responses for 25 posts (no post text)
ledger/         snapshot of the live ledger
```

## Team

[@wolfur](https://x.com/wolfur)

MIT licence. Data by [Coingecko API](https://www.coingecko.com/en/api).
