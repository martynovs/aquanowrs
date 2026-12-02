#![doc = include_str!("../README.md")]

mod api_keys;
mod auth;
mod balances;
mod client;
mod error;
mod executions;
mod market_data;
mod transactions;
mod transfers;
mod types;

pub use api_keys::{
    ApiKeyRecord, ApiKeyTarget, ApiKeyUsage, ApiKeyUsageReport, ApiKeys, CreatedApiKey,
};
pub use balances::{Balance, Balances, UsdBalance, UserBalances};
pub use client::{AquanowClient, AquanowClientBuilder};
pub use error::{ApiError, Result, WithdrawalRejection};
pub use executions::{
    ActionOutcome, CreateOrder, CreateQuote, Executions, LimitOrder, MarketOrder,
    MarketOrderOutcome, MarketOrderReceipt, OrderAcknowledgement, OrderPage, OrderPagination,
    OrderQuantity, OrderQuery, OrderQueryV2, OrderStrategy, OrderSubmission, QuoteAcknowledgement,
    QuoteOutcome, QuoteQuery, TradeQuantity, TradeSide,
};
pub use market_data::MarketData;
pub use transactions::{
    TransactionQuery, Transactions, Withdraw, WithdrawalDestination, WithdrawalFee,
    WithdrawalFeeAmount, WithdrawalFeeEstimate, WithdrawalFeeQuery,
};
pub use transfers::{CreateTransfer, TransferRoute, Transfers};
pub use types::{
    AccountId, ApiKey, ApiKeyId, BankingAddressId, Network, OrderId, PageToken, QuoteId, SecretKey,
    Symbol, Ticker, TransactionHash, TransactionId, TransactionType, WalletAddress,
};
