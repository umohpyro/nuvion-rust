//! Records list the fields the SDK and its callers rely on. Nuvion sends more: to read them, use
//! [`crate::Client::request`] with your own type. Amounts are integers in the smallest currency unit, times are Unix
//! milliseconds.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Reads a JSON `null` as the default, as an absent field is.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

macro_rules! records {
    ($($(#[$doc:meta])* $name:ident { $($(#[$fdoc:meta])* $field:ident: $kind:ty),* $(,)? })*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Default, Deserialize)]
        #[serde(default)]
        #[non_exhaustive]
        pub struct $name { $($(#[$fdoc])* #[serde(deserialize_with = "nullable")] pub $field: $kind,)* }
    )*};
}

/// Request bodies: build one with `..Default::default()`; fields left `None` are not sent.
macro_rules! params {
    ($($(#[$doc:meta])* $name:ident {
        $($(#[$rdoc:meta])* $req:ident: $rkind:ty,)* ;
        $($(#[$odoc:meta])* $opt:ident: $okind:ty,)*
    })*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Default, Serialize)]
        pub struct $name {
            $($(#[$rdoc])* pub $req: $rkind,)*
            $($(#[$odoc])* #[serde(skip_serializing_if = "Option::is_none")] pub $opt: Option<$okind>,)*
        }
    )*};
}

records! {
    Balance { available: i64, current: i64 }
    Account {
        id: String, entity_id: String, r#type: String, currency: String, display_name: String, nuvion_ban: String,
        status: String, balance: Balance, created: i64, updated: i64,
    }
    /// The answer to `accounts().create` and `get`.
    AccountResult { account: Account, entity: Value, account_details: Value }
    Statement {
        account_id: String, account_currency: String, period: Value, balances: Value, transactions: Vec<Value>,
        pagination: Pagination,
    }
    Pagination { has_next: bool, has_previous: bool, limit: u32, next_cursor: String, previous_cursor: String }
    Meta { pagination: Pagination }
    AccountDetails {
        id: String, account_id: String, entity_id: String, status: String, currency: String, account_number: String,
        beneficiary_name: String,
    }
    CreatedAccountDetails { account_details: AccountDetails }
    FetchedAccountDetails { account_detail: AccountDetails }
    Counterparty { r#type: String, id: String, entity_id: String, nickname: String, status: String, profile: Value }
    PaymentDetail {
        id: String, payment_method: String, currency: String, counterparty_id: String, account_holder_name: String,
    }
    QuoteState { status: String, expires_at: i64, valid_for: i64 }
    FxQuote { id: String, from: String, to: String, amount_from: i64, amount_to: i64, rate: f64, quote: QuoteState }
    Transfer {
        r#type: String, id: String, amount: i64, currency: String, unique_reference: String, account_id: String, entity_id: String,
        /// Such as `new`, `pending`, `successful`, `failed`.
        status: String, status_reason: String, payment_type: String, narration: String, created: i64, updated: i64,
    }
    FundingSession {
        id: String, status: String, amount: i64, currency: String, account_id: String, unique_reference: String,
        checkout_url: String, created: i64, updated: i64,
    }
    Entity { r#type: String, id: String, name: String, status: String, parent_entity: String }
    /// The answer to `entities().get`.
    EntityResult { entity: Entity, person: Value, business: Value }
    Webhook {
        id: String, entity_id: String, url: String, status: String, description: String, enabled_events: Value,
        /// Only in the answer to `create`. Store it: Nuvion never shows it again.
        secret: String,
    }
    WebhookLog { id: String, event_id: String, entity_webhook_id: String, url: String, request: Value, response: Value }
    BankCode { bank_name: String, bank_code: String, swift_bic: String }
    Rfi {
        r#type: String, id: String, entity_id: String, status: String, category: String, description: String, resource_type: String,
        resource_id: String,
    }
}

/// One page of a list.
#[derive(Debug, Clone, Default, Deserialize)]
#[non_exhaustive]
pub struct Page<T> {
    #[serde(default = "Vec::new")]
    pub data: Vec<T>,
    #[serde(default)]
    pub meta: Meta,
}

params! {
    AccountParams {
        ;
        entity_id: String,
        /// Such as `checking`.
        r#type: String, currency: String, display_name: String, status: String, meta: Value, config: Value,
    }
    AccountDetailsParams {
        account_id: String, ;
        entity_id: String, asset_type: String, chain: String,
    }
    CounterpartyParams {
        ;
        entity_id: String,
        /// `individual` or `business`.
        r#type: String, nickname: String, profile: Value, meta: Value,
    }
    PaymentDetailParams {
        ;
        entity_id: String,
        /// `bank-transfer`, `momo-transfer`, `stablecoin-transfer`, `book-transfer` or `wallet-transfer`.
        payment_method: String, currency: String, account_holder_name: String, counterparty_id: String,
        country: String, scheme: String, account_number: String, sort_code: String, iban: String, bank_code: String,
        bank_name: String, phone_number: String, wallet_address: String, blockchain_network: String,
        wallet_identifier: String, wallet_identifier_type: String,
    }
    /// Send one of `amount_from` or `amount_to`.
    FxQuoteParams {
        from_currency: String, to_currency: String, ;
        entity_id: String, amount_from: i64, amount_to: i64, account_id: String,
    }
    TransferParams {
        account_id: String,
        amount: i64,
        currency: String,
        /// `bank-transfer`, `momo-transfer`, `stablecoin-transfer`, `book-transfer` or `wallet-transfer`.
        payment_type: String,
        /// At most 100 characters. The only idempotency control: a reused one returns 409.
        unique_reference: String, ;
        entity_id: String, counterparty_id: String, payment_detail_id: String, narration: String, fx_quote_id: String,
        meta: Value,
    }
    FundingSessionParams {
        account_id: String, amount: i64, unique_reference: String, ;
        entity_id: String,
        /// `open-banking`, `momo`, `interac` or `crypto`.
        funding_type: String, currency: String, country_code: String, redirect_url: String, narration: String,
        meta: Value,
    }
    WebhookParams {
        ;
        entity_id: String, url: String, expires_in: i64, enabled_events: Value, description: String,
    }
}
