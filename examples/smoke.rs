//! Calls the sandbox through the whole SDK: `NUVION_API_KEY=<sandbox secret key> cargo run --example smoke`.
//! It creates sandbox records (and deletes the account and webhook it made). Never give it a production key.

use nuvion::*;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

macro_rules! step {
    ($tally:ident, $name:expr, $body:expr) => {{
        let result: Result<_, Error> = async { $body }.await;
        match result {
            Ok(value) => {
                $tally.0 += 1;
                println!("ok    {}", $name);
                Some(value)
            }
            Err(e) => {
                $tally.1 += 1;
                println!("FAIL  {}: {e}", $name);
                None
            }
        }
    }};
}

fn expect(ok: bool, what: &str) -> Result<(), Error> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!("expected {what}")))
    }
}

fn status<T>(result: Result<T, Error>, wanted: u16) -> Result<(), Error> {
    let got = result.err().and_then(|e| e.api().map(|a| a.status));
    expect(got == Some(wanted), &format!("HTTP {wanted}, got {got:?}"))
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let key = std::env::var("NUVION_API_KEY").unwrap_or_default();
    let n = Client::new(key, Environment::Sandbox)?;
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let reference = |label: &str| format!("rs-{run}-{label}");
    let mut tally = (0, 0);

    let hook = step!(tally, "webhooks.create", {
        let w = n
            .webhooks()
            .create(&WebhookParams {
                url: Some("https://nuvion-rust-smoke.invalid/hook".into()),
                description: Some("nuvion-rust smoke (deleted at the end)".into()),
                expires_in: Some(2_592_000),
                enabled_events: Some(json!({ "all": true })),
                ..Default::default()
            })
            .await?;
        expect(!w.id.is_empty() && w.secret.len() > 7, "an id and a secret")?;
        Ok(w)
    });

    let mut accounts = Vec::new();
    step!(tally, "accounts.all", {
        let mut pages = n.accounts().all(&[("limit", "50")]);
        while let Some(page) = pages.next_page().await? {
            accounts.extend(page);
        }
        expect(!accounts.is_empty(), "accounts")
    });
    let mut gbp: Vec<Account> = accounts
        .into_iter()
        .filter(|a| a.currency == "GBP" && !a.nuvion_ban.is_empty())
        .collect();
    gbp.sort_by_key(|a| -a.balance.available);
    expect(gbp.len() >= 2, "two GBP accounts")?;
    let (from, to) = (&gbp[0], &gbp[1]);

    step!(tally, "entities.get, list", {
        let e = n.entities().get(&from.entity_id).await?;
        let list = n.entities().list(&[("limit", "1")]).await?;
        expect(
            e.entity.id == from.entity_id && list.data.len() == 1,
            "the entity",
        )
    });

    let made = step!(tally, "accounts.create, update, get", {
        let c = n
            .accounts()
            .create(&AccountParams {
                r#type: Some("checking".into()),
                currency: Some("GBP".into()),
                display_name: Some(reference("account")),
                ..Default::default()
            })
            .await?;
        let rename = AccountParams {
            display_name: Some("nuvion-rust smoke renamed".into()),
            ..Default::default()
        };
        n.accounts().update(&c.account.id, &rename).await?;
        let got = n.accounts().get(&c.account.id, &[]).await?;
        expect(
            got.account.display_name == "nuvion-rust smoke renamed",
            "the new name",
        )?;
        Ok(c.account.id)
    });

    step!(tally, "accounts.list, statements", {
        let p = n.accounts().list(&[("limit", "2")]).await?;
        let now = time::OffsetDateTime::now_utc();
        let (year, month) = (now.year().to_string(), u8::from(now.month()).to_string());
        let query = [
            ("year", year.as_str()),
            ("month", month.as_str()),
            ("limit", "5"),
        ];
        let s = n.accounts().statements(&from.id, &query).await?;
        expect(
            p.data.len() == 2 && s.account_id == from.id,
            "a page and a statement",
        )
    });

    if let Some(account_id) = &made {
        step!(tally, "account_details.create, list, get", {
            let params = AccountDetailsParams {
                account_id: account_id.clone(),
                ..Default::default()
            };
            let d = n.account_details().create(&params).await?;
            let p = n.account_details().list(&[("limit", "5")]).await?;
            let first = p.data.first().map(|d| d.id.clone()).unwrap_or_default();
            let got = n.account_details().get(&first, &[]).await?;
            expect(
                d.account_details.account_id == *account_id && got.account_detail.id == first,
                "the records",
            )
        });
    }

    step!(tally, "bank_codes.get", {
        let banks = n.bank_codes().get("NG").await?;
        expect(
            banks.first().is_some_and(|b| !b.bank_name.is_empty()),
            "banks",
        )
    });

    step!(tally, "fx_quotes.create, get", {
        let q = n
            .fx_quotes()
            .create(&FxQuoteParams {
                from_currency: "GBP".into(),
                to_currency: "EUR".into(),
                amount_from: Some(1000),
                account_id: Some(from.id.clone()),
                ..Default::default()
            })
            .await?;
        let got = n.fx_quotes().get(&q.id, &[]).await?;
        expect(
            got.id == q.id && q.amount_to > 0 && q.quote.expires_at > 0,
            "the quote",
        )
    });

    let book = step!(tally, "counterparties, payment_details, transfers.send", {
        let party = n
            .counterparties()
            .create(&CounterpartyParams {
                r#type: Some("business".into()),
                nickname: Some("nuvion-rust smoke".into()),
                profile: Some(json!({ "legal_name": "nuvion-rust smoke", "relationship": "supplier",
                    "email": "smoke@example.com", "registered_address": { "line1": "1 Canada Square",
                    "city": "London", "state_or_province": "London", "postal_code": "E14 5AB", "country": "GB" } })),
                ..Default::default()
            })
            .await?;
        let rename = CounterpartyParams {
            nickname: Some("nuvion-rust smoke (renamed)".into()),
            ..Default::default()
        };
        n.counterparties().update(&party.id, &rename).await?;
        let got = n.counterparties().get(&party.id, &[]).await?;
        expect(
            got.nickname == "nuvion-rust smoke (renamed)",
            "the new nickname",
        )?;
        let detail = n
            .payment_details()
            .create(&PaymentDetailParams {
                counterparty_id: Some(party.id.clone()),
                payment_method: Some("book-transfer".into()),
                currency: Some("GBP".into()),
                account_holder_name: Some("nuvion-rust smoke".into()),
                account_number: Some(to.nuvion_ban.clone()),
                ..Default::default()
            })
            .await?;
        let rename = PaymentDetailParams {
            account_holder_name: Some("nuvion-rust smoke two".into()),
            ..Default::default()
        };
        n.payment_details().update(&detail.id, &rename).await?;
        n.payment_details().get(&detail.id, &[]).await?;
        let listed = n.counterparties().payment_details(&party.id, &[]).await?;
        expect(listed.data.len() == 1, "one payment detail")?;
        n.counterparties().list(&[("limit", "1")]).await?;
        let params = TransferParams {
            account_id: from.id.clone(),
            counterparty_id: Some(party.id),
            payment_detail_id: Some(detail.id),
            amount: 100,
            currency: "GBP".into(),
            payment_type: "book-transfer".into(),
            narration: Some("nuvion-rust smoke".into()),
            unique_reference: reference("book"),
            ..Default::default()
        };
        let t = n.transfers().send(&params).await?;
        expect(!t.id.is_empty() && t.amount == 100, "a transfer")?;
        Ok((params, t.id))
    });

    if let Some((params, id)) = &book {
        step!(tally, "send again returns the same transfer", {
            let again = n.transfers().send(params).await?;
            expect(again.id == *id, "the first transfer")
        });
        step!(tally, "send with another amount is a conflict", {
            let mut other = params.clone();
            other.amount = 200;
            let result = n.transfers().send(&other).await;
            expect(
                matches!(result, Err(Error::ReferenceConflict(_))),
                "a conflict",
            )
        });
        step!(
            tally,
            "a reused reference is a 409",
            status(n.transfers().create(params).await, 409)
        );
        step!(tally, "transfers.get, all", {
            expect(n.transfers().get(id, &[]).await?.id == *id, "the transfer")?;
            let mut pages = n.transfers().all(&[("limit", "1"), ("type", "outflow")]);
            let one = pages.next_page().await?.unwrap_or_default();
            let two = pages.next_page().await?.unwrap_or_default();
            expect(one.len() == 1 && two.len() == 1, "two pages")
        });
    }
    let unknown = n.transfers().get("01HXYZ0000ABCDEFGHJKMNPQRS", &[]).await;
    step!(tally, "an unknown transfer is a 404", status(unknown, 404));

    step!(tally, "funding_sessions.create, get, list", {
        let s = n
            .funding_sessions()
            .create(&FundingSessionParams {
                account_id: from.id.clone(),
                amount: 10_000,
                currency: Some("GBP".into()),
                country_code: Some("GB".into()),
                funding_type: Some("open-banking".into()),
                redirect_url: Some("https://example.com/paid".into()),
                unique_reference: reference("session"),
                narration: Some("nuvion-rust smoke".into()),
                ..Default::default()
            })
            .await?;
        let got = n.funding_sessions().get(&s.id, &[]).await?;
        let p = n.funding_sessions().list(&[("limit", "1")]).await?;
        expect(
            !s.checkout_url.is_empty() && got.id == s.id && p.data.len() == 1,
            "the session",
        )
    });

    step!(tally, "rfis.list", n.rfis().list(&[]).await);
    step!(tally, "cards.all", n.cards().all(&[]).next_page().await);
    step!(
        tally,
        "business_categories.list",
        n.business_categories().list(&[]).await
    );

    if let Some(hook) = &hook {
        step!(tally, "webhooks.update, get, list, test, logs, verify", {
            let change = WebhookParams {
                description: Some("nuvion-rust smoke (updated)".into()),
                ..Default::default()
            };
            n.webhooks().update(&hook.id, &change).await?;
            let got = n.webhooks().get(&hook.id, &[]).await?;
            n.webhooks().list(&[("limit", "1")]).await?;
            let test = json!({ "entity_webhook_id": hook.id, "event_group": "inflows", "event_name": "completed" });
            n.webhooks().test(&test).await?;
            let logs = n
                .webhooks()
                .logs(&[("entity_webhook_id", &hook.id)])
                .await?;
            let mut verified = 0;
            for log in &logs.data {
                let body = &log.request["body"];
                if body["data"]["webhook_id"] != hook.id.as_str() {
                    continue;
                }
                let header = |name: &str| {
                    let headers = log.request["headers"].as_object();
                    headers
                        .and_then(|h| h.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)))
                        .and_then(|(_, v)| v.as_str())
                        .unwrap_or_default()
                };
                // The log holds the body as parsed JSON; for the test delivery this gives the signed string again.
                let raw = format!(r#"{{"event":{},"data":{}}}"#, body["event"], body["data"]);
                let options = VerifyOptions {
                    tolerance: None,
                    now: None,
                };
                let stamp = header("x-nuvion-event-timestamp");
                let signature = header("x-nuvion-event-signature");
                verify_webhook(raw.as_bytes(), stamp, signature, &hook.secret, options)?;
                verified += 1;
            }
            expect(
                got.description == "nuvion-rust smoke (updated)" && verified > 0,
                "a verified test delivery",
            )
        });
        step!(tally, "webhooks.delete", {
            n.webhooks().delete(&hook.id, &Value::Null).await?;
            status(n.webhooks().get(&hook.id, &[]).await, 404)
        });
    }
    if let Some(account_id) = &made {
        step!(
            tally,
            "accounts.delete",
            n.accounts().delete(account_id, &Value::Null).await
        );
    }

    println!("\n{} passed, {} failed", tally.0, tally.1);
    std::process::exit(i32::from(tally.1 > 0));
}
