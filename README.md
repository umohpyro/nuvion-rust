# Nuvion for Rust

> **Unofficial** project, not endorsed by Nuvion.

Async Rust client for the [Nuvion API](https://docs.nuvion.co). Tokio, TLS through rustls, Rust 1.85 or later.
The package is `nuvion-unofficial`; you import it as `nuvion`.

```toml
nuvion = { package = "nuvion-unofficial", version = "0.1" }
```

```rust
let client = nuvion::Client::new(std::env::var("NUVION_API_KEY")?, nuvion::Environment::Sandbox)?;

let mut pages = client.accounts().all(&[]);
while let Some(page) = pages.next_page().await? {
    for account in page {
        println!("{} {}", account.currency, account.balance.available); // smallest unit
    }
}
```

## Send money once

`send` resends with the same `unique_reference` when an answer is lost, so it cannot pay twice.

```rust
let result = client.transfers().send(&nuvion::TransferParams {
    account_id,
    counterparty_id: Some(counterparty_id),
    payment_detail_id: Some(payment_detail_id),
    amount: 10000, // 100.00
    currency: "GBP".into(),
    payment_type: "bank-transfer".into(),
    narration: Some("Invoice 1042".into()), // Nuvion requires one
    unique_reference: "invoice-1042".into(), // save it before calling
    ..Default::default()
}).await;

match result {
    Ok(transfer) => println!("{} {}", transfer.id, transfer.status), // it may already be "failed"
    // Send again later with the same unique_reference, never a new one.
    Err(nuvion::Error::OutcomeUnknown { .. }) => {}
    Err(e) => eprintln!("{e}"),
}
```

## Webhooks

```rust
let event = nuvion::verify_webhook(&raw_body, timestamp, signature, &secret, Default::default())?;
let record = client.retrieve_event_record(&event).await?; // act on this, not the event body
```

`timestamp` and `signature` are the `x-nuvion-event-timestamp` and `x-nuvion-event-signature` headers.

## What it covers

`accounts`, `account_details`, `counterparties`, `payment_details`, `fx_quotes`, `transfers`, `funding_sessions`,
`entities`, `bank_codes`, `rfis`, `documents`, `cards`, `card_funding_account`, `business_categories`, `webhooks`.
`client.request` reaches anything else, and reads fields the record types leave out.

- Reads are retried on 408, 429, 5xx and network failures. Writes are sent once.
- Amounts are integers in the smallest currency unit; anything else is refused before sending.

Checked against the sandbox with `cargo run --example smoke`. Not exercised there: entity create and update, submit for
review, document upload, RFI respond, card writes, the card funding account and the Interac funding session update.

## Other Nuvion SDKs and tools

| SDK | Language | Package |
|---|---|---|
| [`nuvion-node`](https://github.com/umohpyro/nuvion-node) | TypeScript and JavaScript (Node.js) | [`@umohpyro/nuvion`](https://www.npmjs.com/package/@umohpyro/nuvion) on npm: `npm install @umohpyro/nuvion` |
| [`nuvion-php`](https://github.com/umohpyro/nuvion-php) | PHP | [`umohpyro/nuvion`](https://packagist.org/packages/umohpyro/nuvion) on Packagist: `composer require umohpyro/nuvion` |
| [`nuvion-python`](https://github.com/umohpyro/nuvion-python) | Python (sync and async) | [`umohpyro-nuvion`](https://pypi.org/project/umohpyro-nuvion/) on PyPI: `pip install umohpyro-nuvion`, with a [live example](https://nuvion-python.umoh.name.ng) |
| [`nuvion-go`](https://github.com/umohpyro/nuvion-go) | Go | [`nuvion-go`](https://pkg.go.dev/github.com/umohpyro/nuvion-go): `go get github.com/umohpyro/nuvion-go`, with a [live example](https://nuvion-go.umoh.name.ng) |

Using Laravel? [`umohpyro/nuvion-laravel`](https://github.com/umohpyro/nuvion-laravel) builds open banking and bank transfer payments with verified webhooks on the PHP SDK: `composer require umohpyro/nuvion-laravel`.

Example: a [payout desk](https://nuvion-rust.umoh.name.ng) you can try with your sandbox key
([source](https://github.com/umohpyro/nuvion-rust-example)).

Also: the [corridor tester](https://corridors.umoh.name.ng), which runs each rail in the sandbox and shows every request and response, and the [Nuvion documentation](https://docs.nuvion.co).

## Licence

[MIT](LICENSE)
