//! Reads a token's mint account straight from Solana, so a receipt's supply and the mint and
//! freeze authorities rest on the chain itself, at a named slot, and not only on an index.

use serde_json::{Value, json};

const TOKEN: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
const TOKEN_2022: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// The RPC node for token data: `SOLANA_MAINNET_RPC`, else the public mainnet endpoint. Tokens
/// live on mainnet whatever cluster the fingerprints go to.
pub fn mainnet_rpc() -> String {
    std::env::var("SOLANA_MAINNET_RPC").unwrap_or_else(|_| "https://api.mainnet-beta.solana.com".to_string())
}

/// The fields of an SPL mint account (the first 82 bytes, the same in Token and Token-2022):
/// supply in base units, decimals, mint authority, freeze authority.
pub fn parse_mint(data: &[u8]) -> Option<(u64, u8, Option<[u8; 32]>, Option<[u8; 32]>)> {
    let option_key = |at: usize| -> Option<Option<[u8; 32]>> {
        match u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) {
            0 => Some(None),
            1 => Some(Some(data.get(at + 4..at + 36)?.try_into().ok()?)),
            _ => None,
        }
    };
    let supply = u64::from_le_bytes(data.get(36..44)?.try_into().ok()?);
    let decimals = *data.get(44)?;
    // is_initialized
    if *data.get(45)? != 1 {
        return None;
    }
    Some((supply, decimals, option_key(0)?, option_key(46)?))
}

/// The mint account of `mint` as the receipt records it, or an error.
pub fn read_mint(url: &str, mint: &str) -> Result<Value, String> {
    use base64::Engine;
    let answer = crate::anchor::rpc(url, "getAccountInfo", json!([mint, {"encoding": "base64", "commitment": "confirmed"}]))?;
    let account = &answer["value"];
    let program = account["owner"].as_str().ok_or("getAccountInfo: no such account")?;
    if program != TOKEN && program != TOKEN_2022 {
        return Err(format!("{mint} is not a token mint (owner {program})"));
    }
    let data = account["data"][0]
        .as_str()
        .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok())
        .ok_or("getAccountInfo: unreadable data")?;
    let (supply, decimals, mint_authority, freeze_authority) = parse_mint(&data).ok_or("getAccountInfo: not an initialized mint")?;
    let key = |k: Option<[u8; 32]>| k.map(|k| bs58::encode(k).into_string());
    Ok(json!({
        "slot": answer["context"]["slot"],
        "program": if program == TOKEN { "token" } else { "token-2022" },
        "supply": supply as f64 / 10f64.powi(decimals as i32),
        "decimals": decimals,
        "mint_authority": key(mint_authority),
        "freeze_authority": key(freeze_authority),
        "read_ts": crate::time::now(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mint_account_reads_its_supply_and_authorities() {
        // Built by hand from the SPL layout: no mint authority, supply 968,048,532.216588 at 6
        // decimals (the QI mint on 2026-12-05), initialized, a freeze authority of 32 bytes of 7.
        let mut data = vec![0u8; 82];
        data[36..44].copy_from_slice(&968_048_532_216_588u64.to_le_bytes());
        data[44] = 6;
        data[45] = 1;
        data[46..50].copy_from_slice(&1u32.to_le_bytes());
        data[50..82].copy_from_slice(&[7; 32]);
        assert_eq!(parse_mint(&data), Some((968_048_532_216_588, 6, None, Some([7; 32]))));
        // Uninitialized, short, or a bad option tag: not a mint.
        data[45] = 0;
        assert_eq!(parse_mint(&data), None);
        assert_eq!(parse_mint(&data[..60]), None);
        data[45] = 1;
        data[0] = 9;
        assert_eq!(parse_mint(&data), None);
    }
}
