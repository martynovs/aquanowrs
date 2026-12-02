use std::fmt::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aquanow::{ApiError, ApiKey, AquanowClient, AquanowClientBuilder, SecretKey};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha384;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockBuilder, MockServer, Request, ResponseTemplate};

#[path = "client/accounts.rs"]
mod accounts;
#[path = "client/api_keys.rs"]
mod api_keys;
#[path = "client/executions.rs"]
mod executions;

fn assert_signed(req: &Request) -> bool {
    const NONCE: &str = "1700000000123";
    let content = format!(
        r#"{{"httpMethod":"{}","path":"{}","nonce":"{NONCE}"}}"#,
        req.method,
        req.url.path(),
    );
    let mut mac = Hmac::<Sha384>::new_from_slice(b"test-secret").unwrap();
    mac.update(content.as_bytes());
    let mut signature = String::with_capacity(96);
    for byte in mac.finalize().into_bytes() {
        write!(signature, "{byte:02x}").unwrap();
    }
    req.headers
        .get("x-nonce")
        .is_some_and(|value| value == NONCE)
        && req
            .headers
            .get("x-signature")
            .is_some_and(|value| value == signature.as_str())
}

fn signed(verb: &str, route: &str) -> MockBuilder {
    Mock::given(method(verb))
        .and(path(route))
        .and(header("x-api-key", "test-key"))
        .and(header("accept", "application/json"))
        .and(assert_signed)
}

fn fixed_clock() -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_700_000_000_123)
}

fn builder() -> AquanowClientBuilder {
    AquanowClient::builder()
        .credential(ApiKey::new("test-key"), SecretKey::new("test-secret"))
        .clock(fixed_clock)
}

fn client(server: &MockServer) -> AquanowClient {
    builder().base_url(server.uri()).build().unwrap()
}

#[test]
fn rejects_missing_or_invalid_credentials() {
    assert!(matches!(
        AquanowClient::builder().build(),
        Err(ApiError::MissingCredentials)
    ));
    for (key, secret) in [("", "test-secret"), ("test-key", " ")] {
        assert!(matches!(
            AquanowClient::builder()
                .credential(ApiKey::new(key), SecretKey::new(secret))
                .build(),
            Err(ApiError::MissingCredentials)
        ));
    }
    assert!(matches!(
        AquanowClient::builder()
            .credential(ApiKey::new("not\na header"), SecretKey::new("test-secret"))
            .build(),
        Err(ApiError::InvalidApiKey)
    ));
}

#[test]
fn validates_each_origin() {
    for invalid in [
        "not a URL",
        "http://example.test/",
        "file:///",
        "https://user@example.test/",
        "https://:password@example.test/",
        "https://example.test/base",
        "https://example.test/?x=1",
        "https://example.test/#oops",
    ] {
        assert!(
            matches!(
                builder().base_url(invalid).build(),
                Err(ApiError::InvalidBaseUrl)
            ),
            "{invalid}"
        );
        assert!(
            matches!(
                builder().market_data_base_url(invalid).build(),
                Err(ApiError::InvalidBaseUrl)
            ),
            "{invalid}"
        );
    }
    for allowed in [
        "https://example.test",
        "http://localhost:9000",
        "http://127.0.0.1:9000",
        "http://[::1]:9000",
    ] {
        assert!(builder().base_url(allowed).build().is_ok(), "{allowed}");
    }
}

#[tokio::test]
async fn market_data_uses_its_own_origin_without_authentication() {
    let private = MockServer::start().await;
    let public = MockServer::start().await;
    let client = builder()
        .base_url(private.uri())
        .market_data_base_url(public.uri())
        .build()
        .unwrap();
    Mock::given(method("GET"))
        .and(path("/availablesymbols"))
        .and(|req: &Request| {
            ["x-api-key", "x-nonce", "x-signature"]
                .iter()
                .all(|h| !req.headers.contains_key(*h))
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(["BTC-USD", "ETH-CAD"]))
        .expect(1)
        .mount(&public)
        .await;

    let tickers = client
        .clone()
        .market_data()
        .available_symbols()
        .await
        .unwrap();
    assert_eq!(
        tickers
            .iter()
            .map(aquanow::Ticker::as_str)
            .collect::<Vec<_>>(),
        ["BTC-USD", "ETH-CAD"]
    );
    assert!(private.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn does_not_follow_redirects_or_retain_error_bodies() {
    let server = MockServer::start().await;
    signed("GET", "/users/v1/totalUB")
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/redirect", server.uri()))
                .insert_header("x-amzn-requestid", "trace-test")
                .set_body_string("private details"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/redirect"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let error = client(&server)
        .balances()
        .estimate_usd()
        .await
        .err()
        .unwrap();
    assert!(!format!("{error:?}").contains("private details"));
    match error {
        ApiError::Http { status, request_id } => {
            assert_eq!(status.as_u16(), 307);
            assert_eq!(request_id.as_deref(), Some("trace-test"));
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[tokio::test]
async fn rejects_server_errors_and_invalid_json_without_leaking_data() {
    let server = MockServer::start().await;
    signed("GET", "/users/v1/apiKey")
        .respond_with(ResponseTemplate::new(503).set_body_string("private details"))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/users/v1/totalUB")
        .respond_with(ResponseTemplate::new(200).set_body_string("private details"))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    assert!(
        matches!(client.api_keys().list().await, Err(ApiError::Http { status, request_id: None }) if status.as_u16() == 503)
    );
    assert!(matches!(
        client.balances().estimate_usd().await,
        Err(ApiError::Decode)
    ));
}

#[tokio::test]
async fn transport_timeout_omits_request_url() {
    let server = MockServer::start().await;
    signed("GET", "/users/v1/totalUB")
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    let client = builder()
        .base_url(server.uri())
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();
    match client.balances().estimate_usd().await {
        Err(ApiError::Transport(error)) => {
            assert!(error.is_timeout());
            assert!(error.url().is_none());
        }
        _ => panic!("expected a transport timeout"),
    }
}
