use std::cmp::Ordering;

use crate::error::AppError;

/// Minimal expiry helper used by the position and settlement flows.
/// It keeps the app from panicking when a live position references an
/// absolute expiry timestamp but there is no dedicated expiry module yet.
pub fn snap_expiry(_underlying: &str, _now: i64, _days: i64) -> i64 {
    _now + _days.max(1) * 86_400
}

pub fn snap_expiry_for_value(_underlying: &str, value: &str) -> String {
    value.to_string()
}

/// Rejects an option leg that expired before `now` (both unix seconds; `now`
/// is the current ledger time). An expiry equal to `now` is still settleable
/// and is accepted.
pub fn validate_leg_expiry(expiry: i64, now: i64) -> Result<(), AppError> {
    if expiry < now {
        return Err(AppError::validation("expiry", "must not be in the past"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_expiries_before_now_are_rejected() {
        let err = validate_leg_expiry(999, 1_000).unwrap_err();
        assert_eq!(err.code.as_deref(), Some("validation_failed"));
        assert!(validate_leg_expiry(1_000, 1_000).is_ok());
        assert!(validate_leg_expiry(1_001, 1_000).is_ok());
    }
}
