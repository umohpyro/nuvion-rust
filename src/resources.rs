//! The API's resources. `query` holds filters and may be `&[]`. Pass `entity_id` in it (or on a params struct) to act
//! for a direct child entity.

use crate::client::{Client, Method, Pages, Query};
use crate::error::Error;
use crate::types::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

/// Makes a value safe for a URL path: required, and encoded so it cannot change the path.
fn id(value: &str) -> Result<String, Error> {
    if value.is_empty() || value == "." || value == ".." {
        return Err(Error::Invalid("an id is required".to_owned()));
    }
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(out)
}

/// `prefix/{id}suffix`.
fn at(prefix: &str, value: &str, suffix: &str) -> Result<String, Error> {
    Ok(format!("{prefix}/{}{suffix}", id(value)?))
}

impl Client {
    async fn get<T: DeserializeOwned>(&self, path: &str, query: Query<'_>) -> Result<T, Error> {
        self.request(Method::GET, path, query, None).await
    }

    /// Sends a write. A `Value::Null` body is not sent.
    async fn write<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, Error> {
        let body = serde_json::to_value(body)
            .map_err(|e| Error::Invalid(format!("cannot encode the body: {e}")))?;
        let body = Some(&body).filter(|b| !b.is_null());
        self.request(method, path, &[], body).await
    }
}

