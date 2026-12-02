use aquanow::{
    AccountId, ApiError, Balances, BankingAddressId, CreateTransfer, Network, Symbol,
    TransactionQuery, TransactionType, TransferRoute, WalletAddress, Withdraw,
    WithdrawalDestination, WithdrawalFeeAmount, WithdrawalFeeEstimate, WithdrawalFeeQuery,
    WithdrawalRejection,
};
use serde_json::{json, Number};
use wiremock::matchers::{body_json, header, query_param};
use wiremock::{MockServer, Request, ResponseTemplate};

use super::{client, signed};

#[tokio::test]
async fn signs_transaction_list_and_fee_estimate_excluding_query() {
    let server = MockServer::start().await;
    signed("GET", "/accounts/v1/transaction")
        .and(query_param("transactionType", "Withdraw"))
        .and(query_param("tag", "test / ☃"))
        .and(query_param("limit", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"txId": "tx-demo"}])))
        .expect(1)
        .mount(&server)
        .await;

    signed("GET", "/accounts/v1/withdrawFeeEstimate")
        .and(query_param("symbol", "USDT"))
        .and(query_param("network", "ETH"))
        .and(query_param("accountId", "sub-test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"symbol":"USDT", "network":"ETH", "withdrawalFee":"0.001", "minimumWithdrawalAmount":1},
            {"symbol":"USD", "withdrawalFee":15, "minimumWithdrawalAmount":100}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/accounts/v1/withdrawFeeEstimate")
        .and(query_param("network", "invalid"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"message":"Invalid network symbol combination"})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let transactions = client.transactions();
    let listed = transactions
        .list(&TransactionQuery {
            limit: Some(2),
            transaction_type: Some(TransactionType::new("Withdraw")),
            tag: Some("test / ☃".into()),
            ..TransactionQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(listed, json!([{"txId": "tx-demo"}]));
    let estimate = transactions
        .withdrawal_fee_estimate(&WithdrawalFeeQuery {
            symbol: Some(Symbol::new("USDT")),
            network: Some(Network::new("ETH")),
            account_id: Some(AccountId::new("sub-test")),
        })
        .await
        .unwrap();
    let WithdrawalFeeEstimate::Fees(fees) = estimate else {
        panic!("expected fee records");
    };
    let [crypto, fiat] = fees.as_slice() else {
        panic!("expected two fee records");
    };
    assert!(matches!(&crypto.withdrawal_fee, WithdrawalFeeAmount::Text(fee) if fee == "0.001"));
    assert!(
        matches!(&fiat.withdrawal_fee, WithdrawalFeeAmount::Number(fee) if fee.as_u64() == Some(15))
    );
    let unavailable = transactions
        .withdrawal_fee_estimate(&WithdrawalFeeQuery {
            symbol: Some(Symbol::new("USDT")),
            network: Some(Network::new("invalid")),
            account_id: None,
        })
        .await
        .unwrap();
    assert!(
        matches!(unavailable, WithdrawalFeeEstimate::Unavailable { message } if message == "Invalid network symbol combination")
    );
}

#[tokio::test]
async fn serializes_crypto_and_fiat_withdrawals_without_decimal_rounding() {
    let server = MockServer::start().await;
    let precise: Number = "0.1234567890123456789".parse().unwrap();
    signed("POST", "/accounts/v1/transaction").and(header("content-type", "application/json"))
        .and(body_json(json!({
            "symbol":"USDT", "quantity":precise, "address":"test-wallet",
            "transactionType":"WITHDRAW", "networkType":"ETH", "currencyTag":"memo", "tag":"reference"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"txId":"crypto"})))
        .expect(1).mount(&server).await;
    signed("POST", "/accounts/v1/transaction").and(body_json(json!({
        "symbol":"USD", "quantity":25, "addressId":"bank-test", "transactionType":"WITHDRAW", "accountId":"sub-test"
    }))).respond_with(ResponseTemplate::new(200).set_body_json(json!({"txId":"fiat"})))
        .expect(1).mount(&server).await;

    let client = client(&server);
    let crypto = client
        .transactions()
        .withdraw(&Withdraw {
            symbol: Symbol::new("USDT"),
            quantity: precise,
            destination: WithdrawalDestination::Crypto {
                address: WalletAddress::new("test-wallet"),
                currency_tag: Some("memo".into()),
                network_type: Some(Network::new("ETH")),
            },
            account_id: None,
            message: None,
            tag: Some("reference".into()),
        })
        .await
        .unwrap();
    assert_eq!(crypto, json!({"txId":"crypto"}));
    let fiat = client
        .transactions()
        .withdraw(&Withdraw {
            symbol: Symbol::new("USD"),
            quantity: 25.into(),
            destination: WithdrawalDestination::Fiat {
                address_id: Some(BankingAddressId::new("bank-test")),
            },
            account_id: Some(AccountId::new("sub-test")),
            message: None,
            tag: None,
        })
        .await
        .unwrap();
    assert_eq!(fiat, json!({"txId":"fiat"}));
}

#[tokio::test]
async fn classifies_documented_withdrawal_rejections_without_exposing_the_body() {
    let server = MockServer::start().await;
    let cases = [
        (
            "address",
            json!({"message":"Please provide an address"}).to_string(),
            Some(WithdrawalRejection::AddressRequired),
        ),
        (
            "funds",
            json!({"message":"Insufficient Funds"}).to_string(),
            Some(WithdrawalRejection::InsufficientFunds),
        ),
        (
            "bank",
            json!({"message":"Multiple fiat address detected. Please provide an addressId"})
                .to_string(),
            Some(WithdrawalRejection::BankAddressIdRequired),
        ),
        (
            "unknown",
            json!({"message":"private account data"}).to_string(),
            None,
        ),
        ("malformed", "private account data".into(), None),
        (
            "large",
            json!({"message":"Insufficient Funds","other":"x".repeat(8192)}).to_string(),
            None,
        ),
    ];
    let client = client(&server);
    for (tag, body, expected) in cases {
        signed("POST", "/accounts/v1/transaction")
            .and(body_json(
                json!({"symbol":"USD","quantity":100,"transactionType":"WITHDRAW","tag":tag}),
            ))
            .respond_with(
                ResponseTemplate::new(400)
                    .insert_header("x-amzn-requestid", "trace-test")
                    .set_body_string(body),
            )
            .expect(1)
            .mount(&server)
            .await;
        let error = client
            .transactions()
            .withdraw(&Withdraw {
                symbol: Symbol::new("USD"),
                quantity: 100.into(),
                destination: WithdrawalDestination::Fiat { address_id: None },
                account_id: None,
                message: None,
                tag: Some(tag.into()),
            })
            .await
            .err()
            .unwrap();
        assert!(!format!("{error:?}").contains("private account data"));
        match (error, expected) {
            (ApiError::WithdrawalRejected { reason, request_id }, Some(expected)) => {
                assert_eq!(reason, expected);
                assert_eq!(request_id.as_deref(), Some("trace-test"));
            }
            (ApiError::Http { status, request_id }, None) => {
                assert_eq!(status.as_u16(), 400);
                assert_eq!(request_id.as_deref(), Some("trace-test"));
            }
            (error, expected) => {
                panic!("unexpected rejection for {tag}: {error:?}; wanted {expected:?}")
            }
        }
    }
}

#[tokio::test]
async fn creates_a_transfer() {
    let server = MockServer::start().await;
    signed("POST", "/accounts/v1/transfer")
        .and(body_json(
            json!({"symbol":"USDT","quantity":100,"accountRecipientId":"sub-test"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"MessageId":"transfer-1"})))
        .expect(1)
        .mount(&server)
        .await;

    let result = client(&server)
        .transfers()
        .create(&CreateTransfer {
            symbol: Symbol::new("USDT"),
            quantity: 100.into(),
            route: TransferRoute::FromParent {
                account_recipient_id: AccountId::new("sub-test"),
            },
            tag: None,
        })
        .await
        .unwrap();
    assert_eq!(result, json!({"MessageId":"transfer-1"}));
}

#[tokio::test]
async fn reads_single_and_all_balances_and_usd_estimate() {
    let server = MockServer::start().await;
    let balance = json!({"symbol":"BTC", "availableBalance":2.25, "totalBalance":2.5});
    let tagged = json!({"symbol":"XRP","availableBalance":0,"totalBalance":0,"depositAddress":"test-address","tag":"123"});
    let credit = json!({"symbol":"USD","availableBalance":0,"totalBalance":0,"creditBalance":310});
    signed("GET", "/users/v1/userbalance")
        .and(query_param("symbol", "BTC"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&balance))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/users/v1/userbalance")
        .and(|req: &Request| req.url.query().is_none())
        .respond_with(ResponseTemplate::new(200).set_body_json([balance, tagged, credit]))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/users/v1/totalUB")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"usdTotal": 1250})))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let Balances::Single(balance) = client
        .balances()
        .list(Some(&Symbol::new("BTC")))
        .await
        .unwrap()
    else {
        panic!("expected a balance object");
    };
    assert_eq!(balance.symbol.as_str(), "BTC");
    assert_eq!(balance.available_balance.to_string(), "2.25");
    let Balances::All(balances) = client.balances().list(None).await.unwrap() else {
        panic!("expected a balance array");
    };
    let [_, tagged, credit] = balances.as_slice() else {
        panic!("expected all three balance records");
    };
    assert_eq!(tagged.tag.as_deref(), Some("123"));
    assert_eq!(
        credit.credit_balance.as_ref().and_then(Number::as_u64),
        Some(310)
    );
    assert_eq!(
        client
            .balances()
            .estimate_usd()
            .await
            .unwrap()
            .usd_total
            .as_u64(),
        Some(1250)
    );
}
