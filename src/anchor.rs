//! Writes a receipt's fingerprint to Solana as a memo transaction, so anyone can see the receipt
//! existed, unchanged, at that slot. The transaction is built by hand: one signer, the memo
//! program, one instruction.

use std::{fs, io::Read, os::unix::fs::OpenOptionsExt, path::PathBuf};

use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};

const MEMO_PROGRAM: &str = "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr";

/// `STRUK_CLUSTER` (`devnet` unless set) and the RPC URL for it (`SOLANA_RPC_URL` overrides).
pub fn cluster() -> (String, String) {
    let cluster = std::env::var("STRUK_CLUSTER").unwrap_or_else(|_| "devnet".to_string());
    let url = std::env::var("SOLANA_RPC_URL").unwrap_or_else(|_| format!("https://api.{cluster}.solana.com"));
    (cluster, url)
}

pub fn memo_text(hash: &str) -> String {
    format!("struk:v1:{hash}")
}

pub struct Keypair(SigningKey);

impl Keypair {
    fn path() -> PathBuf {
        match std::env::var("STRUK_KEYPAIR") {
            Ok(path) => PathBuf::from(path),
            Err(_) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/struk/anchor.json"),
        }
    }

    /// Loads the anchor keypair (the 64-number JSON list the Solana CLI writes).
    pub fn load() -> Result<Self, String> {
        let path = Self::path();
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e} (run `struk keygen` first)", path.display()))?;
        let bytes: Vec<u8> = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let secret: [u8; 32] = bytes.get(..32).and_then(|b| b.try_into().ok()).ok_or("keypair file is too short")?;
        Ok(Keypair(SigningKey::from_bytes(&secret)))
    }

    /// Creates the anchor keypair, readable by the owner only. Refuses to replace one.
    pub fn create() -> Result<Self, String> {
        let path = Self::path();
        let mut secret = [0u8; 32];
        fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut secret)).map_err(|e| format!("/dev/urandom: {e}"))?;
        let key = SigningKey::from_bytes(&secret);
        let bytes: Vec<u8> = secret.iter().chain(key.verifying_key().as_bytes()).copied().collect();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::to_writer(&mut file, &bytes).map_err(|e| e.to_string())?;
        Ok(Keypair(key))
    }

    pub fn address(&self) -> String {
        bs58::encode(self.0.verifying_key().as_bytes()).into_string()
    }
}

pub fn rpc(url: &str, method: &str, params: Value) -> Result<Value, String> {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    // Public RPC nodes answer 429 under light load; wait and ask again a few times.
    let mut tries = 0;
    let mut response = loop {
        match crate::cg::agent().post(url).send_json(&body) {
            Ok(response) => break response,
            Err(ureq::Error::StatusCode(429)) if tries < 4 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_secs(2 * tries));
            }
            Err(e) => return Err(format!("{method}: {e}")),
        }
    };
    let answer: Value = response.body_mut().read_json().map_err(|e| format!("{method}: {e}"))?;
    match answer.get("error") {
        Some(error) => Err(format!("{method}: {error}")),
        None => Ok(answer["result"].clone()),
    }
}

pub fn balance(url: &str, address: &str) -> Result<u64, String> {
    rpc(url, "getBalance", json!([address]))?["value"].as_u64().ok_or_else(|| "getBalance: no value".to_string())
}

/// Solana's compact length prefix.
fn short_len(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The unsigned message of a transaction that carries `memo` and nothing else.
pub fn memo_message(payer: &[u8; 32], blockhash: &[u8; 32], memo: &str) -> Vec<u8> {
    let program: [u8; 32] = bs58::decode(MEMO_PROGRAM).into_vec().ok().and_then(|v| v.try_into().ok()).expect("memo program id");
    // Header: one signer, no read-only signers, one read-only non-signer (the program).
    let mut message = vec![1, 0, 1, 2];
    message.extend_from_slice(payer);
    message.extend_from_slice(&program);
    message.extend_from_slice(blockhash);
    // One instruction: program at index 1, no accounts, the memo as data.
    message.extend_from_slice(&[1, 1, 0]);
    short_len(memo.len(), &mut message);
    message.extend_from_slice(memo.as_bytes());
    message
}

/// Sends a memo transaction and returns its signature.
pub fn send_memo(url: &str, keypair: &Keypair, memo: &str) -> Result<String, String> {
    let latest = rpc(url, "getLatestBlockhash", json!([{"commitment": "confirmed"}]))?;
    let blockhash: [u8; 32] = latest["value"]["blockhash"]
        .as_str()
        .and_then(|b| bs58::decode(b).into_vec().ok())
        .and_then(|v| v.try_into().ok())
        .ok_or("getLatestBlockhash: no blockhash")?;
    let message = memo_message(keypair.0.verifying_key().as_bytes(), &blockhash, memo);
    let mut transaction = vec![1];
    transaction.extend_from_slice(&keypair.0.sign(&message).to_bytes());
    transaction.extend_from_slice(&message);
    let encoded = base64::engine::general_purpose::STANDARD.encode(transaction);
    let signature = rpc(url, "sendTransaction", json!([encoded, {"encoding": "base64", "preflightCommitment": "confirmed"}]))?;
    signature.as_str().map(str::to_string).ok_or_else(|| "sendTransaction: no signature".to_string())
}

/// The log lines of a confirmed transaction, or `None` while the cluster does not have it.
pub fn transaction_logs(url: &str, signature: &str) -> Result<Option<(u64, Vec<String>)>, String> {
    let tx = rpc(url, "getTransaction", json!([signature, {"encoding": "json", "commitment": "confirmed", "maxSupportedTransactionVersion": 0}]))?;
    if tx.is_null() || !tx["meta"]["err"].is_null() {
        return Ok(None);
    }
    let logs = tx["meta"]["logMessages"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(str::to_string)).collect();
    Ok(Some((tx["slot"].as_u64().unwrap_or(0), logs)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_lengths_match_the_wire_format() {
        // Values from the Solana docs' compact-u16 table.
        for (n, bytes) in [(0usize, vec![0u8]), (127, vec![0x7f]), (128, vec![0x80, 0x01]), (16_384, vec![0x80, 0x80, 0x01])] {
            let mut out = Vec::new();
            short_len(n, &mut out);
            assert_eq!(out, bytes, "{n}");
        }
    }

    #[test]
    fn memo_message_layout() {
        let memo = memo_text(&"ab".repeat(32));
        assert_eq!(memo.len(), 73);
        let message = memo_message(&[7; 32], &[9; 32], &memo);
        assert_eq!(message.len(), 4 + 32 + 32 + 32 + 3 + 1 + 73);
        assert_eq!(&message[..4], &[1, 0, 1, 2]);
        assert_eq!(&message[4..36], &[7; 32]);
        assert_eq!(&message[68..100], &[9; 32]);
        assert_eq!(&message[100..104], &[1, 1, 0, 73]);
        assert_eq!(&message[104..], memo.as_bytes());
    }
}
