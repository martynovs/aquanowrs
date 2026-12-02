use serde::Deserialize;
use serde_json::Number;

use crate::{client::NO_QUERY, AquanowClient, Result, Symbol};

pub struct UserBalances<'a> {
    client: &'a AquanowClient,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub symbol: Symbol,
    pub available_balance: Number,
    pub total_balance: Number,
    pub credit_balance: Option<Number>,
    pub pending_transfer: Option<Number>,
    pub pending: Option<Number>,
    pub available: Option<Number>,
    /// A deposit address or the API's placeholder.
    pub deposit_address: Option<String>,
    /// A tag or memo required by some deposit addresses.
    pub tag: Option<String>,
    pub updated_at: Option<u64>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub enum Balances {
    All(Vec<Balance>),
    Single(Box<Balance>),
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsdBalance {
    pub usd_total: Number,
}

impl<'a> UserBalances<'a> {
    pub(crate) fn new(client: &'a AquanowClient) -> Self {
        Self { client }
    }

    /// Omit the symbol to fetch all balances.
    pub async fn list(&self, symbol: Option<&Symbol>) -> Result<Balances> {
        let query = symbol.map(|symbol| [("symbol", symbol.as_str())]);
        self.client
            .get(
                "/users/v1/userbalance",
                query.as_ref().map_or(&NO_QUERY[..], |q| &q[..]),
            )
            .await
    }

    pub async fn estimate_usd(&self) -> Result<UsdBalance> {
        self.client.get("/users/v1/totalUB", &NO_QUERY).await
    }
}
