use reqwest::StatusCode;

pub type Result<T> = std::result::Result<T, ApiError>;

/// A documented Aquanow withdrawal rejection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WithdrawalRejection {
    #[error("a destination address is required")]
    AddressRequired,
    #[error("insufficient funds")]
    InsufficientFunds,
    #[error("multiple fiat addresses exist; a bank address ID is required")]
    BankAddressIdRequired,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ApiError {
    #[error("Aquanow API key and secret key are required")]
    MissingCredentials,
    #[error("invalid Aquanow API key header")]
    InvalidApiKey,
    #[error("base URL must be an HTTPS origin (HTTP is allowed for loopback only)")]
    InvalidBaseUrl,
    #[error("system clock is before the Unix epoch")]
    Clock(#[source] std::time::SystemTimeError),
    #[error("could not encode the Aquanow request")]
    Encode,
    #[error("Aquanow HTTP request failed")]
    Transport(#[source] reqwest::Error),
    #[error("Aquanow returned HTTP {status}")]
    Http {
        status: StatusCode,
        request_id: Option<String>,
    },
    #[error("Aquanow rejected the withdrawal (HTTP 400): {reason}")]
    WithdrawalRejected {
        reason: WithdrawalRejection,
        request_id: Option<String>,
    },
    #[error("could not decode the Aquanow response")]
    Decode,
}

impl ApiError {
    pub(crate) fn transport(error: reqwest::Error) -> Self {
        Self::Transport(error.without_url())
    }
}
