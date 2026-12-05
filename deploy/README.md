# Running struk as a service

The live app is one small Linux box and a Cloudflare Pages project in front of it.

- **Box:** the release binary at `/opt/struk/struk` (root-owned), state in `/var/lib/struk` (the ledger), secrets in `/etc/struk/env` (root, 0600) and the anchor keypair in `/etc/struk/anchor.json`. Three systemd units run the same binary as an unprivileged user: `struk serve 0.0.0.0:8080` (web), `struk run --channels ...` (agent), `struk bot` (Telegram). The firewall admits port 8080 from Cloudflare's ranges only.
- **Front:** `_worker.js` (Pages advanced mode) forwards every request to the origin with a shared key (`STRUK_ORIGIN_KEY` on the box, `ORIGIN_KEY` on Pages) and the caller's address, and falls back to the static snapshot from `struk site` when the origin is down.
- **Spending limits:** `STRUK_DAILY_CAP` receipts a day in total (form, bot and agent together, counted from the ledger), at most `STRUK_AGENT_DAILY` a day and `STRUK_AGENT_HOURLY` an hour of them for the agent, and five checks per caller in ten minutes. Links sent in by visitors are filed as `telegram_link` and do not use the agent's share.
- **Solana:** fingerprints go to `STRUK_CLUSTER` (devnet unless set), paid by `/etc/struk/anchor.json`; at most 40 receipts and every day digest per round, newest first. Mint accounts are read from `SOLANA_MAINNET_RPC` (the public mainnet node unless set).
- **Memory:** the server keeps small summaries for 30 s and opens one receipt at a time (about 8 MB at 3,000 receipts); the units run with `MALLOC_ARENA_MAX=2`.
- **What is listed:** posts struk read from Telegram itself, posts forwarded to the bot from a public channel, and files the operator put in. Text pasted by a visitor gets a receipt page of its own and stays off the ledger, since anyone can type any handle.
