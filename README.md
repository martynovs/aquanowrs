# aquanow

[![CI](https://github.com/martynovs/aquanowrs/actions/workflows/ci.yml/badge.svg)](https://github.com/martynovs/aquanowrs/actions/workflows/ci.yml)

**Async Rust SDK for Aquanow trading, funding, balances, and market data.**

One cloneable client handles [Aquanow request signing](https://docs.aquanow.io/aquanow/integration-guide/authentication), keeps quantities and prices as exact JSON numbers, and distinguishes an accepted request from a fill, quote offer, or rejection.

## Install

Requires **Rust 1.91 or later** and GitHub access to this repository. The crate is not published to crates.io.

```sh
cargo add aquanow --git https://github.com/martynovs/aquanowrs
cargo add tokio --features macros,rt
```

## Quick start

Set `AQUANOW_API_KEY` and `AQUANOW_API_SECRET` from your environment or secret manager. This example reads balances; it does not place an order or move funds.

```rust,no_run
use aquanow::{ApiKey, AquanowClient, Balance, Balances, SecretKey, Symbol};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = AquanowClient::builder()
        .credential(
            ApiKey::new(std::env::var("AQUANOW_API_KEY")?),
            SecretKey::new(std::env::var("AQUANOW_API_SECRET")?),
        )
        .build()?;

    let btc = Symbol::new("BTC");
    match client.balances().list(Some(&btc)).await? {
        Balances::Single(balance) => print_balance(&balance),
        Balances::All(balances) => balances.iter().for_each(print_balance),
    }

    Ok(())
}

fn print_balance(balance: &Balance) {
    println!(
        "{} available: {}",
        balance.symbol.as_str(),
        balance.available_balance
    );
}
```

## API coverage

Covers **20 REST operations** from Aquanow’s **API V1.0** Postman collection, including its V2 orders route. Streaming subscriptions and endpoints outside that collection are not included.

| Client group | Operations |
| --- | --- |
| `balances()` | Get balances by symbol or for the whole account, and estimate their aggregate USD value. |
| `transactions()` | List transactions, estimate withdrawal fees, and request fiat or crypto withdrawals. |
| `transfers()` | Transfer funds between accounts. |
| `executions()` | Place and cancel orders, get/create/execute/expire RFQs, and query V1 and V2 orders. |
| `market_data()` | List available trading pairs without sending credentials to the market-data host. |
| `api_keys()` | List, create and revoke API keys, and read usage. |

Run `cargo doc --no-deps --open` to browse the Rust API.

## What to check in responses

- **Orders and quotes:** A market order can return `Unfilled` on HTTP 200. A limit submission can return a quote ID instead of an order ID. Check the returned outcome and quote expiry; an acknowledgement is not proof of settlement.
- **Amounts:** Quantities and prices use `serde_json::Number`. Parse decimal strings into `Number` to avoid rounding through a floating-point type. If you send both quantities on a supported request, Aquanow uses the received quantity for a sell and the delivered quantity for a buy.
- **Withdrawals:** A fee estimate can be unavailable even on HTTP 200. Known rejection reasons distinguish insufficient funds from a missing destination or bank address ID.
- **Pagination:** For V2 orders, follow `startsAfter` until it is absent or null, even when the current page is empty.
- **API keys:** Creation can succeed without returning a secret. Revocation takes an explicit `ApiKeyTarget`: the written docs use a key ID, while the Postman example uses the key itself. Prefer the ID if your deployment accepts it. The key form puts sensitive data in the query, and the client never retries with the other form.

## Authentication and failure handling

Signed requests default to `https://api.aquanow.io`. Aquanow’s HMAC-SHA384 signature covers the method, path, and Unix-millisecond nonce, not the query or body. Keep the system clock synchronized. Public market data defaults to `https://market.aquanow.io` and never carries authentication headers.

The client uses a **30-second timeout**, disables redirects and retries, and allows plain HTTP only for loopback testing. A client configured with a loopback HTTP origin bypasses system proxies. Only override origins with trusted endpoints.

**Reconcile before retrying a mutation.** After a timeout, transport failure, HTTP 5xx, or unexpected response, the original operation may already have taken effect. Check Aquanow’s records before resubmitting it. HTTP errors expose status and the request ID when available, not the response body. Credentials are not printable via `Debug`.

## Development

Install [mise](https://mise.jdx.dev/), add its shims to `PATH`, then run:

```sh
mise trust
mise install
just ci
```

| Command | Checks |
| --- | --- |
| `just check` | Formatting and strict Clippy |
| `just test` | Unit, local HTTP mock, and documentation tests |
| `just msrv` | Library build on Rust 1.91 |
| `just gate` | Per-function line coverage and CRAP complexity checks |

Tests require no live credentials. Local logs and coverage reports go under `tmp/`, which is git-ignored. Keep local Postman exports and credentials out of version control.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option.
