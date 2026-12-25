use crate::*;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const KEY: &str = "nv_live_sk_TESTKEY123";

/// Status 0 closes the connection without answering.
#[derive(Clone)]
struct Answer(u16, String);

fn ok(data: Value) -> Answer {
    Answer(200, json!({ "data": data }).to_string())
}

fn fail(status: u16) -> Answer {
    Answer(status, json!({ "type": "x", "message": "no" }).to_string())
}

fn lost() -> Answer {
    Answer(0, String::new())
}

/// A server that answers from a list (the last answer repeats), and a client pointed at it.
fn client(answers: Vec<Answer>) -> (Client, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    std::thread::spawn(move || {
        let mut answers = answers;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let request = loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length: usize = head
                        .to_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ").map(str::to_owned))
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    if body.len() >= length {
                        break text;
                    }
                }
                if n == 0 {
                    break text;
                }
            };
            seen.lock().unwrap().push(request);
            let Answer(status, body) = if answers.len() > 1 {
                answers.remove(0)
            } else {
                answers[0].clone()
            };
            if status != 0 {
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nx-request-id: req_1\r\nlocation: /elsewhere\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        }
    });
    let mut client = Client::builder(KEY, Environment::Sandbox)
        .retry_delay(Duration::from_millis(1))
        .build()
        .unwrap();
    client.base_url = url;
    (client, calls)
}

fn count(calls: &Arc<Mutex<Vec<String>>>) -> usize {
    calls.lock().unwrap().len()
}

#[test]
fn bad_options_are_refused_and_the_key_is_not_printed() {
    for key in ["", "nv_live_pk_abc", "nv_live_sk_a\n"] {
        assert!(Client::new(key, Environment::Sandbox).is_err(), "{key:?}");
    }
    let client = Client::new(KEY, Environment::Sandbox).unwrap();
    assert!(!format!("{client:?}").contains("TESTKEY"));
}

#[tokio::test]
async fn reads_are_retried_and_writes_are_not() {
    let (c, calls) = client(vec![fail(503), lost(), ok(json!({ "id": "a" }))]);
    assert_eq!(c.counterparties().get("a", &[]).await.unwrap().id, "a");
    assert_eq!(count(&calls), 3);
    for answer in [fail(500), lost(), Answer(307, String::new())] {
        let (c, calls) = client(vec![answer]);
        assert!(c
            .counterparties()
            .create(&Default::default())
            .await
            .is_err());
        assert_eq!(count(&calls), 1);
    }
}

#[tokio::test]
async fn requests_and_errors_have_the_right_shape() {
    let (c, calls) = client(vec![ok(
        json!({ "id": "t", "amount": 100, "status_reason": null }),
    )]);
    let t = c
        .transfers()
        .get("a/b c", &[("entity_id", "e 1")])
        .await
        .unwrap();
    assert_eq!(
        (t.id.as_str(), t.amount, t.status_reason.as_str()),
        ("t", 100, "")
    );
    let request = calls.lock().unwrap()[0].clone();
    assert!(
        request.starts_with("GET /transfers/a%2Fb%20c?entity_id=e+1 HTTP/1.1"),
        "{request}"
    );
    assert!(request.contains(&format!("Bearer {KEY}")));
    for bad in ["", ".", ".."] {
        assert!(c.transfers().get(bad, &[]).await.is_err());
    }

    let body = json!({ "message": "Invalid.", "type": "error_validation", "validations": [{ "to_currency": { "message": "is required" } }] });
    let (c, _) = client(vec![Answer(422, body.to_string())]);
    let error = c.fx_quotes().create(&Default::default()).await.unwrap_err();
    let api = error.api().unwrap();
    assert_eq!(api.message, "Invalid. (to_currency: is required)");
    assert_eq!(
        (api.status, api.kind.as_str(), api.request_id.as_str()),
        (422, "error_validation", "req_1")
    );

    let (c, _) = client(vec![Answer(200, "<html>".to_owned())]);
    assert!(c.accounts().list(&[]).await.is_err());
}

#[tokio::test]
async fn amounts_must_be_integers() {
    let (c, calls) = client(vec![ok(json!({}))]);
    for body in [
        json!({ "amount": 1.5 }),
        json!({ "amount": "100" }),
        json!({ "a": [{ "amount_from": 0.1 }] }),
    ] {
        assert!(c.documents().upload(&body).await.is_err(), "{body}");
    }
    assert_eq!(count(&calls), 0);
    c.documents()
        .upload(&json!({ "amount": 100, "note": 1.5 }))
        .await
        .unwrap();
}

