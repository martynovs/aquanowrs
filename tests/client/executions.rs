use aquanow::{
    ActionOutcome, ApiError, CreateOrder, CreateQuote, LimitOrder, MarketOrder, MarketOrderOutcome,
    OrderId, OrderQuantity, OrderQuery, OrderQueryV2, OrderStrategy, OrderSubmission, PageToken,
    QuoteId, QuoteOutcome, QuoteQuery, Ticker, TradeQuantity, TradeSide,
};
use serde_json::{json, Number, Value};
use wiremock::matchers::{body_json, query_param};
use wiremock::{MockServer, ResponseTemplate};

use super::{client, signed};

fn ack(kind: &str, payload: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"type":kind, "payload":payload}))
}

#[tokio::test]
async fn submits_all_documented_order_strategies() {
    let server = MockServer::start().await;
    let client = client(&server);
    let limit = LimitOrder {
        price_limit: 16780.into(),
        quantity: TradeQuantity::DeliverQuantity(50.into()).into(),
    };
    let cases = [
        (
            OrderStrategy::Fok {
                trade_price: 56117.into(),
                quantity: TradeQuantity::ReceiveQuantity(1.into()),
            },
            json!({"strategy":"FOK","tradePrice":56117,"receiveQuantity":1}),
        ),
        (
            OrderStrategy::Twap {
                trade_price: 8368.into(),
                trade_size: 2.into(),
                trade_duration: 400,
            },
            json!({"strategy":"TWAP","tradePrice":8368,"tradeSize":2,"tradeDuration":400}),
        ),
        (
            OrderStrategy::Limit(limit.clone()),
            json!({"strategy":"LIMIT","priceLimit":16780,"deliverQuantity":50}),
        ),
        (
            OrderStrategy::Gtc(LimitOrder {
                quantity: OrderQuantity::Both {
                    deliver_quantity: 50.into(),
                    receive_quantity: 1.into(),
                },
                ..limit.clone()
            }),
            json!({"strategy":"GTC","priceLimit":16780,"deliverQuantity":50,"receiveQuantity":1}),
        ),
        (
            OrderStrategy::Gtd {
                order: limit,
                expiration_time: 1_700_000_000_000,
            },
            json!({"strategy":"GTD","priceLimit":16780,"deliverQuantity":50,"expirationTime":1_700_000_000_000_u64}),
        ),
    ];
    for (strategy, mut body) in cases {
        body["ticker"] = json!("BTC-USD");
        body["tradeSide"] = json!("buy");
        let offers_quote = matches!(&strategy, OrderStrategy::Limit(_));
        let reply = if offers_quote {
            ack(
                "limitOrderAck",
                &json!({
                    "quoteId":"limit-quote","expireTime":1_700_000_000_000_u64,"price":50,
                    "receiveQuantity":1,"deliverQuantity":50
                }),
            )
        } else {
            ack("parentOrderSubmitAck", &json!({"orderId":"test-order"}))
        };
        signed("POST", "/trades/v1/order")
            .and(body_json(body))
            .respond_with(reply)
            .expect(1)
            .mount(&server)
            .await;
        let response = client
            .executions()
            .create_order(&CreateOrder {
                ticker: Ticker::new("BTC-USD"),
                trade_side: TradeSide::Buy,
                strategy,
                username_ref: None,
            })
            .await
            .unwrap();
        match (offers_quote, response) {
            (true, OrderSubmission::QuoteOffered(quote)) => {
                assert_eq!(quote.quote_id.as_str(), "limit-quote");
            }
            (false, OrderSubmission::Accepted(order)) => {
                assert_eq!(order.order_id.as_str(), "test-order");
            }
            _ => panic!("unexpected order submission outcome"),
        }
    }
}

