use crate::{AquanowClient, Result, Ticker};

pub struct MarketData<'a> {
    client: &'a AquanowClient,
}

impl<'a> MarketData<'a> {
    pub(crate) fn new(client: &'a AquanowClient) -> Self {
        Self { client }
    }

    /// Fetch supported market data and trading pairs without sending credentials.
    pub async fn available_symbols(&self) -> Result<Vec<Ticker>> {
        self.client.public_get("/availablesymbols").await
    }
}
