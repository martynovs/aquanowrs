use std::collections::BTreeMap;

use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use crate::{client::NO_QUERY, ApiError, ApiKey, ApiKeyId, AquanowClient, Result, SecretKey};

const API_KEY: &str = "/users/v1/apiKey";

pub struct ApiKeys<'a> {
    client: &'a AquanowClient,
}

/// Key metadata. The key itself, when supplied, is sensitive; the API's secret
/// and secret hash are discarded.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyRecord {
    pub key_id: ApiKeyId,
    pub key: Option<ApiKey>,
    pub key_name: Option<String>,
    #[serde(rename = "type")]
    pub key_type: Option<String>,
    pub created_at: Option<u64>,
    pub updated_at: Option<u64>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedApiKey {
    pub key_id: ApiKeyId,
    pub key: ApiKey,
    /// Absent in some documented successful responses. Do not retry creation
    /// solely because the response did not include a secret.
    pub api_secret: Option<SecretKey>,
}

/// Aquanow's written docs specify a key ID; its Postman example uses the API
/// key itself. Choose the form your deployment accepts. The client never
/// tries one form after the other.
#[derive(Clone, Copy)]
pub enum ApiKeyTarget<'a> {
    Id(&'a ApiKeyId),
    Key(&'a ApiKey),
}

impl<'a> ApiKeyTarget<'a> {
    fn value(self) -> &'a str {
        match self {
            Self::Id(id) => id.as_str(),
            Self::Key(key) => key.as_str(),
        }
    }

    fn matches(self, record: &ApiKeyRecord) -> bool {
        match self {
            Self::Id(id) => &record.key_id == id,
            Self::Key(key) => record.key.as_ref() == Some(key),
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyUsage {
    pub usage_plan_id: String,
    pub start_date: String,
    pub end_date: String,
    pub items: Value,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub enum ApiKeyUsageReport {
    Single(ApiKeyUsage),
    /// Aquanow may use sensitive identifiers as map keys. Do not log them.
    ByKey(BTreeMap<String, ApiKeyUsage>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MutationResponse<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> MutationResponse<T> {
    fn into_records(self) -> Vec<T> {
        match self {
            Self::One(record) => vec![record],
            Self::Many(records) => records,
        }
    }
}

impl<'a> ApiKeys<'a> {
    pub(crate) fn new(client: &'a AquanowClient) -> Self {
        Self { client }
    }

    pub async fn list(&self) -> Result<Vec<ApiKeyRecord>> {
        self.client
            .json_without_body(Method::GET, API_KEY, &NO_QUERY)
            .await
    }

    pub async fn usage(&self) -> Result<ApiKeyUsageReport> {
        self.client
            .json_without_body(Method::GET, "/users/v1/apiKeyUsage", &NO_QUERY)
            .await
    }

    /// Normalize Aquanow's single-record and array response formats.
    /// A response without a created key record does not confirm creation.
    pub async fn create(&self) -> Result<Vec<CreatedApiKey>> {
        let response: MutationResponse<CreatedApiKey> = self
            .client
            .json_without_body(Method::POST, API_KEY, &NO_QUERY)
            .await?;
        let records = response.into_records();
        if records.is_empty()
            || records.iter().any(|record| {
                record.key_id.as_str().trim().is_empty() || record.key.as_str().trim().is_empty()
            })
        {
            return Err(ApiError::Decode);
        }
        Ok(records)
    }

    /// Delete using the explicitly selected identifier. The key form places
    /// the sensitive API key in the query, as shown in the collection.
    /// The response must echo the requested key or ID to confirm deletion.
    pub async fn delete(&self, target: ApiKeyTarget<'_>) -> Result<Vec<ApiKeyRecord>> {
        let response: MutationResponse<_> = self
            .client
            .json_without_body(Method::DELETE, API_KEY, &[("key", target.value())])
            .await?;
        let records = response.into_records();
        if !records.iter().any(|record| target.matches(record)) {
            return Err(ApiError::Decode);
        }
        Ok(records)
    }
}
