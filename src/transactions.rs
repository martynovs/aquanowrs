use reqwest::{Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

use crate::{
    client::{decode, request_id},
    AccountId, ApiError, AquanowClient, BankingAddressId, Network, Result, Symbol, TransactionHash,
    TransactionId, TransactionType, WalletAddress, WithdrawalRejection,
};

const TRANSACTION: &str = "/accounts/v1/transaction";

pub struct Transactions<'a> {
    client: &'a AquanowClient,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionQuery {
    /// Aquanow accepts at most 1000 records per request.
    pub limit: Option<u16>,
    pub transaction_type: Option<TransactionType>,
    /// Unix time in milliseconds.
    pub start_time: Option<u64>,
    /// Unix time in milliseconds.
    pub end_time: Option<u64>,
    pub tx_id: Option<TransactionId>,
    pub tx_hash: Option<TransactionHash>,
    pub address: Option<WalletAddress>,
    pub tag: Option<String>,
    pub account_id: Option<AccountId>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WithdrawalFeeQuery {
    pub symbol: Option<Symbol>,
    pub network: Option<Network>,
    pub account_id: Option<AccountId>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub enum WithdrawalFeeEstimate {
    Fees(Vec<WithdrawalFee>),
    /// Aquanow can return an informational message on HTTP 200 instead of fees.
    Unavailable {
        message: String,
    },
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WithdrawalFee {
    pub symbol: Symbol,
    pub network: Option<Network>,
    pub withdrawal_fee: WithdrawalFeeAmount,
    pub minimum_withdrawal_amount: Number,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub enum WithdrawalFeeAmount {
    Number(Number),
    Text(String),
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Withdraw {
    pub symbol: Symbol,
    pub quantity: Number,
    #[serde(flatten)]
    pub destination: WithdrawalDestination,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<AccountId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum WithdrawalDestination {
    Crypto {
        address: WalletAddress,
        #[serde(skip_serializing_if = "Option::is_none")]
        currency_tag: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        network_type: Option<Network>,
    },
    Fiat {
        /// Omit when the account has only one bank destination.
        #[serde(skip_serializing_if = "Option::is_none")]
        address_id: Option<BankingAddressId>,
    },
}

#[derive(Serialize)]
struct WithdrawalBody<'a> {
    #[serde(rename = "transactionType")]
    transaction_type: &'static str,
    #[serde(flatten)]
    withdrawal: &'a Withdraw,
}

async fn withdrawal_rejection(response: &mut Response) -> Option<WithdrawalRejection> {
    #[derive(Deserialize)]
    struct Rejection {
        message: String,
    }

    // Only classify small, documented messages. Never carry the wire body into errors.
    const MAX_ERROR_BODY: usize = 8 * 1024;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_ERROR_BODY - body.len() {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let rejection: Rejection = serde_json::from_slice(&body).ok()?;
    match rejection.message.as_str() {
        "Please provide an address" => Some(WithdrawalRejection::AddressRequired),
        "Insufficient Funds" => Some(WithdrawalRejection::InsufficientFunds),
        "Multiple fiat address detected. Please provide an addressId" => {
            Some(WithdrawalRejection::BankAddressIdRequired)
        }
        _ => None,
    }
}

impl<'a> Transactions<'a> {
    pub(crate) fn new(client: &'a AquanowClient) -> Self {
        Self { client }
    }

    /// Depending on the filters, Aquanow can return an object or an array.
    pub async fn list(&self, query: &TransactionQuery) -> Result<Value> {
        self.client.get(TRANSACTION, query).await
    }

    /// Request a withdrawal. The response is not a guarantee of settlement.
    ///
    /// Documented HTTP 400 rejections are exposed as `ApiError::WithdrawalRejected`;
    /// unknown errors still expose only the status and request ID.
    pub async fn withdraw(&self, withdrawal: &Withdraw) -> Result<Value> {
        let body = WithdrawalBody {
            transaction_type: "WITHDRAW",
            withdrawal,
        };
        let mut response = self
            .client
            .send_json(Method::POST, TRANSACTION, &body)
            .await?;
        if response.status() == StatusCode::BAD_REQUEST {
            if let Some(reason) = withdrawal_rejection(&mut response).await {
                return Err(ApiError::WithdrawalRejected {
                    reason,
                    request_id: request_id(&response),
                });
            }
        }
        decode(response).await
    }

    /// Aquanow examples include decimal strings, numbers, and informational objects.
    pub async fn withdrawal_fee_estimate(
        &self,
        query: &WithdrawalFeeQuery,
    ) -> Result<WithdrawalFeeEstimate> {
        self.client
            .get("/accounts/v1/withdrawFeeEstimate", query)
            .await
    }
}
