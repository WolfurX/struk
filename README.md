# struk

Receipts for token pitches. struk reads a public post that pitches a Solana token, checks every figure it states against Coingecko data for the minute it was posted, files a receipt, writes the receipt's fingerprint to Solana, and comes back after 1 hour, 24 hours and 7 days to record what the price did.

"Struk" is Indonesian for a till receipt.

![The ledger](docs/ledger.png)

Live app: **https://struk-3ui.pages.dev** (paste a pitch or a t.me link and get a receipt). Demo video (2 min): **https://youtu.be/1hrCEMbhey0**

Built for the Coingecko Long Tail hackathon (AI agents track), from 2026-12-03. Data by [Coingecko API](https://www.coingecko.com/en/api).

## What it does

1. **Finds posts on its own.** The agent reads the public web preview of Telegram call channels every few minutes. Posts from X or anywhere else go in through a paste form or a JSON file in `inbox/`.
2. **Reads the claims.** Claude lists the figures the post states: market cap, liquidity, 24 hour volume, holders, top 10 share, mint and freeze authority. Code then drops every claim whose quote is not in the post word for word, or whose figure is not in its quote.
3. **Checks each claim against Coingecko.** Market cap and volume are checked at the post's own minute from the candles of the token's most liquid pool. Liquidity, holders, top 10 share and authorities are read at check time and judged only when the check comes within 15 minutes of the post.
4. **Files a receipt.** What the post said, what the data showed, a verdict (`matches`, `off`, `far_off`, `unverifiable`), other Solana tokens trading under the same symbol, and the exact Coingecko API calls behind it. The post's text is not stored, only its SHA-256.
5. **Writes the fingerprint to Solana.** The SHA-256 of the receipt goes on chain as a memo transaction. `struk verify <id>` recomputes the hash and finds it there.
6. **Follows up.** At +1 h, +24 h and +7 d it records the token's fully diluted value against the value at the post.

<img src="docs/receipt.png" alt="A receipt" width="420"> <img src="docs/phone.png" alt="The ledger on a phone" width="260">

## The app

- **Web:** the live site has the ledger and a form. Give it a `t.me` link and struk reads the post from Telegram itself, checks it and adds it to the ledger. Paste text instead and you get a receipt page of your own; pasted text stays off the public ledger, because anyone can type any handle.
- **Agent:** runs around the clock on a small box, reading six public channels every five minutes, following up and writing fingerprints.
- **Telegram bot** (`struk bot`): forward it a post from a public channel, or paste one, and it answers with the verdicts and a button that opens the receipt inside Telegram.
- **Limits:** five checks per caller in ten minutes, 300 receipts a day in total, 100 of them for the agent. All three fail closed.
- The site can be added to a phone's home screen. How it is hosted: [deploy/README.md](deploy/README.md).

## Results

221 receipts as of 2026-12-05 02:00 UTC, for posts dated 2026-12-02 to 12-05: 24 posts from 17 accounts on X, each fetched from X again to confirm the account and the time, and 197 posts from 6 public Telegram channels, read by the agent from the channels themselves.

| | |
|---|---|
| Market cap claims | 216 |
| Match the data (within 15% of the range in the 5 minutes before the post) | 180 |
| Off (up to 2x) | 18 |
| Far off (beyond 2x) | 17 |
| Not checkable (no trade on record) | 1 |
| Tokens with a price at the post | 219 |
| Followed up after 1 hour | 186 |
| Down 90% or more after 1 hour | 38 |
| Median change after 1 hour | -32% |
| Followed up after 24 hours | 57 |
| Down 90% or more after 24 hours | 33 |
| Median change after 24 hours | -92% |

The largest gap: a post on X stating "$1.4M MC" for a token whose fully diluted value in the 5 minutes before the post was $61.8K to $64.3K.

The X posts were picked by a search for posts with numbers in them, and the Telegram channels are the six the agent follows, so neither set is a random sample. Most 24-hour follow-ups so far are for the X posts and the first Telegram day; the rest fall due over the next day. The ledger in `ledger/` holds every receipt, so each figure above can be recounted.

## Quick start

Needs Rust 1.85 or newer, a Coingecko pro API key and an Anthropic API key.

```sh
git clone https://github.com/WolfurX/struk && cd struk
cp .env.example .env        # fill in the two keys
set -a; . ./.env; set +a
cargo build --release
cargo test                  # 24 tests, no network: they run on recorded Coingecko responses
```

Check one market cap claim without Claude (token address, post time as Unix seconds, claimed cap in dollars):

```sh
./target/release/struk check FQftUUDNGYaBxMsnF4EABxpFiePrhzKRzYcQVauB8C5m 1796309008 1400000
```

Open the ledger with the paste form:

```sh
./target/release/struk serve            # http://127.0.0.1:8795
```

Run the agent (one round with `--once`, or leave it running):

```sh
./target/release/struk keygen           # keypair that pays for fingerprints; fund it on devnet at faucet.solana.com
./target/release/struk run --channels kolsignal --interval 300 --max-new 3 --site site
```

Each round it reads new posts from the channels and from `inbox/*.json`, checks them, records the follow-ups that are due, writes the fingerprints that are missing and regenerates the static pages in `site/`. A failure on one post is logged and the round goes on.

Other commands: `struk bot`, `struk post <post.json>`, `struk follow`, `struk anchor`, `struk verify <receipt id>`, `struk site <dir>`, `struk read <post.json>`. A post file is `{"url": "...", "author": "...", "posted_at": "2026-12-03T14:43:28Z", "text": "..."}`.

## How Coingecko API is used

Every figure struk shows comes from the Coingecko pro API's onchain endpoints (Solana network). Each receipt lists the calls it made, with the time each was answered.

| Endpoint | What it feeds |
|---|---|
| `/onchain/networks/solana/tokens/{address}?include=top_pools` | Supply (for fully diluted value), pool reserve (the liquidity check), the token's top pool |
| `/onchain/networks/solana/tokens/{address}/ohlcv/minute?before_timestamp=` | The price range in the 5 minutes before the post (market cap check), the value at the post, and every follow-up price |
| `/onchain/networks/solana/tokens/{address}/ohlcv/hour?before_timestamp=` | Volume over the 24 hours before the post |
| `/onchain/networks/solana/tokens/{address}/info` | Holder count, mint and freeze authority |
| `/onchain/networks/solana/tokens/{address}/top_holders` | Top 10 share with the pool's own account left out |
| `/onchain/search/pools?query={symbol}&network=solana` | Other tokens trading under the same symbol |

The candle history is what makes the product possible: a claim can be checked against the minute it was made, hours or days later, and the same call answers "what happened next".

Most long-tail tokens have no `market_cap_usd` on Coingecko, so struk compares a stated market cap with fully diluted value (total supply times price) and says so on the receipt.

## How Solana is used

- **The subject.** Every token struk checks is a Solana token, resolved by its mint address, with its pools, holders and authorities read from Solana onchain data through Coingecko.
- **The proof.** Each receipt's SHA-256 is written to Solana as a memo transaction (`struk:v1:<sha256>`, SPL Memo program). The transaction is built and signed in `src/anchor.rs` without an SDK: one signer, one instruction. Follow-ups and the anchor itself sit outside the hashed part of the file, so a receipt cannot be changed after the fact without the hash on chain giving it away.
- **The check.** `struk verify <id>` recomputes the hash from the stored receipt, fetches the transaction from an RPC node and confirms the memo holds that hash.

Fingerprints go to devnet by default. `STRUK_CLUSTER=mainnet-beta` with a funded keypair writes them to mainnet; a memo costs the base fee of 5,000 lamports.

## Why the answers can be trusted

- **The model only points; code decides.** Claude's one job is to say which run of the post states which figure. A claim survives only if its quote is in the post and the figure parses out of the quote (`src/read.rs`, `ground`). Verdicts are arithmetic on Coingecko responses (`src/check.rs`).
- **No figure without a source.** Receipts carry the API paths and answer times. Tests run on recorded responses in `fixtures/`.
- **Late data is not passed off as data from the post's minute.** A figure that can only be read at check time gets no verdict when the check is more than 15 minutes after the post; the receipt shows the figure and how late it is. One exception: an authority that still exists now also existed at the post, so "mint authority revoked" is contradicted at any lag.
- **Receipts do not change.** See the Solana section.

## The verdict rule

For a stated market cap, the observed range is supply times the low and the high of the minute candles that opened within 359 seconds before the post (the post's own minute and the five before it). These tokens move tens of percent a minute and posts are written a little before they are sent, so a single closing price would be too strict. If no trade falls in the window, the last trade before it sets the price.

- `matches`: within 15% outside the range
- `off`: within 2x
- `far_off`: beyond 2x
- `unverifiable`: no supply, or no trade at or before the post

The other numeric kinds use the same 15% and 2x bands around the single figure observed.

## How well the reading step works

The 25 sampled posts were labelled by hand for four kinds of claim (48 figures). With `claude-opus-5-5` the reading step returned 47 of 48 on the first pass and 48 of 48 after one wording change to the instruction (a post saying "Entry: 14k mcap" states the current cap). It also returned 2 market cap figures the labels had left out, both stated in the posts. `claude-haiku-5-5` scored 47 of 48 on the first pass at about a fortieth of the cost. This sample was used to tune the wording, so it is not a held-out test.

## Limits

- Fully diluted value stands in for market cap.
- Liquidity, holders and top 10 share cannot be read back in time; they are judged only on fresh posts.
- Volume is the top pool's, not the token's across all pools.
- A post without a contract address is skipped. struk does not guess a token from a ticker.
- The Telegram feed reads only what a channel shows on its public preview page, and skips messages marked edited, since their text no longer belongs to their timestamp.
- The post-minute candle can include trades from the seconds after the post.
- A token is priced from its most liquid pool on Coingecko, through the token's own candle endpoint. A response priced for any other token is refused.

## Layout

```
src/check.rs    claim kinds and verdicts (no network)
src/read.rs     Claude reading step and the grounding check
src/cg.rs       Coingecko client; keeps every call for the receipt
src/ledger.rs   receipts, fingerprints, follow-ups
src/anchor.rs   Solana memo transaction, built by hand
src/feed.rs     Telegram public preview reader
src/site.rs     ledger and receipt pages
src/bot.rs      Telegram bot
src/limits.rs   per-caller and daily limits
deploy/         the Cloudflare front worker and how the live app is hosted
src/main.rs     commands and the agent loop
fixtures/       recorded Coingecko responses for 25 posts (no post text)
ledger/         every receipt so far
```

## Team

[@wolfur](https://x.com/wolfur)

MIT licence. Data by [Coingecko API](https://www.coingecko.com/en/api).
