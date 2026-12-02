use aquanow::{
    AccountId, ApiKey, ApiKeyId, BankingAddressId, Network, OrderId, PageToken, QuoteId, SecretKey,
    Symbol, Ticker, TransactionHash, TransactionId, TransactionType, WalletAddress,
};

#[test]
fn domain_wrappers_preserve_the_exact_input() {
    let value = "example /+☃";
    for actual in [
        ApiKey::new(value).as_str(),
        SecretKey::new(value).as_str(),
        AccountId::new(value).as_str(),
        ApiKeyId::new(value).as_str(),
        BankingAddressId::new(value).as_str(),
        Network::new(value).as_str(),
        OrderId::new(value).as_str(),
        PageToken::new(value).as_str(),
        QuoteId::new(value).as_str(),
        Symbol::new(value).as_str(),
        Ticker::new(value).as_str(),
        TransactionHash::new(value).as_str(),
        TransactionId::new(value).as_str(),
        TransactionType::new(value).as_str(),
        WalletAddress::new(value).as_str(),
    ] {
        assert_eq!(actual, value);
    }
}
