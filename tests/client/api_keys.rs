use aquanow::{ApiKey, ApiKeyId, ApiKeyTarget, ApiKeyUsageReport, CreatedApiKey};
use serde_json::json;
use wiremock::matchers::{header, query_param};
use wiremock::{MockBuilder, MockServer, Request, ResponseTemplate};

use super::{client, signed};

fn key_request(verb: &str, path: &str) -> MockBuilder {
    signed(verb, path)
        .and(header("content-type", "application/json"))
        .and(|req: &Request| req.body.is_empty())
}

#[tokio::test]
async fn handles_postman_key_management_responses() {
    let server = MockServer::start().await;
    key_request("GET", "/users/v1/apiKey")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"keyId":"id","key":"listed-key","secretHash":"ignore"}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    key_request("GET", "/users/v1/apiKeyUsage")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "usagePlanId":"test-plan","startDate":"2025-01-01","endDate":"2025-01-01","items":{"id":[[0,10000]]}
        })))
        .expect(1).mount(&server).await;
    key_request("POST", "/users/v1/apiKey")
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"keyId":"id","key":"new-key","apiSecret":"new-secret"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    key_request("DELETE", "/users/v1/apiKey")
        .and(query_param("key", "listed-key"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"keyId":"id","key":"listed-key","apiSecret":"ignore"})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let keys = client.api_keys();
    let listed = keys.list().await.unwrap();
    let [record] = listed.as_slice() else {
        panic!("expected one listed key")
    };
    let listed_key = record.key.as_ref().unwrap();
    assert_eq!(listed_key.as_str(), "listed-key");
    assert_eq!(record.key_id, ApiKeyId::new("id"));
    let ApiKeyUsageReport::Single(usage) = keys.usage().await.unwrap() else {
        panic!("expected a flat usage record");
    };
    assert_eq!(usage.usage_plan_id, "test-plan");

    let created = keys.create().await.unwrap();
    let [CreatedApiKey {
        key, api_secret, ..
    }] = created.as_slice()
    else {
        panic!("expected one created key");
    };
    assert_eq!(key.as_str(), "new-key");
    assert_eq!(api_secret.as_ref().unwrap().as_str(), "new-secret");
    let deleted = keys.delete(ApiKeyTarget::Key(listed_key)).await.unwrap();
    assert_eq!(
        deleted
            .into_iter()
            .map(|record| record.key_id)
            .collect::<Vec<_>>(),
        [ApiKeyId::new("id")]
    );
}

#[tokio::test]
async fn handles_documentation_response_variants_without_retrying_mutations() {
    let server = MockServer::start().await;
    key_request("GET", "/users/v1/apiKeyUsage")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "key-a":{"usagePlanId":"plan-a","startDate":"2025-01-01","endDate":"2025-01-01","items":{"id":[[5,10000]]}},
            "key-b":{"usagePlanId":"plan-b","startDate":"2025-01-01","endDate":"2025-01-01","items":{}}
        })))
        .expect(1).mount(&server).await;
    key_request("POST", "/users/v1/apiKey")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"keyId":"id","key":"new-key"}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    key_request("DELETE", "/users/v1/apiKey")
        .and(query_param("key", "id /+"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"keyId":"id /+","key":"revoked-key"}
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let keys = client.api_keys();
    let ApiKeyUsageReport::ByKey(records) = keys.usage().await.unwrap() else {
        panic!("expected keyed usage records");
    };
    assert_eq!(records.len(), 2);
    assert_eq!(
        records.get("key-a").map(|usage| &usage.items),
        Some(&json!({"id":[[5,10000]]}))
    );
    assert_eq!(
        records
            .get("key-b")
            .map(|usage| usage.usage_plan_id.as_str()),
        Some("plan-b")
    );
    let created = keys.create().await.unwrap();
    let [CreatedApiKey {
        key, api_secret, ..
    }] = created.as_slice()
    else {
        panic!("expected one created key");
    };
    assert_eq!(key.as_str(), "new-key");
    assert!(api_secret.is_none());
    let id = ApiKeyId::new("id /+");
    let deleted = keys.delete(ApiKeyTarget::Id(&id)).await.unwrap();
    assert_eq!(
        deleted
            .into_iter()
            .map(|record| record.key_id)
            .collect::<Vec<_>>(),
        [id]
    );
}

#[tokio::test]
async fn keeps_explicit_key_target_out_of_error_diagnostics() {
    let server = MockServer::start().await;
    key_request("DELETE", "/users/v1/apiKey")
        .and(query_param("key", "sensitive-key"))
        .respond_with(ResponseTemplate::new(400).set_body_string("sensitive-key"))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    let result = client
        .api_keys()
        .delete(ApiKeyTarget::Key(&ApiKey::new("sensitive-key")))
        .await;
    let error = result.err().unwrap();
    assert!(!format!("{error:?}").contains("sensitive-key"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn refuses_to_confirm_an_empty_or_unrelated_key_mutation_response() {
    let server = MockServer::start().await;
    key_request("POST", "/users/v1/apiKey")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    key_request("DELETE", "/users/v1/apiKey")
        .and(query_param("key", "empty-target"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    key_request("DELETE", "/users/v1/apiKey")
        .and(query_param("key", "unrelated-target"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"keyId":"other-id"}])))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let keys = client.api_keys();
    assert!(matches!(
        keys.create().await,
        Err(aquanow::ApiError::Decode)
    ));
    for id in ["empty-target", "unrelated-target"] {
        assert!(matches!(
            keys.delete(ApiKeyTarget::Id(&ApiKeyId::new(id))).await,
            Err(aquanow::ApiError::Decode)
        ));
    }
}
