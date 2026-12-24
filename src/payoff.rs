use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppState;

#[derive(Debug, Clone, Deserialize)]
pub struct PayoffPreviewRequest {
    pub payoff_kind: Option<String>,
    pub series_id: Option<i64>,
    pub underlying_price: f64,
    pub strike: f64,
    pub option_type: String,
    #[serde(default = "default_contracts")]
    pub contracts: f64,
    #[serde(default)]
    pub path_high: Option<f64>,
    #[serde(default)]
    pub path_low: Option<f64>,
}

fn default_contracts() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize)]
pub struct PayoffPreview {
    pub series_id: Option<i64>,
    pub payoff_kind: String,
    pub underlying_price: f64,
    pub payoff_per_contract: f64,
    pub total_payoff: f64,
}

#[derive(Debug, Deserialize)]
pub struct ConfigurePayoffRequest {
    pub config: Value,
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct SetSeriesPayoffRequest {
    pub payoff_kind: String,
    pub config: Value,
}

pub async fn configure_payoff(
    State(state): State<AppState>,
    Path(kind): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ConfigurePayoffRequest>,
) -> Result<StatusCode, StatusCode> {
    crate::series_lifecycle::require_operator(&headers)?;
    let formula = formula_for_kind(&kind).ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let config = serde_json::to_string(&request.config).map_err(|e| {
        tracing::error!(error = %e, "failed to serialize payoff configuration");
        StatusCode::UNPROCESSABLE_ENTITY
    })?;
    let result = sqlx::query(
        "UPDATE payoff_formula_registry
         SET formula = ?1, config = ?2, enabled = ?3,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE payoff_kind = ?4",
    )
    .bind(formula)
    .bind(config)
    .bind(request.enabled as i64)
    .bind(kind)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "failed to configure payoff formula");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn set_series_payoff(
    State(state): State<AppState>,
    Path(series_id): Path<i64>,
    headers: HeaderMap,
    Json(request): Json<SetSeriesPayoffRequest>,
) -> Result<StatusCode, StatusCode> {
    crate::series_lifecycle::require_operator(&headers)?;
    if formula_for_kind(&request.payoff_kind).is_none() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let config = serde_json::to_string(&request.config).map_err(|e| {
        tracing::error!(error = %e, series_id, "failed to serialize series payoff configuration");
        StatusCode::UNPROCESSABLE_ENTITY
    })?;
    let enabled = sqlx::query_scalar::<_, i64>(
        "SELECT enabled FROM payoff_formula_registry WHERE payoff_kind = ?1",
    )
    .bind(&request.payoff_kind)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, series_id, "failed to resolve registered payoff");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if enabled != Some(1) {
        return Err(StatusCode::CONFLICT);
    }
    let result = sqlx::query(
        "UPDATE option_series SET payoff_kind = ?1, payoff_config = ?2 WHERE id = ?3",
    )
    .bind(request.payoff_kind)
    .bind(config)
    .bind(series_id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, series_id, "failed to set series payoff");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn post_payoff(
    State(state): State<AppState>,
    AppJson(request): AppJson<PayoffPreviewRequest>,
) -> Result<Json<PayoffPreview>, StatusCode> {
    if !request.underlying_price.is_finite()
        || request.underlying_price < 0.0
        || !request.strike.is_finite()
        || request.strike <= 0.0
        || !request.contracts.is_finite()
        || request.contracts <= 0.0
        || !matches!(request.option_type.as_str(), "call" | "put")
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    let (kind, config) = if let Some(series_id) = request.series_id {
        let row = sqlx::query_as::<_, (String, String)>(
            "SELECT payoff_kind, payoff_config FROM option_series WHERE id = ?1",
        )
        .bind(series_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, series_id, "failed to load series payoff");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .ok_or(StatusCode::NOT_FOUND)?;
        row
    } else {
        (
            request
                .payoff_kind
                .clone()
                .unwrap_or_else(|| "vanilla".to_string()),
            "{}".to_string(),
        )
    };

    let registered = sqlx::query_as::<_, (i64, String)>(
        "SELECT enabled, config FROM payoff_formula_registry WHERE payoff_kind = ?1",
    )
    .bind(&kind)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!(error = %e, payoff_kind = %kind, "failed to load payoff registry entry");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let Some((enabled, registered_config)) = registered else {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    };
    if enabled != 1 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    let config = if config == "{}" {
        registered_config
    } else {
        config
    };
    let config: Value = serde_json::from_str(&config).map_err(|e| {
        tracing::error!(error = %e, payoff_kind = %kind, "invalid registered payoff configuration");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let per_contract = evaluate_payoff(
        &kind,
        &config,
        request.underlying_price,
        request.strike,
        request.option_type == "call",
        request.path_high,
        request.path_low,
    )?;
    let total = per_contract * request.contracts;
    if !per_contract.is_finite() || !total.is_finite() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    Ok(Json(PayoffPreview {
        series_id: request.series_id,
        payoff_kind: kind,
        underlying_price: request.underlying_price,
        payoff_per_contract: per_contract,
        total_payoff: total,
    }))
}

pub fn evaluate_payoff(
    kind: &str,
    config: &Value,
    underlying_price: f64,
    strike: f64,
    is_call: bool,
    path_high: Option<f64>,
    path_low: Option<f64>,
) -> Result<f64, StatusCode> {
    if !underlying_price.is_finite()
        || underlying_price < 0.0
        || !strike.is_finite()
        || strike <= 0.0
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let intrinsic_value = intrinsic(underlying_price, strike, is_call);
    let payoff = match kind {
        "vanilla" => intrinsic_value,
        "digital" => {
            let cash = config
                .get("cash")
                .and_then(Value::as_f64)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            if !cash.is_finite() || cash < 0.0 {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            let in_the_money = intrinsic_value > 0.0;
            if in_the_money { cash } else { 0.0 }
        }
        "barrier" => {
            let barrier = config
                .get("barrier")
                .and_then(Value::as_f64)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            let direction = config
                .get("direction")
                .and_then(Value::as_str)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            let knock_out = config
                .get("knock_out")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if path_high.is_some_and(|v| !v.is_finite())
                || path_low.is_some_and(|v| !v.is_finite())
            {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            if !barrier.is_finite() || barrier <= 0.0 {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            let breached = match direction {
                "up" => {
                    let high = path_high.ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
                    if high < underlying_price {
                        return Err(StatusCode::UNPROCESSABLE_ENTITY);
                    }
                    high >= barrier
                }
                "down" => {
                    let low = path_low.ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
                    if low > underlying_price {
                        return Err(StatusCode::UNPROCESSABLE_ENTITY);
                    }
                    low <= barrier
                }
                _ => return Err(StatusCode::UNPROCESSABLE_ENTITY),
            };
            if breached == knock_out {
                0.0
            } else {
                intrinsic_value
            }
        }
        "spread" => {
            let legs = config
                .get("legs")
                .and_then(Value::as_array)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            if legs.is_empty() || legs.len() > 32 {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            let mut total = 0.0;
            for leg in legs {
                let strike = leg
                    .get("strike")
                    .and_then(Value::as_f64)
                    .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
                let quantity = leg
                    .get("quantity")
                    .and_then(Value::as_f64)
                    .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
                let call = match leg.get("option_type").and_then(Value::as_str) {
                    Some("call") => true,
                    Some("put") => false,
                    _ => return Err(StatusCode::UNPROCESSABLE_ENTITY),
                };
                if !strike.is_finite() || strike <= 0.0 || !quantity.is_finite() {
                    return Err(StatusCode::UNPROCESSABLE_ENTITY);
                }
                total += intrinsic(underlying_price, strike, call) * quantity;
            }
            total
        }
        "capped" => {
            let cap = config
                .get("cap")
                .and_then(Value::as_f64)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            let floor = config.get("floor").and_then(Value::as_f64).unwrap_or(0.0);
            if !floor.is_finite() || floor < 0.0 || !cap.is_finite() || cap < floor {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            intrinsic_value.max(floor).min(cap)
        }
        "floor" => {
            let floor = config
                .get("floor")
                .and_then(Value::as_f64)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            if !floor.is_finite() || floor < 0.0 {
                return Err(StatusCode::UNPROCESSABLE_ENTITY);
            }
            intrinsic_value.max(floor)
        }
        _ => return Err(StatusCode::UNPROCESSABLE_ENTITY),
    };
    if !payoff.is_finite() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    Ok(payoff)
}

fn intrinsic(underlying_price: f64, strike: f64, is_call: bool) -> f64 {
    if is_call {
        (underlying_price - strike).max(0.0)
    } else {
        (strike - underlying_price).max(0.0)
    }
}

fn formula_for_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "vanilla" => Some("intrinsic"),
        "digital" => Some("cash_or_nothing"),
        "barrier" => Some("barrier_knock"),
        "spread" => Some("multi_leg"),
        "capped" => Some("capped_intrinsic"),
        "floor" => Some("floored_intrinsic"),
        _ => None,
    }
}

// --- Multi-leg payoff math ---
use crate::error::{require_finite, AppError, AppJson};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PricedLeg {
    pub option_type: String,   // "call" | "put"
    pub position_type: String, // "long" | "short" (long == frontend's "buy")
    pub strike: f64,
    pub contracts: f64,
    pub premium: f64,
}

pub fn combined_pnl(legs: &[PricedLeg], spot_at_expiry: f64) -> f64 {
    legs.iter().fold(0.0, |total, leg| {
        let intrinsic = if leg.option_type == "call" {
            (spot_at_expiry - leg.strike).max(0.0)
        } else {
            (leg.strike - spot_at_expiry).max(0.0)
        };
        let per_contract = if leg.position_type == "long" {
            intrinsic - leg.premium
        } else {
            leg.premium - intrinsic
        };
        total + per_contract * leg.contracts
    })
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PayoffPoint {
    pub spot: f64,
    pub pnl: f64,
}

/// Samples the combined P&L at `steps + 1` evenly spaced spots across
/// `[lo_spot, hi_spot]`.
///
/// A degenerate axis (zero-width, as when the range is derived from legs that
/// all share one strike, or zero steps) yields a single point at `lo_spot`
/// rather than NaN or repeated points.
pub fn combined_payoff_series(
    legs: &[PricedLeg],
    lo_spot: f64,
    hi_spot: f64,
    steps: u32,
) -> Vec<PayoffPoint> {
    let range = hi_spot - lo_spot;
    if range == 0.0 || steps == 0 {
        return vec![PayoffPoint {
            spot: lo_spot,
            pnl: combined_pnl(legs, lo_spot),
        }];
    }
    (0..=steps)
        .map(|i| {
            let spot = lo_spot + (range * i as f64) / steps as f64;
            PayoffPoint {
                spot,
                pnl: combined_pnl(legs, spot),
            }
        })
        .collect()
}

pub fn net_premium(legs: &[PricedLeg]) -> f64 {
    legs.iter().fold(0.0, |total, leg| {
        let signed = if leg.position_type == "long" {
            leg.premium
        } else {
            -leg.premium
        };
        total + signed * leg.contracts
    })
}

pub fn breakevens(legs: &[PricedLeg]) -> Vec<f64> {
    if legs.is_empty() {
        return Vec::new();
    }
    let min_strike = legs
        .iter()
        .map(|l| l.strike)
        .fold(f64::INFINITY, f64::min);
    let max_strike = legs
        .iter()
        .map(|l| l.strike)
        .fold(f64::NEG_INFINITY, f64::max);
    let premium_sum: f64 = legs.iter().map(|l| l.premium.abs() * l.contracts).sum();
    let span = (max_strike - min_strike) + 2.0 * premium_sum + 1.0;
    let lo = min_strike - span;
    let hi = max_strike + span;
    let steps = 2000u32;

    let mut roots = Vec::new();
    let mut prev_spot = lo;
    let mut prev_pnl = combined_pnl(legs, lo);
    for i in 1..=steps {
        let spot = lo + (hi - lo) * i as f64 / steps as f64;
        let pnl = combined_pnl(legs, spot);
        if (prev_pnl < 0.0) != (pnl < 0.0) {
            let (mut a, mut b) = (prev_spot, spot);
            let (mut fa, _) = (prev_pnl, pnl);
            for _ in 0..60 {
                let mid = 0.5 * (a + b);
                let fm = combined_pnl(legs, mid);
                if (fa < 0.0) != (fm < 0.0) {
                    b = mid;
                } else {
                    a = mid;
                    fa = fm;
                }
            }
            roots.push(0.5 * (a + b));
        }
        prev_spot = spot;
        prev_pnl = pnl;
    }
    roots
}

#[derive(Deserialize)]
pub struct PayoffRequest {
    pub legs: Vec<PricedLeg>,
    pub lo_spot: f64,
    pub hi_spot: f64,
    #[serde(default = "default_steps")]
    pub steps: u32,
}

fn default_steps() -> u32 {
    200
}

#[derive(Serialize)]
pub struct PayoffResponse {
    pub points: Vec<PayoffPoint>,
    pub net_premium: f64,
}

pub async fn post_portfolio_payoff(
    AppJson(req): AppJson<PayoffRequest>,
) -> Result<Json<PayoffResponse>, AppError> {
    if req.legs.is_empty() {
        return Err(AppError::validation("legs", "must not be empty"));
    }
require_finite([("lo_spot", req.lo_spot), ("hi_spot", req.hi_spot)])?;
    for leg in &req.legs {
        require_finite([
            ("strike", leg.strike),
            ("contracts", leg.contracts),
            ("premium", leg.premium),
        ])?;
    }
    // Equal bounds are allowed and produce a single point.
    if req.hi_spot < req.lo_spot {
        return Err(AppError::validation(
            "hi_spot",
            "must not be less than lo_spot",
        ));
    }
    if req.steps == 0 {
        return Err(AppError::validation("steps", "must be positive"));
    }

    let points = combined_payoff_series(&req.legs, req.lo_spot, req.hi_spot, req.steps);
    let net_premium = net_premium(&req.legs);
    Ok(Json(PayoffResponse {
        points,
        net_premium,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leg(option_type: &str, position_type: &str, strike: f64) -> PricedLeg {
        PricedLeg {
            option_type: option_type.into(),
            position_type: position_type.into(),
            strike,
            contracts: 2.0,
            premium: 5.0,
        }
    }

    #[test]
    fn zero_width_range_returns_one_point_at_the_shared_strike() {
        let legs = [leg("call", "long", 100.0), leg("put", "long", 100.0)];
        for steps in [0, 1, 200] {
            let series = combined_payoff_series(&legs, 100.0, 100.0, steps);
            assert_eq!(series.len(), 1);
            assert_eq!(series[0].spot, 100.0);
            assert_eq!(series[0].pnl, -20.0);
        }
    }

    #[test]
    fn zero_steps_does_not_produce_nan() {
        let series = combined_payoff_series(&[leg("call", "long", 100.0)], 80.0, 120.0, 0);
        assert_eq!(series.len(), 1);
        assert_eq!((series[0].spot, series[0].pnl), (80.0, -10.0));
    }

    #[test]
    fn shared_strike_over_a_real_range_keeps_every_point() {
        let legs = [leg("call", "long", 100.0), leg("call", "long", 100.0)];
        let series = combined_payoff_series(&legs, 80.0, 120.0, 4);
        let spots: Vec<f64> = series.iter().map(|p| p.spot).collect();
        assert_eq!(spots, [80.0, 90.0, 100.0, 110.0, 120.0]);
        assert!(series.iter().all(|p| p.pnl.is_finite()));
    }
}