#[tokio::test]
async fn pages_follow_cursors_and_stop_without_has_next() {
    let (c, calls) = client(vec![
        ok(
            json!({ "data": [{ "id": "1" }], "meta": { "pagination": { "has_next": true, "next_cursor": "c2" } } }),
        ),
        ok(
            json!({ "data": [{ "id": "2" }], "meta": { "pagination": { "has_next": false, "next_cursor": "c3" } } }),
        ),
    ]);
    let mut pages = c.accounts().all(&[("limit", "1")]);
    let mut ids = Vec::new();
    while let Some(page) = pages.next_page().await.unwrap() {
        ids.extend(page.into_iter().map(|a| a.id));
    }
    assert_eq!(ids, ["1", "2"]);
    assert!(calls.lock().unwrap()[1].starts_with("GET /accounts?limit=1&cursor=c2 "));

    let (c, _) = client(vec![ok(
        json!({ "cards": [{ "id": "c" }], "pagination": { "has_next": false } }),
    )]);
    assert_eq!(
        c.cards().all(&[]).next_page().await.unwrap().unwrap().len(),
        1
    );
}

fn params() -> TransferParams {
    TransferParams {
        account_id: "a".into(),
        amount: 100,
        currency: "GBP".into(),
        payment_type: "bank-transfer".into(),
        unique_reference: "r1".into(),
        ..Default::default()
    }
}

fn existing(amount: i64) -> Answer {
    ok(
        json!({ "data": [{ "id": "t1", "account_id": "a", "amount": amount, "currency": "GBP",
        "payment_type": "bank-transfer", "unique_reference": "r1", "type": "outflow" }] }),
    )
}

#[tokio::test]
async fn send_pays_once() {
    let (c, calls) = client(vec![lost(), fail(409), existing(100)]);
    assert_eq!(c.transfers().send(&params()).await.unwrap().id, "t1");
    assert_eq!(count(&calls), 3);

    let (c, _) = client(vec![fail(409), existing(900)]);
    let error = c.transfers().send(&params()).await.unwrap_err();
    assert!(matches!(error, Error::ReferenceConflict(t) if t.amount == 900));

    let (c, calls) = client(vec![lost(), lost(), lost(), ok(json!({ "data": [] }))]);
    let error = c.transfers().send(&params()).await.unwrap_err();
    assert!(matches!(error, Error::OutcomeUnknown { .. }));
    assert_eq!(count(&calls), 4);

    let (c, calls) = client(vec![fail(422)]);
    assert_eq!(
        c.transfers()
            .send(&params())
            .await
            .unwrap_err()
            .api()
            .unwrap()
            .status,
        422
    );
    assert!(c.transfers().send(&Default::default()).await.is_err());
    assert_eq!(count(&calls), 1);
}

/// Real sandbox deliveries, saved byte for byte to a webhook that was then deleted.
#[test]
fn real_webhook_deliveries_verify() {
    let fixtures: Value = serde_json::from_str(include_str!("../testdata/webhooks.json")).unwrap();
    let secret = fixtures["secret"].as_str().unwrap();
    let deliveries = fixtures["deliveries"].as_array().unwrap();
    assert!(!deliveries.is_empty());
    for d in deliveries {
        let [event, timestamp, signature, body] =
            ["event", "timestamp", "signature", "body"].map(|k| d[k].as_str().unwrap());
        let sent: SystemTime =
            time::OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339)
                .unwrap()
                .into();
        let at = |offset: u64| VerifyOptions {
            now: Some(sent + Duration::from_secs(offset)),
            ..Default::default()
        };
        let verify = |body: &str, secret: &str, offset| {
            verify_webhook(body.as_bytes(), timestamp, signature, secret, at(offset))
        };
        assert_eq!(verify(body, secret, 1).unwrap().event, event);
        assert!(verify(&format!("{body} "), secret, 0).is_err());
        assert!(verify(body, "nv_wsk_wrong", 0).is_err());
        assert!(verify(body, secret, 3600).is_err());
        assert!(!verify_signature(
            body.as_bytes(),
            timestamp,
            &signature.to_uppercase(),
            secret
        ));
    }
}
