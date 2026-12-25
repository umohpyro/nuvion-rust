use crate::error::{retryable, ApiError, Error};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::marker::PhantomData;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use reqwest::Method;

/// Query filters, such as `&[("limit", "50")]`. Pass `entity_id` to act for a direct child entity.
pub type Query<'a> = &'a [(&'a str, &'a str)];

/// Which Nuvion to call. There is no default: both issue keys that start with `nv_live_`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Sandbox,
    Production,
}

impl Environment {
    fn host(self) -> &'static str {
        match self {
            Environment::Sandbox => "https://api.nuvion.dev",
            Environment::Production => "https://api.nuvion.co",
        }
    }
}

/// The Nuvion API client. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    key: String,
    environment: Environment,
    pub(crate) base_url: String,
    api_version: Option<String>,
    read_retries: u32,
    pub(crate) retry_delay: Duration,
    http: reqwest::Client,
}

// The key is left out, so it cannot show in a log.
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "nuvion::Client({:?})", self.environment)
    }
}

/// Options for a [`Client`].
pub struct ClientBuilder {
    key: String,
    environment: Environment,
    api_version: Option<String>,
    timeout: Duration,
    read_retries: u32,
    retry_delay: Duration,
}

fn printable(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic())
}

impl ClientBuilder {
    /// Pins `X-API-Version`, such as `2026-02-06`. Without it, Nuvion uses its latest.
    pub fn api_version(mut self, version: impl Into<String>) -> Self {
        self.api_version = Some(version.into());
        self
    }

    /// How long to wait for each answer. Default 30 seconds.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// How many times a read is tried again. Default 2. Writes are never retried.
    pub fn read_retries(mut self, retries: u32) -> Self {
        self.read_retries = retries;
        self
    }

    /// The first wait between retries, doubled each time. Default 500 ms.
    pub fn retry_delay(mut self, delay: Duration) -> Self {
        self.retry_delay = delay;
        self
    }

    pub fn build(self) -> Result<Client, Error> {
        let invalid = |why: &str| Err(Error::Invalid(why.to_owned()));
        if self.key.is_empty() {
            return invalid("an API key is required: a Nuvion secret key");
        }
        // Nuvion answers 401 to a publishable key; say why before sending it.
        if self.key.contains("_pk_") {
            return invalid("this is a publishable key; the API needs a secret key");
        }
        if !printable(&self.key) {
            return invalid("the API key has spaces or line breaks in it; copy the key again");
        }
        if self.api_version.as_deref().is_some_and(|v| !printable(v)) {
            return invalid("api_version must be a date such as 2026-02-06");
        }
        // A redirect is returned as it is, so the key and a write are never sent anywhere else.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(self.timeout)
            .user_agent(concat!("nuvion-rust/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| Error::Invalid(format!("cannot set up HTTP: {e}")))?;
        Ok(Client {
            key: self.key,
            environment: self.environment,
            base_url: self.environment.host().to_owned(),
            api_version: self.api_version,
            read_retries: self.read_retries,
            retry_delay: self.retry_delay,
            http,
        })
    }
}

impl Client {
    pub fn new(api_key: impl Into<String>, environment: Environment) -> Result<Client, Error> {
        Client::builder(api_key, environment).build()
    }

    pub fn builder(api_key: impl Into<String>, environment: Environment) -> ClientBuilder {
        ClientBuilder {
            key: api_key.into(),
            environment,
            api_version: None,
            timeout: Duration::from_secs(30),
            read_retries: 2,
            retry_delay: Duration::from_millis(500),
        }
    }

    /// Sends one call and reads the response's `data` as `T`. Reaches any endpoint with the same auth, errors and
    /// retry rules as the methods.
    pub async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: Query<'_>,
        body: Option<&Value>,
    ) -> Result<T, Error> {
        if let Some(body) = body {
            check_amounts(body, "", "")?;
        }
        // Writes are sent once: a retried write can move money twice or create a second record.
        let attempts = if method == Method::GET {
            self.read_retries + 1
        } else {
            1
        };
        let mut attempt = 1;
        loop {
            let mut req = self
                .http
                .request(method.clone(), format!("{}{path}", self.base_url))
                .bearer_auth(&self.key)
                .header("Accept", "application/json");
            if !query.is_empty() {
                req = req.query(query);
            }
            if let Some(v) = &self.api_version {
                req = req.header("X-API-Version", v);
            }
            if let Some(body) = body {
                req = req
                    .header("Content-Type", "application/json")
                    .body(body.to_string());
            }
            let answer = async {
                let res = req.send().await?;
                let status = res.status().as_u16();
                let header = |name: &str| {
                    let value = res.headers().get(name).and_then(|v| v.to_str().ok());
                    value.map(str::to_owned)
                };
                let request_id = header("x-request-id").unwrap_or_default();
                let retry_after = header("retry-after");
                Ok::<_, reqwest::Error>((status, request_id, retry_after, res.bytes().await?))
            };
            match answer.await {
                Err(source) => {
                    if attempt < attempts {
                        self.wait(attempt, None).await;
                        attempt += 1;
                        continue;
                    }
                    return Err(Error::Connection {
                        method: method.to_string(),
                        path: path.to_owned(),
                        source,
                    });
                }
                Ok((status, request_id, retry_after, bytes)) => {
                    if retryable(status) && attempt < attempts {
                        self.wait(attempt, retry_after.as_deref()).await;
                        attempt += 1;
                        continue;
                    }
                    return read(status, request_id, &bytes);
                }
            }
        }
    }

    pub(crate) async fn wait(&self, attempt: u32, retry_after: Option<&str>) {
        let seconds = retry_after.and_then(|s| s.trim().parse::<f64>().ok());
        let delay = match seconds.filter(|s| s.is_finite()) {
            Some(s) => Duration::from_secs_f64(s.clamp(0.0, 30.0)),
            None => {
                // Jitter spreads out clients that failed at the same moment; the clock is random enough for that.
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos());
                let jitter = 0.5 + f64::from(nanos % 1000) / 2000.0;
                self.retry_delay
                    .mul_f64(jitter * f64::from(1u32 << (attempt - 1).min(16)))
            }
        };
        tokio::time::sleep(delay).await;
    }
}

