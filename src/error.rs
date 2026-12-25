use crate::Transfer;
use serde_json::Value;

/// Nuvion's answer when it refuses or fails a call.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    /// Such as `error_transfer_insufficient_funds`.
    pub kind: String,
    pub message: String,
    /// The fields Nuvion objected to, as it sent them.
    pub validations: Vec<Value>,
    /// The `x-request-id` header, to quote to Nuvion support.
    pub request_id: String,
}

impl ApiError {
    /// 409: the reference was already used. Look a transfer up by its `unique_reference`.
    pub fn is_duplicate(&self) -> bool {
        self.status == 409
    }

    /// 408, 429 or 5xx: Nuvion may or may not have acted.
    pub fn is_outcome_unknown(&self) -> bool {
        retryable(self.status)
    }

    pub(crate) fn new(status: u16, request_id: String, body: &Value) -> Self {
        let text = |key: &str| body.get(key).and_then(Value::as_str);
        let mut message = text("message")
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Nuvion returned HTTP {status}."));
        let validations = body
            .get("validations")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // Name the fields Nuvion objected to: that is what makes a refusal fixable.
        let mut fields = Vec::new();
        for (field, detail) in validations.iter().filter_map(Value::as_object).flatten() {
            let why = ["message", "type"]
                .iter()
                .find_map(|k| detail.get(k).and_then(Value::as_str))
                .unwrap_or("invalid");
            fields.push(format!("{field}: {why}"));
        }
        if !fields.is_empty() {
            message = format!("{message} ({})", fields.join("; "));
        }
        ApiError {
            status,
            kind: text("type").unwrap_or_default().to_owned(),
            message,
            validations,
            request_id,
        }
    }
}

pub(crate) fn retryable(status: u16) -> bool {
    status == 408 || status == 429 || status >= 500
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.status, self.kind, self.message)
    }
}

impl std::error::Error for ApiError {}

/// Every error this crate returns.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("nuvion: {0}")]
    Api(Box<ApiError>),
    /// No answer came back. For a write, Nuvion may have acted: look the record up before sending it again.
    #[error("nuvion: {method} {path} got no answer from Nuvion")]
    Connection {
        method: String,
        path: String,
        #[source]
        source: reqwest::Error,
    },
    /// A bad option or argument. Nothing was sent.
    #[error("nuvion: {0}")]
    Invalid(String),
    /// `transfers().send` could not learn whether the transfer was made. Send again later with the same
    /// `unique_reference`, never a new one.
    #[error("nuvion: could not confirm the transfer {unique_reference}. Send it again later with the same unique_reference, never a new one.")]
    OutcomeUnknown {
        unique_reference: String,
        #[source]
        source: Box<Error>,
    },
    /// The `unique_reference` already belongs to a transfer with another account, amount, currency or payment type.
    #[error("nuvion: the unique_reference {} is already used by a different transfer", .0.unique_reference)]
    ReferenceConflict(Box<Transfer>),
    /// A webhook failed verification.
    #[error("nuvion: {0}")]
    Signature(&'static str),
}

impl Error {
    /// The API error, if Nuvion answered with one.
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }
}
