# Keeper bounty accounting

`keeper_bounties` records one accrued reward per completed keeper job. The
job id is the primary key, so retries cannot accrue the same work twice.
Amounts are integer stroops and must be positive. The accounting endpoint is
`GET /api/v1/keeper/bounties`; it uses the caller's active session wallet and
returns only that wallet's balance and job history.

Accrual is accepted only when the corresponding `keeper_job_executions` row
has status `completed`. The job-type schedule is owned by the keeper runner
configuration and is supplied when the runner records a completed job.

The current chain submission boundary does not construct or sign Stellar
payments. Accordingly, this change does not mark any bounty paid or treat an
unverified transaction hash as payment. A chain-backed payout executor must
confirm a transfer before the ledger is transitioned to `paid`.

## Scan logging

Each bounty scan emits exactly one info-level summary line when it finishes,
including the number of eligible bounties found (`found`) and the scan
duration in milliseconds (`duration_ms`). The summary is emitted even when a
scan finds zero eligible bounties, so operators can distinguish a quiet
market from a stalled worker. Per-bounty details are logged at debug level
only and are never emitted at info level. Scan logging does not affect payout
or accrual logic.

## Per-bounty failure isolation

A failure on a single bounty (for example, a row that fails to deserialize or
a payout that errors) does not stop the pass. The worker logs the bounty id
and the error, leaves the bounty in a retryable state rather than marking it
paid, and continues to the next eligible bounty. The pass returns an error
only when every bounty attempted in that pass failed, so the scheduler can
observe a fully failed pass.