#[tokio::test]
async fn submits_market_orders_and_cancels_orders() {
    let server = MockServer::start().await;
    signed("POST", "/trades/v1/market")
        .and(body_json(json!({"ticker":"BTC-USD","tradeSide":"sell","receiveQuantity":100,"deliverQuantity":2,"usernameRef":"sub"})))
        .respond_with(ack("marketOrderSubmitAck", &json!({"receiveQuantity":0,"deliverQuantity":0})))
        .expect(1).mount(&server).await;
    signed("DELETE", "/trades/v1/order")
        .and(body_json(json!({"orderId":"test-order"})))
        .respond_with(ack(
            "parentOrderCancelAck",
            &json!({"orderId":"test-order"}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let executions = client.executions();
    let order = executions
        .create_market_order(&MarketOrder {
            ticker: Ticker::new("BTC-USD"),
            trade_side: TradeSide::Sell,
            quantity: OrderQuantity::Both {
                deliver_quantity: 2.into(),
                receive_quantity: 100.into(),
            },
            username_ref: Some("sub".into()),
        })
        .await
        .unwrap();
    let MarketOrderOutcome::Unfilled(receipt) = order else {
        panic!("expected a market order without a fill");
    };
    assert_eq!(receipt.receive_quantity.as_u64(), Some(0));
    assert_eq!(receipt.deliver_quantity.as_u64(), Some(0));
    assert!(matches!(
        executions.cancel_order(&OrderId::new("test-order")).await,
        Ok(ActionOutcome::Confirmed)
    ));
}

#[tokio::test]
async fn distinguishes_filled_rejected_and_inconclusive_market_orders() {
    let server = MockServer::start().await;
    let tiny: Number = "1e-500".parse().unwrap();
    let cases = [
        (
            "filled",
            json!({"type":"marketOrderSubmitAck","payload":{"orderId":"market-order","receiveQuantity":tiny,"deliverQuantity":2}}),
        ),
        (
            "rejected",
            json!({"type":"marketOrderSubmitAck","payload":{"details":"no fill attempted"},"error":{"message":"not allowed"}}),
        ),
        ("missing", json!({"type":"marketOrderSubmitAck"})),
        (
            "malformed",
            json!({"type":"marketOrderSubmitAck","payload":{"receiveQuantity":"not numeric","deliverQuantity":2}}),
        ),
        (
            "inconsistent",
            json!({"type":"marketOrderSubmitAck","payload":{"receiveQuantity":0,"deliverQuantity":2}}),
        ),
        (
            "negative",
            json!({"type":"marketOrderSubmitAck","payload":{"orderId":"market-order","receiveQuantity":-1,"deliverQuantity":2}}),
        ),
        (
            "no-id",
            json!({"type":"marketOrderSubmitAck","payload":{"receiveQuantity":1,"deliverQuantity":2}}),
        ),
        (
            "unidentified",
            json!({"payload":{"receiveQuantity":1,"deliverQuantity":2}}),
        ),
        (
            "wrong-ack",
            json!({"type":"parentOrderSubmitAck","payload":{"receiveQuantity":1,"deliverQuantity":2}}),
        ),
    ];

    let client = client(&server);
    for (reference, response) in cases {
        signed("POST", "/trades/v1/market")
            .and(body_json(json!({
                "ticker":"BTC-USD","tradeSide":"buy","deliverQuantity":2,"usernameRef":reference
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .expect(1)
            .mount(&server)
            .await;
        let result = client
            .executions()
            .create_market_order(&MarketOrder {
                ticker: Ticker::new("BTC-USD"),
                trade_side: TradeSide::Buy,
                quantity: TradeQuantity::DeliverQuantity(2.into()).into(),
                username_ref: Some(reference.into()),
            })
            .await;
        match (reference, result) {
            ("filled", Ok(MarketOrderOutcome::Filled(receipt))) => {
                assert_eq!(receipt.receive_quantity, tiny);
            }
            ("rejected", Ok(MarketOrderOutcome::Rejected(error))) => {
                assert_eq!(error, json!({"message":"not allowed"}));
            }
            (
                "missing" | "malformed" | "inconsistent" | "negative" | "no-id" | "unidentified"
                | "wrong-ack",
                Err(ApiError::Decode),
            ) => {}
            _ => panic!("unexpected market order response for {reference}"),
        }
    }
}

#[tokio::test]
async fn requests_creates_executes_and_expires_quotes() {
    let server = MockServer::start().await;
    let precise: Number = "0.0001234567890123456789".parse().unwrap();
    signed("GET", "/trades/v1/getQuote")
        .and(query_param("ticker", "BTC-USD"))
        .and(query_param("tradeSide", "buy"))
        .and(query_param("deliverQuantity", "0.0001234567890123456789"))
        .respond_with(ack(
            "rfqGetQuoteAck",
            &json!({
                "quoteId":"quote-1","price":1500,"expireTime":1_700_000_000_000_u64,
                "deliverQuantity":2,"receiveQuantity":3,
            }),
        ))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/trades/v1/getQuote")
        .and(query_param("tradeSide", "sell"))
        .and(query_param("receiveQuantity", "5"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"type":"rfqGetQuoteAck","error":{"message":"not available"}}),
            ),
        )
        .expect(1)
        .mount(&server)
        .await;
    signed("POST", "/trades/v1/createQuote")
        .and(body_json(
            json!({"ticker":"ETH-CAD","tradeSide":"buy","receiveQuantity":2,"deliverQuantity":1000}),
        ))
        .respond_with(ack("rfqCreateQuoteAck", &json!({
            "quoteId":"quote-2","price":500,"expireTime":1_700_000_000_000_u64,
            "deliverQuantity":1000,"receiveQuantity":2,
        })))
        .expect(1)
        .mount(&server)
        .await;
    signed("POST", "/trades/v1/executeQuote")
        .and(body_json(json!({"quoteId":"quote-1"})))
        .respond_with(ack("rfqExecuteQuoteAck", &json!({"quoteId":"quote-1"})))
        .expect(1)
        .mount(&server)
        .await;
    signed("PUT", "/trades/v1/expireQuote")
        .and(body_json(json!({"quoteId":"quote-2"})))
        .respond_with(ack("rfqExpireQuoteAck", &json!({"quoteId":"quote-2"})))
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let executions = client.executions();
    let quote = executions
        .get_quote(&QuoteQuery {
            ticker: Ticker::new("BTC-USD"),
            trade_side: TradeSide::Buy,
            quantity: TradeQuantity::DeliverQuantity(precise),
        })
        .await
        .unwrap();
    assert!(matches!(quote, QuoteOutcome::Offered(quote) if quote.quote_id.as_str() == "quote-1"));
    let quote = executions
        .get_quote(&QuoteQuery {
            ticker: Ticker::new("BTC-USD"),
            trade_side: TradeSide::Sell,
            quantity: TradeQuantity::ReceiveQuantity(5.into()),
        })
        .await
        .unwrap();
    assert!(
        matches!(quote, QuoteOutcome::Rejected(error) if error == json!({"message":"not available"}))
    );
    let quote = executions
        .create_quote(&CreateQuote {
            ticker: Ticker::new("ETH-CAD"),
            trade_side: TradeSide::Buy,
            quantity: OrderQuantity::Both {
                deliver_quantity: 1000.into(),
                receive_quantity: 2.into(),
            },
            username_ref: None,
        })
        .await
        .unwrap();
    assert!(matches!(quote, QuoteOutcome::Offered(quote) if quote.quote_id.as_str() == "quote-2"));
    assert!(matches!(
        executions.execute_quote(&QuoteId::new("quote-1")).await,
        Ok(ActionOutcome::Confirmed)
    ));
    assert!(matches!(
        executions.expire_quote(&QuoteId::new("quote-2")).await,
        Ok(ActionOutcome::Confirmed)
    ));
}

#[tokio::test]
async fn queries_orders_and_keeps_empty_page_cursors() {
    let server = MockServer::start().await;
    signed("GET", "/trades/v1/order")
        .and(query_param("orderId", "order-test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"orderId":"order-test"})))
        .expect(1)
        .mount(&server)
        .await;
    signed("GET", "/trades/v2/order")
        .and(query_param("openOrders", "true"))
        .and(query_param("startsAfter", "prev /+"))
        .and(query_param("startTime", "1700000000000"))
        .and(query_param("strategy", "LIMIT"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data":[],"pagination":{"startsAfter":"next /+"}})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let executions = client.executions();
    let single = executions
        .orders(&OrderQuery {
            order_id: Some(OrderId::new("order-test")),
            ..OrderQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(single, json!({"orderId":"order-test"}));
    let page = executions
        .orders_v2(&OrderQueryV2 {
            filters: OrderQuery {
                start_time: Some(1_700_000_000_000),
                ..OrderQuery::default()
            },
            open_orders: Some(true),
            starts_after: Some(PageToken::new("prev /+")),
            strategy: Some("LIMIT".into()),
            ..OrderQueryV2::default()
        })
        .await
        .unwrap();
    assert_eq!(page.data, json!([]));
    assert_eq!(
        page.pagination.unwrap().starts_after,
        Some(PageToken::new("next /+"))
    );
}
