#![no_main]
use libfuzzer_sys::fuzz_target;
use zenith_backend::settlement_saga::{SettlementSaga, SubmissionStatus};
fuzz_target!(|steps: Vec<u8>| {
    let mut saga = SettlementSaga::new("fuzz".into(), "key".into());
    for step in steps {
        let index = step as usize % saga.steps.len();
        let _ = saga.mark_applied(index, format!("hash-{step}"), step as u32);
    }
    // Timeout-then-landed sequence: a submission timeout must route the saga
    // into reconciliation, and a confirmed-landed status must complete it
    // without resubmitting the non-idempotent transaction.
    let mut timeout_saga = SettlementSaga::new("fuzz-timeout".into(), "key".into());
    let hash = "timeout-hash".to_string();
    let _ = timeout_saga.mark_timed_out(0, hash.clone());
    let _ = timeout_saga.reconcile(0, &hash, SubmissionStatus::Confirmed { ledger: 1 });
});
