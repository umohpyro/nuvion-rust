//! Unofficial client for the Nuvion API (<https://docs.nuvion.co>).
//!
//! ```no_run
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let client = nuvion::Client::new(std::env::var("NUVION_API_KEY")?, nuvion::Environment::Sandbox)?;
//! let mut pages = client.accounts().all(&[]);
//! while let Some(page) = pages.next_page().await? {
//!     for account in page {
//!         println!("{} {}", account.currency, account.balance.available); // smallest unit
//!     }
//! }
//! # Ok(())
//! # }
//! ```

mod client;
mod error;
mod resources;
mod types;
mod webhook;

pub use client::{Client, ClientBuilder, Environment, Method, Pages, Query};
pub use error::{ApiError, Error};
pub use resources::*;
pub use types::*;
pub use webhook::{verify_signature, verify_webhook, Event, EventRecord, VerifyOptions};

#[cfg(test)]
mod tests;
