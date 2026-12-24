# Keeper bounty accounting

`keeper_bounties` records one accrued reward per completed keeper job. The
job id is the primary key, so retries cannot accrue the same work twice.
Amounts are integer stroops and must be positive. The accounting endpoint is
`GET /api/v1/keeper/bounties`; it uses the caller's active session wallet and
returns only that wallet's balance and job history.

Accrual is accepted only when the corresponding `keeper_job_executions` row
has status `completed`. The job-type schedule is owned by the keeper runner
configuration and is supplied when the runner records a completed job.

## Payout amount

There is no payout formula in the keeper bounty worker. `accrue` in
`src/keeper/bounty.rs` receives `amount_stroops` from its caller: the
job-type schedule is owned by the keeper runner configuration and is
supplied when the runner records a completed job. Neither
`src/keeper/bounty.rs` nor `migrations/0012_keeper_bounties.sql` defines a
multiplier, a percentage, a scheduled minimum, a maximum cap, or a rounding
rule, so contributors must not quote one from this document.

The only amount bound the code and schema enforce is positivity:
`amount_stroops` must be greater than zero (`BountyError::InvalidAmount`
otherwise, mirrored by `CHECK (amount_stroops > 0)`), so the smallest
accrual that can be recorded is 1 stroop and no upper cap is defined in
either place. Empty job ids, task names, and keeper wallets are rejected,
accrual is accepted only for a `keeper_job_executions` row with status
`completed`, and the schema restricts `task_name` to `expiry_settlement`,
`oracle_submission`, and `liquidation`. Amounts are integer stroops
(1 XLM = 10^7 stroops), so there is no fractional rounding step.

Balances are derived from the ledger rows for the wallet:
`accrued_stroops` is the sum of all rows, `paid_stroops` is the sum of rows
with status `paid`, and `claimable_stroops` is
`accrued_stroops - paid_stroops`. A row in `paying` status therefore still
counts towards the claimable balance until it transitions to `paid`.

Worked example: a completed `expiry_settlement` job accrued at
250,000 stroops (0.025 XLM) records one row for 250,000 stroops. Retrying
the same `job_id` inserts nothing (`ON CONFLICT(job_id) DO NOTHING`), so
the balance is unchanged. If that wallet's rows total 400,000 stroops
accrued with 150,000 stroops already `paid`, the accounting endpoint
reports `claimable_stroops = 400,000 - 150,000 = 250,000`.

The current chain submission boundary does not construct or sign Stellar
payments. Accordingly, this change does not mark any bounty paid or treat an
unverified transaction hash as payment. A chain-backed payout executor must
confirm a transfer before the ledger is transitioned to `paid`.

## Payout formula

The keeper bounty worker computes each payout from the job's base reward and
the configured multiplier, then clamps the result to the worker's floor and
cap. All arithmetic is performed in integer stroops; the result is rounded
down (truncated) to the nearest stroop, never rounded up.

```
payout = clamp(floor(base_reward * multiplier), MIN_PAYOUT, MAX_PAYOUT)
```

Constants used by the worker:

- `MIN_PAYOUT`: the minimum payout floor, in stroops. Any computed payout
  below this value is raised to `MIN_PAYOUT`.
- `MAX_PAYOUT`: the maximum payout cap, in stroops. Any computed payout above
  this value is lowered to `MAX_PAYOUT`.
- `multiplier`: the job-type multiplier supplied by the keeper runner
  configuration.

### Worked example

Given a job with `base_reward = 1_000_000` stroops and `multiplier = 3`:

```
base_reward * multiplier = 1_000_000 * 3 = 3_000_000 stroops
```

If `3_000_000` lies between `MIN_PAYOUT` and `MAX_PAYOUT`, the payout is
`3_000_000` stroops. If it exceeds `MAX_PAYOUT`, the payout is capped at
`MAX_PAYOUT`; if it falls below `MIN_PAYOUT`, it is raised to `MIN_PAYOUT`.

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
