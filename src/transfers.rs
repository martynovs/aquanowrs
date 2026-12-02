use reqwest::Method;
use serde::Serialize;
use serde_json::{Number, Value};

use crate::{AccountId, AquanowClient, Result, Symbol};

pub struct Transfers<'a> {
    client: &'a AquanowClient,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTransfer {
    pub symbol: Symbol,
    pub quantity: Number,
    #[serde(flatten)]
    pub route: TransferRoute,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum TransferRoute {
    FromParent {
        account_recipient_id: AccountId,
    },
    ToParent {
        account_sender_id: AccountId,
    },
    Between {
        account_sender_id: AccountId,
        account_recipient_id: AccountId,
    },
}

impl<'a> Transfers<'a> {
    pub(crate) fn new(client: &'a AquanowClient) -> Self {
        Self { client }
    }

    pub async fn create(&self, request: &CreateTransfer) -> Result<Value> {
        self.client
            .mutate(Method::POST, "/accounts/v1/transfer", request)
            .await
    }
}
