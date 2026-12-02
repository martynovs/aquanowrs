use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{HeaderValue, ACCEPT, CONTENT_TYPE};
use reqwest::{Method, RequestBuilder, Response};
use serde::de::DeserializeOwned;
use serde::Serialize;
use url::{Host, Url};

use crate::{
    auth, ApiError, ApiKey, ApiKeys, Executions, MarketData, Result, SecretKey, Transactions,
    Transfers, UserBalances,
};

const BASE_URL: &str = "https://api.aquanow.io";
const MARKET_DATA_BASE_URL: &str = "https://market.aquanow.io";
pub(crate) const NO_QUERY: [(&str, &str); 0] = [];

#[derive(Clone)]
pub struct AquanowClient {
    http: reqwest::Client,
    base_url: Url,
    market_data_base_url: Url,
    credentials: Arc<Credentials>,
    now: fn() -> SystemTime,
}

struct Credentials {
    api_key: HeaderValue,
    signing_mac: auth::SigningMac,
}

pub struct AquanowClientBuilder {
    credentials: Option<(ApiKey, SecretKey)>,
    base_url: String,
    market_data_base_url: String,
    timeout: Duration,
    now: fn() -> SystemTime,
}

impl AquanowClient {
    pub fn builder() -> AquanowClientBuilder {
        AquanowClientBuilder::default()
    }

    pub fn transactions(&self) -> Transactions<'_> {
        Transactions::new(self)
    }

    pub fn transfers(&self) -> Transfers<'_> {
        Transfers::new(self)
    }

    pub fn balances(&self) -> UserBalances<'_> {
        UserBalances::new(self)
    }

    pub fn executions(&self) -> Executions<'_> {
        Executions::new(self)
    }

    pub fn api_keys(&self) -> ApiKeys<'_> {
        ApiKeys::new(self)
    }

    pub fn market_data(&self) -> MarketData<'_> {
        MarketData::new(self)
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &(impl Serialize + ?Sized),
    ) -> Result<T> {
        send(self.signed_request(Method::GET, path)?.query(query)).await
    }

    pub(crate) async fn mutate<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        payload: &impl Serialize,
    ) -> Result<T> {
        decode(self.send_json(method, path, payload).await?).await
    }

    pub(crate) async fn send_json(
        &self,
        method: Method,
        path: &str,
        payload: &impl Serialize,
    ) -> Result<Response> {
        let bytes = serde_json::to_vec(payload).map_err(|_private| ApiError::Encode)?;
        execute(
            self.signed_request(method, path)?
                .header(CONTENT_TYPE, "application/json")
                .body(bytes),
        )
        .await
    }

    pub(crate) async fn json_without_body<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T> {
        send(
            self.signed_request(method, path)?
                .header(CONTENT_TYPE, "application/json")
                .query(query),
        )
        .await
    }

    pub(crate) async fn public_get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let mut url = self.market_data_base_url.clone();
        url.set_path(path);
        send(self.http.get(url).header(ACCEPT, "application/json")).await
    }

    fn signed_request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let mut url = self.base_url.clone();
        url.set_path(path);

        let nonce = (self.now)()
            .duration_since(UNIX_EPOCH)
            .map_err(ApiError::Clock)?
            .as_millis()
            .to_string();
        let signature = auth::signature(
            self.credentials.signing_mac.clone(),
            &method,
            url.path(),
            &nonce,
        );
        Ok(self
            .http
            .request(method, url)
            .header(ACCEPT, "application/json")
            .header("x-api-key", self.credentials.api_key.clone())
            .header("x-nonce", nonce)
            .header("x-signature", signature))
    }
}

async fn send<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    decode(execute(request).await?).await
}

async fn execute(request: RequestBuilder) -> Result<Response> {
    let (client, request) = request.build_split();
    let request = request.map_err(|_private| ApiError::Encode)?;
    client.execute(request).await.map_err(ApiError::transport)
}

pub(crate) fn request_id(response: &Response) -> Option<String> {
    response
        .headers()
        .get("x-amzn-requestid")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

pub(crate) async fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        return Err(ApiError::Http {
            status,
            request_id: request_id(&response),
        });
    }

    let bytes = response.bytes().await.map_err(ApiError::transport)?;
    // JSON errors may contain account data or newly issued credentials.
    serde_json::from_slice(&bytes).map_err(|_private| ApiError::Decode)
}

impl Default for AquanowClientBuilder {
    fn default() -> Self {
        Self {
            credentials: None,
            base_url: BASE_URL.into(),
            market_data_base_url: MARKET_DATA_BASE_URL.into(),
            timeout: Duration::from_secs(30),
            now: SystemTime::now,
        }
    }
}

impl AquanowClientBuilder {
    pub fn credential(mut self, api_key: ApiKey, secret_key: SecretKey) -> Self {
        self.credentials = Some((api_key, secret_key));
        self
    }

    /// Override the signed REST origin. Only use an origin you trust.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Override the public market-data origin independently of the signed REST origin.
    pub fn market_data_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.market_data_base_url = base_url.into();
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Override the wall clock used for signed nonces, typically for local mock tests.
    pub fn clock(mut self, now: fn() -> SystemTime) -> Self {
        self.now = now;
        self
    }

    pub fn build(self) -> Result<AquanowClient> {
        let (key, secret) = self.credentials.ok_or(ApiError::MissingCredentials)?;
        if key.as_str().trim().is_empty() || secret.as_str().trim().is_empty() {
            return Err(ApiError::MissingCredentials);
        }

        let mut api_key =
            HeaderValue::from_str(key.as_str()).map_err(|_private| ApiError::InvalidApiKey)?;
        api_key.set_sensitive(true);
        let base_url = parse_origin(&self.base_url)?;
        let market_data_base_url = parse_origin(&self.market_data_base_url)?;
        let http = reqwest::Client::builder()
            .timeout(self.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never());
        // A system HTTP proxy would defeat the loopback-only plaintext exception.
        let http = if base_url.scheme() == "http" || market_data_base_url.scheme() == "http" {
            http.no_proxy()
        } else {
            http
        };
        let http = http.build().map_err(ApiError::transport)?;

        Ok(AquanowClient {
            http,
            base_url,
            market_data_base_url,
            now: self.now,
            credentials: Arc::new(Credentials {
                api_key,
                signing_mac: auth::signing_mac(&secret),
            }),
        })
    }
}

fn parse_origin(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_private| ApiError::InvalidBaseUrl)?;
    let loopback = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };

    if (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ApiError::InvalidBaseUrl);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn uses_millisecond_nonce_from_injected_clock_and_rejects_pre_epoch() {
        let mut client = AquanowClientBuilder {
            now: || UNIX_EPOCH + Duration::from_millis(1_700_000_000_123),
            ..AquanowClient::builder()
                .credential(ApiKey::new("test-key"), SecretKey::new("test-secret"))
        }
        .build()
        .unwrap();
        let req = client
            .signed_request(Method::POST, "/accounts/v1/transaction")
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            req.url().as_str(),
            "https://api.aquanow.io/accounts/v1/transaction"
        );
        assert_eq!(req.headers().get("x-nonce").unwrap(), "1700000000123");
        assert!(req.headers().get("x-api-key").unwrap().is_sensitive());
        assert!(req.headers().get("x-signature").unwrap().is_sensitive());
        assert_eq!(
            client.market_data_base_url.as_str(),
            "https://market.aquanow.io/"
        );

        client.now = || UNIX_EPOCH - Duration::from_secs(1);
        assert!(matches!(
            client.balances().estimate_usd().await,
            Err(ApiError::Clock(_))
        ));
    }
}
