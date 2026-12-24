#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 40 {
        return;
    }

    let mut bytes = [0u8; 8];

    bytes.copy_from_slice(&data[0..8]);
    let spot = f64::from_le_bytes(bytes);

    bytes.copy_from_slice(&data[8..16]);
    let strike = f64::from_le_bytes(bytes);

    bytes.copy_from_slice(&data[16..24]);
    let rate = f64::from_le_bytes(bytes);

    bytes.copy_from_slice(&data[24..32]);
    let sigma = f64::from_le_bytes(bytes);

    bytes.copy_from_slice(&data[32..40]);
    let t = f64::from_le_bytes(bytes);

    let is_call = data.get(40).copied().unwrap_or(0) % 2 == 0;

    match black_scholes(spot, strike, rate, sigma, t, is_call) {
        Ok(price) => {
            assert!(
                price.is_finite(),
                "Black-Scholes returned non-finite price {price} for inputs: spot={spot}, strike={strike}, rate={rate}, sigma={sigma}, t={t}, is_call={is_call}"
            );
        }
        Err(_) => {
            // Explicit validation errors are expected for invalid inputs such as
            // negative or non-finite volatility and negative time to expiry.
        }
    }
});

/// Black-Scholes option pricing with input validation.
///
/// Returns an explicit error for invalid inputs (negative/non-finite volatility,
/// negative time to expiry, non-finite or non-positive spot/strike) instead of
/// propagating `NaN` through the price.
fn black_scholes(
    spot: f64,
    strike: f64,
    rate: f64,
    sigma: f64,
    t: f64,
    is_call: bool,
) -> Result<f64, &'static str> {
    if !spot.is_finite() || spot <= 0.0 {
        return Err("spot must be finite and positive");
    }
    if !strike.is_finite() || strike <= 0.0 {
        return Err("strike must be finite and positive");
    }
    if !rate.is_finite() {
        return Err("rate must be finite");
    }
    if !sigma.is_finite() || sigma < 0.0 {
        return Err("sigma must be finite and non-negative");
    }
    if !t.is_finite() || t < 0.0 {
        return Err("time to expiry must be finite and non-negative");
    }

    // At expiry (t == 0) the option is worth its intrinsic value.
    if t == 0.0 {
        let intrinsic = if is_call {
            (spot - strike).max(0.0)
        } else {
            (strike - spot).max(0.0)
        };
        return Ok(intrinsic);
    }

    let sqrt_t = t.sqrt();
    let d1 = ((spot / strike).ln() + (rate + 0.5 * sigma * sigma) * t) / (sigma * sqrt_t);
    let d2 = d1 - sigma * sqrt_t;

    let price = if is_call {
        spot * norm_cdf(d1) - strike * (-rate * t).exp() * norm_cdf(d2)
    } else {
        strike * (-rate * t).exp() * norm_cdf(-d2) - spot * norm_cdf(-d1)
    };

    Ok(price)
}

/// Standard normal cumulative distribution function.
fn norm_cdf(x: f64) -> f64 {
    0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2))
}

/// Error function approximation (Abramowitz and Stegun 7.1.26).
fn erf(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-x * x).exp();
    sign * y
}
