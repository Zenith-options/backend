use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceObservation { pub ledger: u32, pub price: i128, pub source: String }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementPrice { pub price: i128, pub from_ledger: u32, pub to_ledger: u32, pub source: String, pub observations: Vec<PriceObservation>, pub dispute_deadline_ledger: u32, pub challenged: bool }

/// Determines the settlement price as the TWAP of the in-window, in-bounds
/// observations, preferring the primary source over the secondary.
///
/// Prices of zero or below are never usable, whatever `minimum` is: they are
/// dropped like any other out-of-bounds observation, and if nothing usable
/// remains because of them the call fails without producing a price.
pub fn determine(mut primary: Vec<PriceObservation>, mut secondary: Vec<PriceObservation>, from_ledger: u32, to_ledger: u32, minimum: i128, maximum: i128, dispute_ledgers: u32) -> Result<SettlementPrice, String> {
    let non_positive = primary.iter().chain(&secondary).any(|observation| observation.ledger >= from_ledger && observation.ledger <= to_ledger && observation.price <= 0);
    let minimum = minimum.max(1);
    let normalize = |observations: &mut Vec<PriceObservation>| { observations.retain(|observation| observation.ledger >= from_ledger && observation.ledger <= to_ledger && observation.price >= minimum && observation.price <= maximum); observations.sort_by_key(|observation| observation.ledger); let mut by_ledger = BTreeMap::new(); for observation in observations.drain(..) { by_ledger.insert(observation.ledger, observation); } *observations = by_ledger.into_values().collect(); };
    normalize(&mut primary); normalize(&mut secondary);
    let (observations, source) = if !primary.is_empty() { (primary, "primary_twap") } else if !secondary.is_empty() { (secondary, "secondary_twap") } else if non_positive { return Err("settlement price must be positive".into()); } else { return Err("settlement deferred: no bounded oracle observations".into()); };
    let sum = observations.iter().try_fold(0i128, |total, observation| total.checked_add(observation.price).ok_or("settlement TWAP overflow"))?;
    let price = sum / observations.len() as i128;
    Ok(SettlementPrice { price, from_ledger, to_ledger, source: source.into(), observations, dispute_deadline_ledger: to_ledger.saturating_add(dispute_ledgers), challenged: false })
}

impl SettlementPrice {
    pub fn challenge(&mut self, current_ledger: u32) -> Result<(), String> { if current_ledger > self.dispute_deadline_ledger { return Err("dispute window closed".into()); } if self.challenged { return Err("settlement already challenged".into()); } self.challenged = true; Ok(()) }
    pub fn may_finalize(&self, current_ledger: u32) -> bool { !self.challenged && current_ledger > self.dispute_deadline_ledger }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observations(prices: &[i128]) -> Vec<PriceObservation> {
        prices.iter().enumerate().map(|(ledger, &price)| PriceObservation { ledger: ledger as u32, price, source: "test".into() }).collect()
    }

    #[test]
    fn non_positive_prices_are_rejected_even_when_the_bounds_allow_them() {
        for price in [0, -1, -500] {
            let err = determine(observations(&[price]), vec![], 0, 10, -1_000, 1_000, 5).unwrap_err();
            assert_eq!(err, "settlement price must be positive");
        }
    }

    #[test]
    fn non_positive_observations_do_not_skew_the_twap() {
        let settlement = determine(observations(&[100, -90, 0, 102]), vec![], 0, 10, -1_000, 1_000, 5).unwrap();
        assert_eq!(settlement.price, 101);
        assert_eq!(settlement.observations.len(), 2);
    }

    #[test]
    fn missing_observations_still_defer_settlement() {
        let err = determine(vec![], vec![], 0, 10, 1, 1_000, 5).unwrap_err();
        assert!(err.starts_with("settlement deferred"));
    }
}