fn read<T: DeserializeOwned>(status: u16, request_id: String, bytes: &[u8]) -> Result<T, Error> {
    let parsed: Option<Value> = serde_json::from_slice(bytes).ok();
    let failed = |request_id: String, message: String| {
        let body = serde_json::json!({ "message": message });
        Error::Api(Box::new(ApiError::new(status, request_id, &body)))
    };
    if !(200..300).contains(&status) {
        let body = parsed.unwrap_or(Value::Null);
        return Err(Error::Api(Box::new(ApiError::new(
            status, request_id, &body,
        ))));
    }
    let Some(mut body) = parsed else {
        let message = "Nuvion sent a response that is not JSON.".to_owned();
        return Err(failed(request_id, message));
    };
    let data = body.get_mut("data").map(Value::take).unwrap_or(Value::Null);
    serde_json::from_value(data).map_err(|e| {
        let message = format!("Nuvion sent data of an unexpected shape: {e}");
        failed(request_id, message)
    })
}

/// The largest integer every JSON reader keeps exactly.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// Refuses, before anything is sent, an amount that is not an integer in the smallest currency unit.
fn check_amounts(value: &Value, key: &str, at: &str) -> Result<(), Error> {
    match value {
        Value::Object(map) => map.iter().try_for_each(|(k, v)| {
            let path = if at.is_empty() {
                k.clone()
            } else {
                format!("{at}.{k}")
            };
            check_amounts(v, k, &path)
        }),
        Value::Array(list) => list
            .iter()
            .enumerate()
            .try_for_each(|(i, v)| check_amounts(v, "", &format!("{at}[{i}]"))),
        Value::Null => Ok(()),
        _ if !key.contains("amount") => Ok(()),
        v => match v.as_i64() {
            Some(n) if (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&n) => Ok(()),
            _ => Err(Error::Invalid(format!(
                "{at} must be an integer in the smallest currency unit (10000 is 100.00), not {v}"
            ))),
        },
    }
}

/// A list, page by page. Call [`Pages::next_page`] until it gives `None`.
pub struct Pages<T> {
    client: Client,
    path: String,
    query: Vec<(String, String)>,
    done: bool,
    error: Option<Error>,
    record: PhantomData<T>,
}

impl<T: DeserializeOwned> Pages<T> {
    pub(crate) fn new(client: &Client, path: Result<String, Error>, query: Query<'_>) -> Self {
        let (path, error) = match path {
            Ok(p) => (p, None),
            Err(e) => (String::new(), Some(e)),
        };
        Pages {
            client: client.clone(),
            path,
            query: query
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            done: false,
            error,
            record: PhantomData,
        }
    }

    pub async fn next_page(&mut self) -> Result<Option<Vec<T>>, Error> {
        if let Some(e) = self.error.take() {
            self.done = true;
            return Err(e);
        }
        if self.done {
            return Ok(None);
        }
        let query: Vec<(&str, &str)> = self
            .query
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let mut page: Value = self
            .client
            .request(Method::GET, &self.path, &query, None)
            .await?;
        // The card lists name their records `cards` and `payments`, with `pagination` beside them.
        let records = ["data", "cards", "payments"]
            .iter()
            .find_map(|k| page.get_mut(*k).filter(|v| v.is_array()).map(Value::take))
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let info = page
            .pointer("/meta/pagination")
            .or_else(|| page.get("pagination"));
        // has_next is the signal; a cursor alone is not.
        let cursor = info
            .filter(|i| i["has_next"] == true)
            .and_then(|i| i["next_cursor"].as_str())
            .filter(|c| !c.is_empty());
        match cursor {
            Some(c) => {
                self.query.retain(|(k, _)| k != "cursor");
                self.query.push(("cursor".to_owned(), c.to_owned()));
            }
            None => self.done = true,
        }
        serde_json::from_value(records)
            .map(Some)
            .map_err(|e| Error::Invalid(format!("Nuvion sent records of an unexpected shape: {e}")))
    }
}
