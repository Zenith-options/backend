use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus { Pending, Reconciling, Applied, Compensating, Compensated, Failed, NonCompensatable }

/// What the chain reports for a submission whose outcome was unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmissionStatus {
    /// The transaction landed in `ledger`.
    Confirmed { ledger: u32 },
    /// The transaction did not land and no longer can. Only report this once
    /// its time bounds have passed; until then a missing transaction is `Unknown`.
    NotFound,
    /// The lookup failed or was inconclusive.
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SagaStep { pub name: String, pub status: StepStatus, pub transaction_hash: Option<String>, pub ledger: Option<u32>, pub attempts: u32, pub compensatable: bool }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementSaga { pub id: String, pub idempotency_key: String, pub steps: Vec<SagaStep>, pub completed: bool }

impl SettlementSaga {
    pub fn new(id: String, idempotency_key: String) -> Self {
        let names = [("margin_lock", true), ("order_fill", true), ("settlement", false), ("collateral_release", true)];
        Self { id, idempotency_key, steps: names.into_iter().map(|(name, compensatable)| SagaStep { name: name.into(), status: StepStatus::Pending, transaction_hash: None, ledger: None, attempts: 0, compensatable }).collect(), completed: false }
    }

    pub fn mark_applied(&mut self, index: usize, hash: String, ledger: u32) -> Result<(), String> {
        if self.steps.iter().take(index).any(|step| step.status != StepStatus::Applied) { return Err("prior saga step is incomplete".into()); }
        let step = self.steps.get_mut(index).ok_or("unknown saga step")?;
        if step.status == StepStatus::Applied { return Ok(()); }
        if step.status != StepStatus::Pending { return Err("illegal saga transition".into()); }
        step.status = StepStatus::Applied; step.transaction_hash = Some(hash); step.ledger = Some(ledger); step.attempts += 1;
        self.completed = self.steps.iter().all(|step| step.status == StepStatus::Applied);
        Ok(())
    }

    /// Records that submitting `hash` timed out. The transaction may still have
    /// landed, so the step waits in `Reconciling` and cannot be resubmitted
    /// until [`reconcile`](Self::reconcile) resolves it.
    pub fn mark_timed_out(&mut self, index: usize, hash: String) -> Result<(), String> {
        if self.steps.iter().take(index).any(|step| step.status != StepStatus::Applied) {
            return Err("prior saga step is incomplete".into());
        }
        let step = self.steps.get_mut(index).ok_or("unknown saga step")?;
        match step.status {
            StepStatus::Applied => Ok(()),
            StepStatus::Reconciling if step.transaction_hash.as_deref() == Some(hash.as_str()) => Ok(()),
            StepStatus::Reconciling => Err("another submission is awaiting reconciliation".into()),
            StepStatus::Pending => {
                step.status = StepStatus::Reconciling;
                step.transaction_hash = Some(hash);
                step.attempts += 1;
                Ok(())
            }
            _ => Err("illegal saga transition".into()),
        }
    }

    /// Resolves a timed-out submission from its on-chain status. A confirmed
    /// transaction applies the step without resubmitting it; only `NotFound`
    /// makes the step submittable again. Repeating a call after the step is
    /// applied is a no-op.
    pub fn reconcile(&mut self, index: usize, hash: &str, status: SubmissionStatus) -> Result<(), String> {
        let step = self.steps.get_mut(index).ok_or("unknown saga step")?;
        if step.transaction_hash.as_deref() != Some(hash) {
            return Err("hash does not match the recorded submission".into());
        }
        match step.status {
            StepStatus::Applied => return Ok(()),
            StepStatus::Reconciling => {}
            _ => return Err("saga step is not awaiting reconciliation".into()),
        }
        match status {
            SubmissionStatus::Confirmed { ledger } => {
                step.status = StepStatus::Applied;
                step.ledger = Some(ledger);
            }
            SubmissionStatus::NotFound => {
                step.status = StepStatus::Pending;
                step.transaction_hash = None;
            }
            SubmissionStatus::Unknown => {}
        }
        self.completed = self.steps.iter().all(|step| step.status == StepStatus::Applied);
        Ok(())
    }

