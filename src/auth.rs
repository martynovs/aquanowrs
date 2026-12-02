use std::fmt::Write as _;

use hmac::{Hmac, KeyInit, Mac};
use reqwest::{header::HeaderValue, Method};
use serde::Serialize;
use sha2::Sha384;

use crate::SecretKey;

pub(crate) type SigningMac = Hmac<Sha384>;

pub(crate) fn signing_mac(secret: &SecretKey) -> SigningMac {
    SigningMac::new_from_slice(secret.as_str().as_bytes()).expect("HMAC accepts any key length")
}

/// Aquanow signs compact JSON in field order, with no query or body.
pub(crate) fn signature(
    mut mac: SigningMac,
    method: &Method,
    path: &str,
    nonce: &str,
) -> HeaderValue {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SignatureContent<'a> {
        http_method: &'a str,
        path: &'a str,
        nonce: &'a str,
    }

    let content = serde_json::to_vec(&SignatureContent {
        http_method: method.as_str(),
        path,
        nonce,
    })
    .expect("serialization of strings cannot fail");

    mac.update(&content);

    let mut hex = String::with_capacity(96);
    for byte in mac.finalize().into_bytes() {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    let mut value = HeaderValue::from_str(&hex).expect("hex is a valid header");
    value.set_sensitive(true);
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_aquanow_json_with_hmac_sha384() {
        assert_eq!(
            signature(
                signing_mac(&SecretKey::new("test-secret")),
                &Method::POST,
                "/accounts/v1/transaction",
                "1700000000123",
            ),
            "65fee16bbfdcae38370334fa3b845e4921ee315b834f8665f5309eadd535fc74c1f4721a23140200bff3939739b16954"
        );
    }
}
