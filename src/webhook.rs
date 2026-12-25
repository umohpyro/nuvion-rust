use crate::{AccountResult, Client, EntityResult, Error, FundingSession, Transfer};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::Value;
use sha2::Sha256;
use std::time::{Duration, SystemTime};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// A verified webhook body.
#[derive(Debug, Clone, Deserialize)]
pub struct Event {
    /// `<group>.<name>`, such as `inflows.completed`.
    pub event: String,
    #[serde(default)]
    pub data: Value,
}

/// The default is right for a live receiver: five minutes either side of now.
#[derive(Debug, Clone, Copy)]
pub struct VerifyOptions {
    /// How old or far ahead the timestamp may be. `None` skips the check.
    pub tolerance: Option<Duration>,
    /// The time to compare with. `None` means now.
    pub now: Option<SystemTime>,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        VerifyOptions {
            tolerance: Some(Duration::from_secs(300)),
            now: None,
        }
    }
}

/// Checks that a webhook came from Nuvion and returns its body. `timestamp` and `signature` are the
/// `x-nuvion-event-timestamp` and `x-nuvion-event-signature` headers, exactly as received.
///
/// Pass the raw body, never re-encoded JSON. A valid signature proves who sent the event, not that it is current:
/// fetch the record before acting.
pub fn verify_webhook(
    raw_body: &[u8],
    timestamp: &str,
    signature: &str,
    secret: &str,
    options: VerifyOptions,
) -> Result<Event, Error> {
    if !verify_signature(raw_body, timestamp, signature, secret) {
        return Err(Error::Signature(
            "the signature does not match: wrong secret, or the body was changed",
        ));
    }
    if let Some(tolerance) = options.tolerance {
        let now = OffsetDateTime::from(options.now.unwrap_or_else(SystemTime::now));
        let inside =
            parse_time(timestamp).is_some_and(|sent| (now - sent).unsigned_abs() <= tolerance);
        if !inside {
            return Err(Error::Signature(
                "the event timestamp is outside the allowed window",
            ));
        }
    }
    serde_json::from_slice(raw_body)
        .map_err(|_| Error::Signature("the signed body is not a webhook event"))
}

/// The signature check alone, in constant time: HMAC-SHA256 of `{timestamp}.{raw body}` with the whole secret.
pub fn verify_signature(raw_body: &[u8], timestamp: &str, signature: &str, secret: &str) -> bool {
    // Exactly 64 lowercase hex characters, or it cannot match.
    let hex = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let bytes: Option<Vec<u8>> = signature
        .as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [a, b] => Some(hex(*a)? << 4 | hex(*b)?),
            _ => None,
        })
        .collect();
    let Some(given) = bytes.filter(|b| b.len() == 32) else {
        return false;
    };
    if secret.is_empty() || timestamp.is_empty() {
        return false;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    mac.verify_slice(&given).is_ok()
}

fn parse_time(value: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value.trim(), &Rfc3339).ok()
}

/// Nuvion's current record for an event.
#[derive(Debug)]
#[non_exhaustive]
pub enum EventRecord {
    Transfer(Transfer),
    FundingSession(FundingSession),
    Account(AccountResult),
    AccountDetails(crate::FetchedAccountDetails),
    Entity(EntityResult),
}

impl Client {
    /// Fetches the record a verified event is about. A signature proves who sent an event, not that it is current or
    /// that it is for you, so act on this record rather than the event body.
    pub async fn retrieve_event_record(&self, event: &Event) -> Result<EventRecord, Error> {
        let group = event.event.split('.').next().unwrap_or_default();
        let mut data = &event.data;
        // accounts.created and account_details.created nest the record one level down. Transfer events also carry
        // an `account` summary, so the unwrap is only for these two groups.
        let nested = match group {
            "accounts" => data.get("account"),
            "account_details" => data.get("account_details"),
            _ => None,
        };
        if let Some(inner) = nested.filter(|v| v.is_object()) {
            data = inner;
        }
        let text = |key: &str| {
            data.get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        };
        let session = text("funding_session_id").filter(|_| group == "funding_sessions");
        let Some(id) = session.or_else(|| text("id")) else {
            return Err(Error::Invalid(format!(
                "the {} event carries no record id (a test event carries only webhook_id)",
                event.event
            )));
        };
        let entity = text("entity_id").filter(|_| group != "entities");
        let query: Vec<(&str, &str)> = entity.map(|e| ("entity_id", e)).into_iter().collect();
        Ok(match group {
            "inflows" | "outflows" => {
                EventRecord::Transfer(self.transfers().get(id, &query).await?)
            }
            "funding_sessions" => {
                EventRecord::FundingSession(self.funding_sessions().get(id, &query).await?)
            }
            "accounts" => EventRecord::Account(self.accounts().get(id, &query).await?),
            "account_details" => {
                EventRecord::AccountDetails(self.account_details().get(id, &query).await?)
            }
            "entities" => EventRecord::Entity(self.entities().get(id).await?),
            _ => {
                return Err(Error::Invalid(format!(
                    "this release cannot fetch the record of a {} event",
                    event.event
                )))
            }
        })
    }
}
