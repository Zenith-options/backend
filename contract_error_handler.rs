// src/chain/error_handler.rs - Issue #354
// Preserve contract error codes and diagnostic events

use soroban_sdk::xdr::{ScError, ScErrorCode};

/// Catalogue code and message for failures with no more specific mapping.
const UNKNOWN: (&str, &str) = ("UNKNOWN", "An error occurred");

#[derive(Debug, Clone)]
pub struct ContractErrorInfo {
    /// Stable code from `docs/error-codes.json`.
    pub code: &'static str,
    /// User-facing message. Never contains host internals.
    pub message: String,
    /// Number the contract itself raised, for `ScError::Contract` failures.
    pub contract_code: Option<u32>,
    pub diagnostic_events: Vec<String>,
}

/// Map a Soroban failure to its catalogue code and user-facing message.
///
/// `ScError::Contract` numbers are only meaningful for the contract that raised
/// them (the options and oracle contracts both start at 1), so they keep the
/// generic message and are exposed through `ContractErrorInfo::contract_code`.
fn describe(error: &ScError) -> (&'static str, &'static str) {
    match error {
        // The host failed, not the caller's request.
        ScError::Auth(ScErrorCode::InternalError) | ScError::Value(ScErrorCode::InternalError) => {
            UNKNOWN
        }
        ScError::Auth(_) => (
            "AUTH_FAILURE",
            "The contract authorization is missing, invalid, or expired",
        ),
        ScError::Value(_) => ("INVALID_REQUEST", "The contract rejected an argument"),
        // Raised when the contract instance or its code is not on the ledger.
        ScError::Storage(ScErrorCode::MissingValue) => (
            "CONTRACT_NOT_FOUND",
            "The contract does not exist or is not deployed",
        ),
        ScError::Budget(ScErrorCode::ExceededLimit) => (
            "BUDGET_EXCEEDED",
            "The contract call exceeds the network resource budget",
        ),
        _ => UNKNOWN,
    }
}

pub fn extract_contract_error(error: &ScError) -> ContractErrorInfo {
    let (code, message) = describe(error);

    ContractErrorInfo {
        code,
        message: message.to_string(),
        contract_code: match error {
            ScError::Contract(number) => Some(*number),
            _ => None,
        },
        diagnostic_events: vec![], // Populated from debug logs
    }
}

pub async fn invoke_contract_with_error_handling(
    client: &SorobanClient,
    contract_id: &str,
    method: &str,
    args: &[Value],
) -> Result<Response, ContractErrorInfo> {
    match client.invoke(contract_id, method, args).await {
        Ok(result) => Ok(result),
        Err(e) => {
            let error_info = extract_contract_error(&e);

            // Log diagnostic events at debug level for operators
            log::debug!(
                "Contract invocation failed - Code: {}, Error: {:?}",
                error_info.code,
                e
            );

            Err(error_info)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_variants_have_distinct_catalogue_codes_and_messages() {
        let cases = [
            (ScError::Auth(ScErrorCode::InvalidAction), "AUTH_FAILURE"),
            (ScError::Value(ScErrorCode::InvalidInput), "INVALID_REQUEST"),
            (
                ScError::Storage(ScErrorCode::MissingValue),
                "CONTRACT_NOT_FOUND",
            ),
            (
                ScError::Budget(ScErrorCode::ExceededLimit),
                "BUDGET_EXCEEDED",
            ),
        ];

        let catalogue = include_str!("docs/error-codes.json");
        let mut messages = std::collections::HashSet::from([UNKNOWN.1.to_string()]);
        for (error, code) in cases {
            let info = extract_contract_error(&error);
            assert_eq!(info.code, code, "{error:?}");
            assert!(
                catalogue.contains(&format!("\"code\":\"{code}\"")),
                "{code} is not in the catalogue"
            );
            assert!(messages.insert(info.message), "duplicate message: {code}");
        }
    }

    #[test]
    fn unmapped_variants_use_the_generic_fallback() {
        for error in [
            ScError::WasmVm(ScErrorCode::InvalidAction),
            ScError::Storage(ScErrorCode::InternalError),
            ScError::Auth(ScErrorCode::InternalError),
            ScError::Value(ScErrorCode::InternalError),
        ] {
            let info = extract_contract_error(&error);
            assert_eq!((info.code, info.message.as_str()), UNKNOWN, "{error:?}");
            assert_eq!(info.contract_code, None);
        }
    }

    #[test]
    fn contract_errors_keep_their_number() {
        let info = extract_contract_error(&ScError::Contract(13));
        assert_eq!((info.code, info.message.as_str()), UNKNOWN);
        assert_eq!(info.contract_code, Some(13));
    }
}
