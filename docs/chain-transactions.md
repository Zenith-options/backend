# Chain transaction lifecycle

Every invocation follows one path: allocate a source sequence, simulate,
reject archived footprints or fees above the ceiling, assemble the
authoritative footprint/auth entries, sign through an opaque signer, submit
through the indexer's batched submission path, then persist and poll by hash.
Ambiguous submission failures must query the hash before any operator retry.

Prepared envelopes expire five ledgers after simulation. Fee bumps wrap an
already signed inner envelope and enforce the same configured ceiling.
Confirmation tracking uses bounded exponential polling and records hashes
outside RPC retention as `expired_unknown` rather than polling forever.

## Transaction submission

Submission is batched in two places, and neither of them sends several
envelopes in a single RPC call: `TxSubmitter::submit_transaction` in
`src/chain/submit.rs` still takes one signed envelope per call.

First, sequence numbers are reserved in small batches. The submitter leases
a channel account from the pool, reserves the next sequence number locally
from that lease instead of making a round trip per transaction, and always
returns the lease to the pool when the call finishes, including on error,
so a failed submission cannot strand the account. An empty envelope is
rejected before any lease is taken. The module documents that on
`tx_bad_seq` the pool reconciles the on-chain sequence before the
transaction is re-issued.

Second, expired-pool settlement is committed as one transaction for the
whole payout set (`src/chain/batch.rs`). The backend computes each
position's payout, checks conservation (the leaves must sum exactly to the
declared total and must not exceed the pool's available collateral),
rejects duplicate `(position_id, account)` instructions and mixed payout
assets, and submits a single signed transaction carrying the Merkle root,
the leaf count, and the total payout. Once that commitment is accepted the
leaf set is immutable; accounts then claim individually by proving
inclusion, in partial amounts whose sum never exceeds the leaf's committed
amount. Claims are keyed by `(batch_id, position_id, idempotency_key)`, so
replaying a claim returns the original result without moving money again.

Failure is isolated per unit of work. A submission error returns a
`SubmitError` to that caller and releases its channel lease; other
submissions on other leases are unaffected. A settlement batch that fails
conservation, duplicate, or asset checks is rejected before commitment, so
no root reaches the chain for a bad leaf set. After commitment, an
over-claim against one leaf is rejected for that leaf only and does not
change any other leaf's outstanding amount.

Submission itself is not auto-retried. The RPC transport retry policy in
`src/chain/transport.rs` only permits retries for read and simulation
methods (`getHealth`, `getLatestLedger`, `getEvents`, `getTransaction`,
`simulateTransaction`), so an ambiguous submission outcome must be resolved
by querying the transaction hash before any operator retry, as described
above. Confirmation polling then backs off exponentially
(`next_poll_delay` in `src/chain/transaction.rs`: 2^attempt seconds, with
the exponent capped at 10 and the result capped at the configured
maximum).

## Transaction submission

Transactions are not submitted one RPC call at a time. The indexer's transaction submission module collects signed envelopes into a batch and submits the batch in a single RPC call, so the number of RPC calls scales with the number of batches rather than the number of transactions.

When a batch is submitted, each transaction in it is tracked independently by its hash. If one transaction in a batch fails, the failure is attributed to that transaction only: the other transactions in the batch keep their own status and continue through confirmation tracking. A failed transaction is recorded with its failure status and is not resubmitted as part of a later batch; any operator retry must first query the hash to resolve ambiguous submission outcomes.

## Transaction status

The transaction state enum under `src/` defines the following variants. Every status reported by the API is one of these values.

| Status | Meaning |
| --- | --- |
| `pending` | Submitted and awaiting confirmation. |
| `success` | Confirmed on-chain and applied successfully. |
| `failed` | Confirmed on-chain but rejected by the contract. |
| `expired_unknown` | Hash fell outside RPC retention before confirmation could be observed. |
