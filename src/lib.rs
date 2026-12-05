//! struk checks the numbers in a token pitch against Coingecko data at the minute it was posted,
//! keeps a receipt, writes its fingerprint to Solana and looks at the price again later.

pub mod anchor;
pub mod cg;
pub mod chain;
pub mod check;
pub mod feed;
pub mod ledger;
pub mod limits;
pub mod bot;
pub mod read;
pub mod site;
pub mod time;