    pub fn begin_compensation(&mut self) { for step in self.steps.iter_mut().rev().filter(|step| step.status == StepStatus::Applied) { step.status = if step.compensatable { StepStatus::Compensating } else { StepStatus::NonCompensatable }; } }
    pub fn recovery_action(&self) -> &'static str { if self.completed { "return_original_outcome" } else if self.steps.iter().any(|step| step.status == StepStatus::Reconciling || (step.transaction_hash.is_some() && step.status == StepStatus::Pending)) { "query_transaction_hash" } else { "resume_next_pending_step" } }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLEMENT: usize = 2;

    fn saga_at_settlement() -> SettlementSaga {
        let mut saga = SettlementSaga::new("saga".into(), "key".into());
        saga.mark_applied(0, "lock".into(), 10).unwrap();
        saga.mark_applied(1, "fill".into(), 11).unwrap();
        saga
    }

    #[test]
    fn timeout_then_confirmed_applies_without_resubmitting() {
        let mut saga = saga_at_settlement();
        saga.mark_timed_out(SETTLEMENT, "original".into()).unwrap();
        assert_eq!(saga.recovery_action(), "query_transaction_hash");

        saga.reconcile(SETTLEMENT, "original", SubmissionStatus::Confirmed { ledger: 12 }).unwrap();
        assert_eq!(saga.recovery_action(), "resume_next_pending_step");

        // A duplicate result, by any route, must not record a second settlement.
        saga.mark_applied(SETTLEMENT, "duplicate".into(), 13).unwrap();
        saga.mark_timed_out(SETTLEMENT, "duplicate".into()).unwrap();
        saga.reconcile(SETTLEMENT, "original", SubmissionStatus::NotFound).unwrap();

        let step = &saga.steps[SETTLEMENT];
        assert_eq!(step.status, StepStatus::Applied);
        assert_eq!(step.transaction_hash.as_deref(), Some("original"));
        assert_eq!((step.ledger, step.attempts), (Some(12), 1));
    }

    #[test]
    fn unresolved_timeout_blocks_resubmission() {
        let mut saga = saga_at_settlement();
        saga.mark_timed_out(SETTLEMENT, "original".into()).unwrap();
        saga.reconcile(SETTLEMENT, "original", SubmissionStatus::Unknown).unwrap();

        assert_eq!(saga.recovery_action(), "query_transaction_hash");
        assert!(saga.mark_applied(SETTLEMENT, "second".into(), 13).is_err());
        assert!(saga.mark_timed_out(SETTLEMENT, "second".into()).is_err());
        assert!(saga.reconcile(SETTLEMENT, "second", SubmissionStatus::NotFound).is_err());
        assert_eq!(saga.steps[SETTLEMENT].transaction_hash.as_deref(), Some("original"));
    }

    #[test]
    fn confirmed_not_found_allows_resubmission() {
        let mut saga = saga_at_settlement();
        saga.mark_timed_out(SETTLEMENT, "original".into()).unwrap();
        saga.reconcile(SETTLEMENT, "original", SubmissionStatus::NotFound).unwrap();
        assert_eq!(saga.recovery_action(), "resume_next_pending_step");

        saga.mark_applied(SETTLEMENT, "second".into(), 20).unwrap();
        assert_eq!(saga.steps[SETTLEMENT].attempts, 2);
    }

    #[test]
    fn confirming_the_last_step_completes_the_saga() {
        let mut saga = saga_at_settlement();
        saga.mark_applied(SETTLEMENT, "settle".into(), 12).unwrap();
        saga.mark_timed_out(3, "release".into()).unwrap();
        assert!(!saga.completed);
        saga.reconcile(3, "release", SubmissionStatus::Confirmed { ledger: 13 }).unwrap();
        assert_eq!(saga.recovery_action(), "return_original_outcome");
    }
}