macro_rules! resources {
    ($($(#[$doc:meta])* $name:ident => $accessor:ident)*) => {
        $(
            $(#[$doc])*
            pub struct $name<'a>(&'a Client);
        )*
        impl Client {
            $(pub fn $accessor(&self) -> $name<'_> { $name(self) })*
        }
    };
}

resources! {
    /// Accounts and their balances.
    Accounts => accounts
    /// The bank coordinates (or wallet address) of accounts. Each account holds one set, bound for good.
    AccountDetailsResource => account_details
    /// The people and businesses an entity pays. Creating one is not deduplicated by Nuvion.
    Counterparties => counterparties
    /// Where a counterparty is paid.
    PaymentDetails => payment_details
    /// A rate held for a short time, to pass to a transfer as `fx_quote_id`.
    FxQuotes => fx_quotes
    /// Money out of (and, for reading, into) the entity's accounts.
    Transfers => transfers
    /// Collect money into an account. A create is never retried.
    FundingSessions => funding_sessions
    /// The entity behind the key, and the child entities it created.
    Entities => entities
    /// The banks of a country.
    BankCodes => bank_codes
    /// Requests for information Nuvion needs before it can continue.
    Rfis => rfis
    /// KYC files.
    Documents => documents
    /// Cards. Their answers can hold a card number and CVV: never log or store them.
    Cards => cards
    /// Funds just-in-time card transactions. Beta, sandbox only.
    CardFundingAccount => card_funding_account
    /// The categories a business can have.
    BusinessCategories => business_categories
    /// Webhook endpoints and their delivery logs. To check an incoming event, use [`crate::verify_webhook`].
    Webhooks => webhooks
}

impl Accounts<'_> {
    pub async fn create(&self, params: &AccountParams) -> Result<AccountResult, Error> {
        self.0.write(Method::POST, "/accounts", params).await
    }

    pub async fn get(&self, account_id: &str, query: Query<'_>) -> Result<AccountResult, Error> {
        self.0.get(&at("/accounts", account_id, "")?, query).await
    }

    pub async fn list(&self, query: Query<'_>) -> Result<Page<Account>, Error> {
        self.0.get("/accounts", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Account> {
        Pages::new(self.0, Ok("/accounts".to_owned()), query)
    }

    /// Nuvion answers with the account as it was before the change: `get` it to read the new values.
    pub async fn update(&self, account_id: &str, params: &AccountParams) -> Result<Value, Error> {
        let path = at("/accounts", account_id, "")?;
        self.0.write(Method::PATCH, &path, params).await
    }

    /// One month, or a range within one month.
    pub async fn statements(&self, account_id: &str, query: Query<'_>) -> Result<Statement, Error> {
        let path = at("/accounts", account_id, "/statements")?;
        self.0.get(&path, query).await
    }

    /// The balance must be zero. `entity_id` goes in the body: Nuvion ignores it in the query on a DELETE.
    pub async fn delete(&self, account_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/accounts", account_id, "")?;
        self.0.write(Method::DELETE, &path, body).await
    }
}

impl AccountDetailsResource<'_> {
    pub async fn create(
        &self,
        params: &AccountDetailsParams,
    ) -> Result<CreatedAccountDetails, Error> {
        self.0.write(Method::POST, "/account-details", params).await
    }

    pub async fn get(
        &self,
        details_id: &str,
        query: Query<'_>,
    ) -> Result<FetchedAccountDetails, Error> {
        let path = at("/account-details", details_id, "")?;
        self.0.get(&path, query).await
    }

    /// One page. This list sends no next cursor: use `limit` (up to 100) or `account_id`.
    pub async fn list(&self, query: Query<'_>) -> Result<Page<AccountDetails>, Error> {
        self.0.get("/account-details", query).await
    }
}

impl Counterparties<'_> {
    pub async fn create(&self, params: &CounterpartyParams) -> Result<Counterparty, Error> {
        self.0.write(Method::POST, "/counterparties", params).await
    }

    pub async fn get(&self, party_id: &str, query: Query<'_>) -> Result<Counterparty, Error> {
        self.0
            .get(&at("/counterparties", party_id, "")?, query)
            .await
    }

    pub async fn list(&self, query: Query<'_>) -> Result<Page<Counterparty>, Error> {
        self.0.get("/counterparties", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Counterparty> {
        Pages::new(self.0, Ok("/counterparties".to_owned()), query)
    }

    pub async fn update(
        &self,
        party_id: &str,
        params: &CounterpartyParams,
    ) -> Result<Counterparty, Error> {
        let path = at("/counterparties", party_id, "")?;
        self.0.write(Method::PATCH, &path, params).await
    }

    /// Cannot be undone through the API. Nuvion still accepts transfers to an inactive counterparty.
    pub async fn deactivate(&self, party_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/counterparties", party_id, "/deactivate")?;
        self.0.write(Method::POST, &path, body).await
    }

    /// Oldest first.
    pub async fn payment_details(
        &self,
        party_id: &str,
        query: Query<'_>,
    ) -> Result<Page<PaymentDetail>, Error> {
        let path = at("/counterparties", party_id, "/payment-details")?;
        self.0.get(&path, query).await
    }

    pub fn all_payment_details(&self, party_id: &str, query: Query<'_>) -> Pages<PaymentDetail> {
        let path = at("/counterparties", party_id, "/payment-details");
        Pages::new(self.0, path, query)
    }
}

impl PaymentDetails<'_> {
    pub async fn create(&self, params: &PaymentDetailParams) -> Result<PaymentDetail, Error> {
        self.0.write(Method::POST, "/payment-details", params).await
    }

    pub async fn get(&self, detail_id: &str, query: Query<'_>) -> Result<PaymentDetail, Error> {
        self.0
            .get(&at("/payment-details", detail_id, "")?, query)
            .await
    }

    pub async fn update(
        &self,
        detail_id: &str,
        params: &PaymentDetailParams,
    ) -> Result<PaymentDetail, Error> {
        let path = at("/payment-details", detail_id, "")?;
        self.0.write(Method::PATCH, &path, params).await
    }
}

impl FxQuotes<'_> {
    pub async fn create(&self, params: &FxQuoteParams) -> Result<FxQuote, Error> {
        self.0.write(Method::POST, "/fx-quotes", params).await
    }

    pub async fn get(&self, quote_id: &str, query: Query<'_>) -> Result<FxQuote, Error> {
        self.0.get(&at("/fx-quotes", quote_id, "")?, query).await
    }
}

const SEND_ATTEMPTS: u32 = 3;

impl Transfers<'_> {
    /// Sends money. Sent once and never retried. Prefer [`Transfers::send`].
    pub async fn create(&self, params: &TransferParams) -> Result<Transfer, Error> {
        self.0.write(Method::POST, "/transfers", params).await
    }

    /// Also takes the id of an inflow.
    pub async fn get(&self, transfer_id: &str, query: Query<'_>) -> Result<Transfer, Error> {
        self.0
            .get(&at("/transfers", transfer_id, "")?, query)
            .await
    }

    /// Filters include `type` (`inflow`, `outflow`), `status`, `account_id` and `unique_reference`.
    pub async fn list(&self, query: Query<'_>) -> Result<Page<Transfer>, Error> {
        self.0.get("/transfers", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Transfer> {
        Pages::new(self.0, Ok("/transfers".to_owned()), query)
    }

    /// Sends money at most once, and finds out what happened when the answer is lost.
    ///
    /// - No answer, a 408, 429 or 5xx: sends again with the same `unique_reference`, up to 3 times. Nuvion refuses a
    ///   second transfer with a reference it has seen, so this cannot pay twice.
    /// - A 409: returns the transfer that has the reference, if account, amount, currency and payment type match;
    ///   otherwise [`Error::ReferenceConflict`].
    /// - Still no answer: looks the reference up, and otherwise returns [`Error::OutcomeUnknown`].
    /// - Any other error is returned as it came, and nothing was sent.
    ///
    /// The transfer may be one that already failed: check `status`. Save the reference before calling.
    pub async fn send(&self, params: &TransferParams) -> Result<Transfer, Error> {
        if params.unique_reference.is_empty() {
            return Err(Error::Invalid(
                "unique_reference is required: it is what stops a resend from paying twice"
                    .to_owned(),
            ));
        }
        let mut attempt = 1;
        loop {
            let error = match self.create(params).await {
                Ok(t) => return Ok(t),
                Err(e) => e,
            };
            let duplicate = error.api().is_some_and(|e| e.is_duplicate());
            let unknown = matches!(error, Error::Connection { .. })
                || error.api().is_some_and(|e| e.is_outcome_unknown());
            if !duplicate && !unknown {
                return Err(error);
            }
            if unknown && attempt < SEND_ATTEMPTS {
                self.0.wait(attempt, None).await;
                attempt += 1;
                continue;
            }
            return self.settle(params, error, duplicate).await;
        }
    }

    /// Looks the reference up after a create that may have gone through.
    async fn settle(
        &self,
        params: &TransferParams,
        cause: Error,
        duplicate: bool,
    ) -> Result<Transfer, Error> {
        let mut query = vec![
            ("unique_reference", params.unique_reference.as_str()),
            ("limit", "10"),
        ];
        if let Some(entity) = &params.entity_id {
            query.push(("entity_id", entity));
        }
        if let Ok(page) = self.list(&query).await {
            let found = page
                .data
                .into_iter()
                .find(|t| t.unique_reference == params.unique_reference && t.r#type != "inflow");
            if let Some(t) = found {
                let same = t.account_id == params.account_id
                    && t.amount == params.amount
                    && t.currency == params.currency
                    && (t.payment_type.is_empty() || t.payment_type == params.payment_type);
                return if same {
                    Ok(t)
                } else {
                    Err(Error::ReferenceConflict(Box::new(t)))
                };
            }
        }
        if duplicate {
            return Err(cause);
        }
        Err(Error::OutcomeUnknown {
            unique_reference: params.unique_reference.clone(),
            source: Box::new(cause),
        })
    }
}

impl FundingSessions<'_> {
    pub async fn create(&self, params: &FundingSessionParams) -> Result<FundingSession, Error> {
        self.0
            .write(Method::POST, "/funding-sessions", params)
            .await
    }

    pub async fn get(&self, session_id: &str, query: Query<'_>) -> Result<FundingSession, Error> {
        let path = at("/funding-sessions", session_id, "")?;
        self.0.get(&path, query).await
    }

    pub async fn list(&self, query: Query<'_>) -> Result<Page<FundingSession>, Error> {
        self.0.get("/funding-sessions", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<FundingSession> {
        Pages::new(self.0, Ok("/funding-sessions".to_owned()), query)
    }

    /// Interac only. Untested in the sandbox.
    pub async fn update(&self, session_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/funding-sessions", session_id, "")?;
        self.0.write(Method::PATCH, &path, body).await
    }
}

impl Entities<'_> {
    pub async fn get(&self, entity_id: &str) -> Result<EntityResult, Error> {
        self.0.get(&at("/entities", entity_id, "")?, &[]).await
    }

    pub async fn list(&self, query: Query<'_>) -> Result<Page<Entity>, Error> {
        self.0.get("/entities", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Entity> {
        Pages::new(self.0, Ok("/entities".to_owned()), query)
    }

    /// A child individual entity. See the Nuvion reference for the fields.
    pub async fn create_individual(&self, body: &Value) -> Result<Value, Error> {
        self.0
            .write(Method::POST, "/individual-entities", body)
            .await
    }

    pub async fn update_individual(&self, entity_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/individual-entities", entity_id, "")?;
        self.0.write(Method::PATCH, &path, body).await
    }

    /// A child business entity. See the Nuvion reference for the fields.
    pub async fn create_business(&self, body: &Value) -> Result<Value, Error> {
        self.0.write(Method::POST, "/business-entities", body).await
    }

    pub async fn update_business(&self, entity_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/business-entities", entity_id, "")?;
        self.0.write(Method::PATCH, &path, body).await
    }

    /// What is still missing before an entity can be submitted for review.
    pub async fn onboarding_progress(&self, entity_id: &str) -> Result<Value, Error> {
        id(entity_id)?;
        self.0
            .get("/onboarding-progress", &[("entity_id", entity_id)])
            .await
    }

    /// Sends an incomplete entity for KYC or KYB review.
    pub async fn submit_for_review(&self, entity_id: &str) -> Result<Value, Error> {
        id(entity_id)?;
        let body = json!({ "entity_id": entity_id });
        self.0
            .write(Method::POST, "/onboarding-submissions", &body)
            .await
    }
}

impl BankCodes<'_> {
    /// `country` is ISO 3166 alpha-2, such as `NG`.
    pub async fn get(&self, country: &str) -> Result<Vec<BankCode>, Error> {
        self.0.get(&at("/bank-codes", country, "")?, &[]).await
    }
}

impl Rfis<'_> {
    pub async fn get(&self, rfi_id: &str, query: Query<'_>) -> Result<Rfi, Error> {
        self.0.get(&at("/rfis", rfi_id, "")?, query).await
    }

    pub async fn list(&self, query: Query<'_>) -> Result<Page<Rfi>, Error> {
        self.0.get("/rfis", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Rfi> {
        Pages::new(self.0, Ok("/rfis".to_owned()), query)
    }

    /// Answers an open request.
    pub async fn respond(&self, rfi_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/rfis", rfi_id, "")?;
        self.0.write(Method::PATCH, &path, body).await
    }
}

impl Documents<'_> {
    /// `entity_id`, `description`, `file` (base64) and more.
    pub async fn upload(&self, body: &Value) -> Result<Value, Error> {
        self.0.write(Method::POST, "/documents", body).await
    }
}

impl Cards<'_> {
    /// A single-use card. Each call debits a fee and is not idempotent: after a failure, list the cards first.
    pub async fn create_disposable(&self, body: &Value) -> Result<Value, Error> {
        self.0.write(Method::POST, "/disposable-cards", body).await
    }

    /// A reusable card. Fee and retry rules as for `create_disposable`.
    pub async fn create_virtual(&self, body: &Value) -> Result<Value, Error> {
        self.0.write(Method::POST, "/virtual-cards", body).await
    }

    /// `currency` is required in the query.
    pub async fn creation_fee(&self, account_id: &str, query: Query<'_>) -> Result<Value, Error> {
        let path = at("/card-creation-fee", account_id, "")?;
        self.0.get(&path, query).await
    }

    /// Records are under `cards`.
    pub async fn list(&self, query: Query<'_>) -> Result<Value, Error> {
        self.0.get("/cards", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Value> {
        // shortcut: Nuvion's later card pages come back empty, so ask for the most one page holds; more than 100
        // cards need a filter by account_id until that is fixed.
        let mut full: Vec<(&str, &str)> = query.to_vec();
        if !full.iter().any(|(k, _)| *k == "limit") {
            full.push(("limit", "100"));
        }
        Pages::new(self.0, Ok("/cards".to_owned()), &full)
    }

    pub async fn get(&self, card_id: &str, query: Query<'_>) -> Result<Value, Error> {
        self.0
            .get(&at("/card-details", card_id, "")?, query)
            .await
    }

    /// Records are under `payments`.
    pub async fn transactions(&self, card_id: &str, query: Query<'_>) -> Result<Value, Error> {
        let path = at("/card-transactions", card_id, "")?;
        self.0.get(&path, query).await
    }

    pub fn all_transactions(&self, card_id: &str, query: Query<'_>) -> Pages<Value> {
        Pages::new(self.0, at("/card-transactions", card_id, ""), query)
    }

    pub async fn freeze(&self, card_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/card-details", card_id, "/freeze")?;
        self.0.write(Method::PATCH, &path, body).await
    }

    pub async fn unfreeze(&self, card_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/card-details", card_id, "/unfreeze")?;
        self.0.write(Method::PATCH, &path, body).await
    }

    /// Moves the card to another account (`account_id`) of the same entity.
    pub async fn reassign(&self, card_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/cards", card_id, "/account")?;
        self.0.write(Method::PATCH, &path, body).await
    }

    /// Cannot be undone.
    pub async fn delete(&self, card_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/card-details", card_id, "")?;
        self.0.write(Method::DELETE, &path, body).await
    }
}

impl CardFundingAccount<'_> {
    pub async fn create(&self, body: &Value) -> Result<Value, Error> {
        self.0
            .write(Method::POST, "/card-funding-account", body)
            .await
    }

    pub async fn update(&self, account_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/card-funding-account", account_id, "")?;
        self.0.write(Method::PATCH, &path, body).await
    }
}

impl BusinessCategories<'_> {
    /// Every category in one answer (about 80 KB), so cache it.
    pub async fn list(&self, query: Query<'_>) -> Result<Value, Error> {
        self.0.get("/business-categories", query).await
    }
}

impl Webhooks<'_> {
    /// The answer carries `secret` this one time.
    pub async fn create(&self, params: &WebhookParams) -> Result<Webhook, Error> {
        self.0.write(Method::POST, "/entity-webhooks", params).await
    }

    pub async fn get(&self, webhook_id: &str, query: Query<'_>) -> Result<Webhook, Error> {
        let path = at("/entity-webhooks", webhook_id, "")?;
        self.0.get(&path, query).await
    }

    pub async fn list(&self, query: Query<'_>) -> Result<Page<Webhook>, Error> {
        self.0.get("/entity-webhooks", query).await
    }

    pub fn all(&self, query: Query<'_>) -> Pages<Webhook> {
        Pages::new(self.0, Ok("/entity-webhooks".to_owned()), query)
    }

    pub async fn update(&self, webhook_id: &str, params: &WebhookParams) -> Result<Webhook, Error> {
        let path = at("/entity-webhooks", webhook_id, "")?;
        self.0.write(Method::PATCH, &path, params).await
    }

    /// `entity_id` goes in the body: Nuvion ignores it in the query on a DELETE.
    pub async fn delete(&self, webhook_id: &str, body: &Value) -> Result<Value, Error> {
        let path = at("/entity-webhooks", webhook_id, "")?;
        self.0.write(Method::DELETE, &path, body).await
    }

    /// One test delivery: `entity_webhook_id`, `event_group`, `event_name`.
    pub async fn test(&self, body: &Value) -> Result<WebhookLog, Error> {
        self.0.write(Method::POST, "/webhook-tests", body).await
    }

    /// Delivery attempts, newest first.
    pub async fn logs(&self, query: Query<'_>) -> Result<Page<WebhookLog>, Error> {
        self.0.get("/webhook-logs", query).await
    }

    pub fn all_logs(&self, query: Query<'_>) -> Pages<WebhookLog> {
        Pages::new(self.0, Ok("/webhook-logs".to_owned()), query)
    }
}
