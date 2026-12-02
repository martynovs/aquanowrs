use std::cmp::Ordering;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

use crate::{ApiError, AquanowClient, OrderId, PageToken, QuoteId, Result, Symbol, Ticker};

const ORDER: &str = "/trades/v1/order";

pub struct Executions<'a> {
    client: &'a AquanowClient,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TradeSide {
    Buy,
    Sell,
}

/// Choose which side of the trade specifies the quantity.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TradeQuantity {
    DeliverQuantity(Number),
    ReceiveQuantity(Number),
}

impl TradeQuantity {
    fn query_pair(&self) -> (&'static str, String) {
        match self {
            Self::DeliverQuantity(quantity) => ("deliverQuantity", quantity.to_string()),
            Self::ReceiveQuantity(quantity) => ("receiveQuantity", quantity.to_string()),
        }
    }
}

/// A quantity for market, limit, or RFQ-create requests.
#[derive(Clone, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum OrderQuantity {
    Single(TradeQuantity),
    /// Aquanow uses the received quantity for a sell and the delivered quantity for a buy.
    Both {
        deliver_quantity: Number,
        receive_quantity: Number,
    },
}

impl From<TradeQuantity> for OrderQuantity {
    fn from(quantity: TradeQuantity) -> Self {
        Self::Single(quantity)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateOrder {
    pub ticker: Ticker,
    pub trade_side: TradeSide,
    #[serde(flatten)]
    pub strategy: OrderStrategy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username_ref: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(
    tag = "strategy",
    rename_all = "UPPERCASE",
    rename_all_fields = "camelCase"
)]
pub enum OrderStrategy {
    Fok {
        trade_price: Number,
        #[serde(flatten)]
        quantity: TradeQuantity,
    },
    Twap {
        trade_price: Number,
        trade_size: Number,
        /// Duration in seconds (Aquanow requires at least 300).
        trade_duration: u64,
    },
    Limit(LimitOrder),
    Gtc(LimitOrder),
    Gtd {
        #[serde(flatten)]
        order: LimitOrder,
        /// Unix time in milliseconds.
        expiration_time: u64,
    },
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitOrder {
    pub price_limit: Number,
    #[serde(flatten)]
    pub quantity: OrderQuantity,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketOrder {
    pub ticker: Ticker,
    pub trade_side: TradeSide,
    #[serde(flatten)]
    pub quantity: OrderQuantity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username_ref: Option<String>,
}

/// The outcome reported by Aquanow, not just the HTTP status.
#[derive(Clone)]
pub enum MarketOrderOutcome {
    Filled(MarketOrderReceipt),
    Unfilled(MarketOrderReceipt),
    Rejected(Value),
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketOrderReceipt {
    pub order_id: Option<OrderId>,
    pub receive_currency: Option<Symbol>,
    pub receive_quantity: Number,
    pub deliver_currency: Option<Symbol>,
    pub deliver_quantity: Number,
    pub fee: Option<Number>,
}

#[derive(Deserialize)]
enum MarketOrderAckKind {
    #[serde(rename = "marketOrderSubmitAck")]
    Submit,
}

#[derive(Deserialize)]
struct MarketOrderAck {
    #[serde(rename = "type")]
    _kind: MarketOrderAckKind,
    // Decode the payload after checking for an application-level error. Its
    // shape need not match a receipt when the request was rejected.
    payload: Option<Value>,
    error: Option<Value>,
}

impl MarketOrderAck {
    fn into_outcome(self) -> Result<MarketOrderOutcome> {
        if let Some(error) = self.error {
            return Ok(MarketOrderOutcome::Rejected(error));
        }
        let payload = self.payload.ok_or(ApiError::Decode)?;
        let receipt: MarketOrderReceipt =
            serde_json::from_value(payload).map_err(|_private| ApiError::Decode)?;
        match (
            quantity_sign(&receipt.receive_quantity),
            quantity_sign(&receipt.deliver_quantity),
        ) {
            (Ordering::Equal, Ordering::Equal) => Ok(MarketOrderOutcome::Unfilled(receipt)),
            (Ordering::Greater, Ordering::Greater)
                if receipt
                    .order_id
                    .as_ref()
                    .is_some_and(|id| !id.as_str().trim().is_empty()) =>
            {
                Ok(MarketOrderOutcome::Filled(receipt))
            }
            _ => Err(ApiError::Decode),
        }
    }
}

fn quantity_sign(number: &Number) -> Ordering {
    // Inspect the mantissa: converting to f64 could underflow a real fill to zero.
    let decimal = number.to_string();
    let mantissa = decimal
        .split(['e', 'E'])
        .next()
        .expect("a split includes its first field");
    if mantissa
        .bytes()
        .all(|byte| matches!(byte, b'0' | b'-' | b'.'))
    {
        Ordering::Equal
    } else if mantissa.starts_with('-') {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

#[derive(Clone)]
pub struct QuoteQuery {
    pub ticker: Ticker,
    pub trade_side: TradeSide,
    pub quantity: TradeQuantity,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateQuote {
    pub ticker: Ticker,
    pub trade_side: TradeSide,
    #[serde(flatten)]
    pub quantity: OrderQuantity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username_ref: Option<String>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderQuery {
    pub order_id: Option<OrderId>,
    /// Unix time in milliseconds.
    pub start_time: Option<u64>,
    /// Unix time in milliseconds.
    pub end_time: Option<u64>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderQueryV2 {
    #[serde(flatten)]
    pub filters: OrderQuery,
    pub expiration_start_time: Option<u64>,
    pub expiration_end_time: Option<u64>,
    pub open_orders: Option<bool>,
    pub starts_after: Option<PageToken>,
    pub strategy: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderPage {
    /// An array for list requests, or an object for an order ID lookup.
    pub data: Value,
    pub pagination: Option<OrderPagination>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderPagination {
    /// Follow this cursor even when `data` is an empty array.
    pub starts_after: Option<PageToken>,
}

// HTTP success alone does not establish an execution outcome.
#[derive(Deserialize)]
struct ExecutionAck {
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Value>,
    error: Option<Value>,
}

/// The server acknowledged or rejected the requested cancellation, execution, or expiry.
/// Confirmation is not a guarantee of settlement.
#[derive(Clone)]
pub enum ActionOutcome {
    Confirmed,
    Rejected(Value),
}

/// A create-order request can acknowledge an order or offer a quote instead.
#[derive(Clone)]
pub enum OrderSubmission {
    Accepted(OrderAcknowledgement),
    QuoteOffered(QuoteAcknowledgement),
    Unfilled(Value),
    Rejected(Value),
}

#[derive(Clone)]
pub struct OrderAcknowledgement {
    pub order_id: OrderId,
    /// The remaining fields vary by strategy; acceptance is not a fill.
    pub payload: Value,
}

#[derive(Clone)]
pub enum QuoteOutcome {
    Offered(QuoteAcknowledgement),
    Unavailable(Value),
    Rejected(Value),
}

#[derive(Clone)]
pub struct QuoteAcknowledgement {
    pub quote_id: QuoteId,
    pub price: Number,
    pub deliver_quantity: Number,
    pub receive_quantity: Number,
    /// Unix time in milliseconds. Check this before attempting to execute a quote.
    pub expire_time: u64,
    pub payload: Value,
}

impl QuoteAcknowledgement {
    fn from_payload(payload: Value) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct QuoteFields {
            quote_id: QuoteId,
            price: Number,
            deliver_quantity: Number,
            receive_quantity: Number,
            expire_time: u64,
        }

        let fields = QuoteFields::deserialize(&payload).map_err(|_private| ApiError::Decode)?;
        let positive_amounts = [
            &fields.price,
            &fields.deliver_quantity,
            &fields.receive_quantity,
        ]
        .into_iter()
        .all(|amount| quantity_sign(amount) == Ordering::Greater);
        if !positive_amounts
            || fields.expire_time == 0
            || fields.quote_id.as_str().trim().is_empty()
        {
            return Err(ApiError::Decode);
        }

        Ok(Self {
            quote_id: fields.quote_id,
            price: fields.price,
            deliver_quantity: fields.deliver_quantity,
            receive_quantity: fields.receive_quantity,
            expire_time: fields.expire_time,
            payload,
        })
    }
}

impl ExecutionAck {
    fn into_action_outcome(
        self,
        expected_kind: &str,
        id_key: &str,
        id: &str,
    ) -> Result<ActionOutcome> {
        if self.kind != expected_kind {
            return Err(ApiError::Decode);
        }
        if let Some(error) = self.error {
            return Ok(ActionOutcome::Rejected(error));
        }
        let payload = self.payload.ok_or(ApiError::Decode)?;
        if required_id(&payload, id_key)? != id {
            return Err(ApiError::Decode);
        }
        Ok(ActionOutcome::Confirmed)
    }

    fn into_order_submission(self) -> Result<OrderSubmission> {
        let is_quote = match self.kind.as_str() {
            "parentOrderSubmitAck" => false,
            "limitOrderAck" => true,
            _ => return Err(ApiError::Decode),
        };
        if let Some(error) = self.error {
            return Ok(OrderSubmission::Rejected(error));
        }
        let payload = self.payload.ok_or(ApiError::Decode)?;
        if has_zero_quantities(&payload) {
            return Ok(OrderSubmission::Unfilled(payload));
        }
        if is_quote {
            return QuoteAcknowledgement::from_payload(payload).map(OrderSubmission::QuoteOffered);
        }

        let order_id = required_id(&payload, "orderId")?;
        Ok(OrderSubmission::Accepted(OrderAcknowledgement {
            order_id: OrderId::new(order_id),
            payload,
        }))
    }

    fn into_quote_outcome(self, expected_kind: &str) -> Result<QuoteOutcome> {
        if self.kind != expected_kind {
            return Err(ApiError::Decode);
        }
        if let Some(error) = self.error {
            return Ok(QuoteOutcome::Rejected(error));
        }
        let payload = self.payload.ok_or(ApiError::Decode)?;
        if has_zero_quantities(&payload) {
            return Ok(QuoteOutcome::Unavailable(payload));
        }
        QuoteAcknowledgement::from_payload(payload).map(QuoteOutcome::Offered)
    }
}

fn required_id<'a>(payload: &'a Value, key: &str) -> Result<&'a str> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or(ApiError::Decode)
}

fn has_zero_quantities(payload: &Value) -> bool {
    ["receiveQuantity", "deliverQuantity"]
        .into_iter()
        .all(|key| {
            payload
                .get(key)
                .and_then(Value::as_number)
                .is_some_and(|quantity| quantity_sign(quantity) == Ordering::Equal)
        })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OrderRef<'a> {
    order_id: &'a OrderId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QuoteRef<'a> {
    quote_id: &'a QuoteId,
}

impl<'a> Executions<'a> {
    pub(crate) fn new(client: &'a AquanowClient) -> Self {
        Self { client }
    }

    pub async fn create_order(&self, order: &CreateOrder) -> Result<OrderSubmission> {
        let ack: ExecutionAck = self.client.mutate(Method::POST, ORDER, order).await?;
        ack.into_order_submission()
    }

    /// Aquanow reports an unfilled market order as HTTP 200 with both quantities zero.
    pub async fn create_market_order(&self, order: &MarketOrder) -> Result<MarketOrderOutcome> {
        let response: MarketOrderAck = self
            .client
            .mutate(Method::POST, "/trades/v1/market", order)
            .await?;
        response.into_outcome()
    }

    pub async fn cancel_order(&self, order_id: &OrderId) -> Result<ActionOutcome> {
        let ack: ExecutionAck = self
            .client
            .mutate(Method::DELETE, ORDER, &OrderRef { order_id })
            .await?;
        ack.into_action_outcome("parentOrderCancelAck", "orderId", order_id.as_str())
    }

    pub async fn get_quote(&self, query: &QuoteQuery) -> Result<QuoteOutcome> {
        let (key, value) = query.quantity.query_pair();
        let side = match query.trade_side {
            TradeSide::Buy => "buy",
            TradeSide::Sell => "sell",
        };
        let params = [
            ("ticker", query.ticker.as_str()),
            ("tradeSide", side),
            (key, &value),
        ];
        let ack: ExecutionAck = self.client.get("/trades/v1/getQuote", &params).await?;
        ack.into_quote_outcome("rfqGetQuoteAck")
    }

    pub async fn create_quote(&self, quote: &CreateQuote) -> Result<QuoteOutcome> {
        let ack: ExecutionAck = self
            .client
            .mutate(Method::POST, "/trades/v1/createQuote", quote)
            .await?;
        ack.into_quote_outcome("rfqCreateQuoteAck")
    }

    pub async fn execute_quote(&self, quote_id: &QuoteId) -> Result<ActionOutcome> {
        let ack: ExecutionAck = self
            .client
            .mutate(
                Method::POST,
                "/trades/v1/executeQuote",
                &QuoteRef { quote_id },
            )
            .await?;
        ack.into_action_outcome("rfqExecuteQuoteAck", "quoteId", quote_id.as_str())
    }

    pub async fn expire_quote(&self, quote_id: &QuoteId) -> Result<ActionOutcome> {
        let ack: ExecutionAck = self
            .client
            .mutate(
                Method::PUT,
                "/trades/v1/expireQuote",
                &QuoteRef { quote_id },
            )
            .await?;
        ack.into_action_outcome("rfqExpireQuoteAck", "quoteId", quote_id.as_str())
    }

    pub async fn orders(&self, query: &OrderQuery) -> Result<Value> {
        self.client.get(ORDER, query).await
    }

    pub async fn orders_v2(&self, query: &OrderQueryV2) -> Result<OrderPage> {
        self.client.get("/trades/v2/order", query).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ack(kind: &str, payload: Option<Value>, error: Option<Value>) -> ExecutionAck {
        ExecutionAck {
            kind: kind.into(),
            payload,
            error,
        }
    }

    #[test]
    fn order_acknowledgements_are_not_all_accepted_orders() {
        let empty = json!({"orderId":"test","deliverQuantity":0,"receiveQuantity":0});
        let rejection = json!({"message":"not filled"});
        let rejected = ack(
            "parentOrderSubmitAck",
            Some(empty.clone()),
            Some(rejection.clone()),
        );
        assert!(
            matches!(rejected.into_order_submission(), Ok(OrderSubmission::Rejected(error)) if error == rejection)
        );
        let unfilled = ack("parentOrderSubmitAck", Some(empty), None);
        assert!(matches!(
            unfilled.into_order_submission(),
            Ok(OrderSubmission::Unfilled(_))
        ));
        for (kind, payload) in [
            ("parentOrderCancelAck", Some(json!({"orderId":"test"}))),
            ("parentOrderSubmitAck", Some(json!({"orderId":" "}))),
            ("limitOrderAck", Some(json!({"orderId":"test"}))),
            ("limitOrderAck", None),
        ] {
            assert!(matches!(
                ack(kind, payload, None).into_order_submission(),
                Err(ApiError::Decode)
            ));
        }
    }

    #[test]
    fn action_confirmation_must_match_the_operation_and_target() {
        let rejection = json!({"message":"cannot cancel"});
        let rejected = ack("parentOrderCancelAck", None, Some(rejection.clone()));
        assert!(matches!(
            rejected.into_action_outcome("parentOrderCancelAck", "orderId", "wanted"),
            Ok(ActionOutcome::Rejected(error)) if error == rejection
        ));
        for (kind, payload) in [
            ("parentOrderSubmitAck", Some(json!({"orderId":"wanted"}))),
            ("parentOrderCancelAck", None),
            ("parentOrderCancelAck", Some(json!({"orderId":"other"}))),
        ] {
            assert!(matches!(
                ack(kind, payload, None).into_action_outcome(
                    "parentOrderCancelAck",
                    "orderId",
                    "wanted"
                ),
                Err(ApiError::Decode)
            ));
        }
    }

    #[test]
    fn quote_acknowledgement_needs_the_expected_kind_and_a_usable_offer() {
        let zero = Some(json!({"quoteId":"test","deliverQuantity":0,"receiveQuantity":0}));
        let response = ack("rfqCreateQuoteAck", zero, None);
        assert!(matches!(
            response.into_quote_outcome("rfqCreateQuoteAck"),
            Ok(QuoteOutcome::Unavailable(_))
        ));
        let wrong_kind = ack("limitOrderAck", Some(json!({"quoteId":"test"})), None);
        assert!(matches!(
            wrong_kind.into_quote_outcome("rfqCreateQuoteAck"),
            Err(ApiError::Decode)
        ));
        for payload in [
            None,
            Some(json!({"quoteId":"test"})),
            Some(
                json!({"quoteId":"test","price":5,"expireTime":1,"deliverQuantity":1,"receiveQuantity":0}),
            ),
            Some(
                json!({"quoteId":"test","price":5,"expireTime":0,"deliverQuantity":1,"receiveQuantity":2}),
            ),
            Some(
                json!({"quoteId":" ","price":5,"expireTime":1,"deliverQuantity":1,"receiveQuantity":2}),
            ),
        ] {
            let incomplete = ack("rfqCreateQuoteAck", payload, None);
            assert!(matches!(
                incomplete.into_quote_outcome("rfqCreateQuoteAck"),
                Err(ApiError::Decode)
            ));
        }
    }
}
