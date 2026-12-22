//! Fuzz target: settlement price validation and TWAP determination.
//!
//! Properties asserted:
//! - `validate_price` accepts exactly the finite, strictly positive prices
//! - `determine` never yields a price from a window with a non-positive one
#![no_main]
use libfuzzer_sys::fuzz_target;
use zenith_backend::settlement_price::{determine, validate_price, PriceObservation};

fuzz_target!(|prices: Vec<i64>| {
    let prices: Vec<i64> = prices.into_iter().take(256).collect();
    for &price in &prices {
        // Reinterpreting the bits also reaches NaN and the infinities.
        for value in [price as f64, f64::from_bits(price as u64)] {
            assert_eq!(validate_price(value).is_ok(), value.is_finite() && value > 0.0);
        }
    }

    let has_non_positive = prices.iter().any(|&price| price <= 0);
    let observations = prices
        .into_iter()
        .enumerate()
        .map(|(index, price)| PriceObservation { ledger: index as u32, price: price as i128, source: "fuzz".into() })
        .collect();
    // The bounds deliberately admit non-positive prices.
    let result = determine(observations, vec![], 0, 255, -1_000_000, 1_000_000, 10);
    if has_non_positive {
        assert!(result.is_err());
    } else if let Ok(settlement) = result {
        assert!(settlement.price > 0);
    }
});
