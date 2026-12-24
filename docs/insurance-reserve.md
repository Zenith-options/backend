# Insurance reserve and deficit ledger

Liquidations can fail to recover an account's full shortfall when markets
move fast or are illiquid. That gap has to land somewhere. Without an
explicit ledger it turns into a negative balance nobody reports, and every
downstream accounting report is wrong. `src/insurance.rs` and migration
`0012_insurance_reserve.sql` make it explicit.

## Model

All amounts are integer stroops (1e-7) of the settlement asset.

- **Reserve** (`insurance_reserve_state`, `insurance_reserve_entries`). One
  balance plus an append-only journal (UPDATE/DELETE are rejected by
  triggers). Inflows: `contribution`, `liquidation_penalty`, `fee_share`.
  Outflows: `deficit_cover`, `withdrawal`. Every entry records
  `balance_after`, and the balance can never go negative.
- **Deficits** (`liquidation_deficits`). One row per liquidation that ended
  with a shortfall, keyed by `liquidation_ref` so the same liquidation can
  never be recorded (or covered) twice.
  `outstanding = shortfall - covered - written_off`. Status is `open` while
  anything is outstanding, then `covered` or `written_off`.

## Flow

```text
liquidation ends with equity < 0
        │
        ▼
record_shortfall(liquidation_ref, account, amount)
        │  cover = min(reserve, shortfall)        → deficit_cover entry
        ▼
outstanding > 0 ? ── no ──► deficit status = covered
        │ yes
        ▼
deficit stays open (warn log, visible in coverage report)
        │
        ├─ later inflows + cover_open_deficits()  → oldest first
        └─ governance write_off(deficit, memo)    → status = written_off
```

Withdrawals are refused while any deficit is open: the reserve exists to
cover those first.

Inflows are internal journal entries, not HTTP calls — see
[Funding the reserve](#funding-the-reserve-no-http-top-up-endpoint).

## Funding the reserve (no HTTP top-up endpoint)

There is no HTTP endpoint that tops up the reserve. The only insurance
route registered in `src/lib.rs` is the read-only
`GET /api/v1/insurance/coverage` below, and `openapi.json` contains no
insurance path at all, so there is no request/response schema, auth
requirement, or HTTP error code for a top-up call to document. Do not
integrate against a `POST` top-up route; it does not exist in this API.

Funds enter the reserve only inside the process, through
`insurance::contribute(pool, kind, amount, reference, memo)` in
`src/insurance.rs`:

- `kind` is one of `InflowKind::Contribution`,
  `InflowKind::LiquidationPenalty`, or `InflowKind::FeeShare`, journaled
  as `contribution`, `liquidation_penalty`, or `fee_share`.
- `amount` is a positive `i64` count of stroops (1e-7 of the settlement
  asset); a non-positive amount is rejected with
  `ReserveError::InvalidAmount` before anything is journaled. This is an
  internal error, not an HTTP response.
- On success it appends the journal entry and returns the new reserve
  balance. It does not by itself apply the money to open deficits; that
  is the separate `cover_open_deficits()` step in the flow above.

The one HTTP error this area can return is from the coverage read: if
building the report fails, `get_coverage` responds `500` with the plain
text `coverage report unavailable`. For how `500` maps to the
`INTERNAL_ERROR` code, see the [error catalogue](./error-catalogue.md#codes)
rather than a duplicated description here.

## Funding the reserve

Inflows are recorded as journal entries (`contribution`, `liquidation_penalty`,
`fee_share`). To move funds into the reserve over the API, use the
[top-up endpoint](#top-up-endpoint) below.

## Top-up endpoint

`POST /api/v1/insurance/topup`

Requires authentication (a valid bearer token); unauthenticated requests are
rejected with `401`.

Request body:

```json
{
  "amount": 10000000,
  "source": "contribution",
  "reference": "treasury-2024-06"
}
```

- `amount` (integer, required): stroops to add to the reserve; must be positive.
- `source` (string, required): one of `contribution`, `liquidation_penalty`,
  `fee_share`.
- `reference` (string, optional): free-form idempotency/reference label.

Response (`200 OK`):

```json
{
  "entry_id": 42,
  "amount": 10000000,
  "source": "contribution",
  "reference": "treasury-2024-06",
  "balance_after": 25000000
}
```

Error codes returned by this endpoint (`400`, `401`, `422`, `500`) are
described in the [error catalogue](error-catalogue.md#insurance-reserve).

## Coverage metric

`GET /api/v1/insurance/coverage` (public) returns:

| Field | Meaning |
|---|---|
| `reserve_balance` | Current reserve |
| `open_deficits`, `outstanding_deficit` | Unsettled shortfalls |
| `net_reserve` | `reserve_balance - outstanding_deficit`; negative = more liability than reserve |
| `at_risk_collateral` | Collateral locked by open short positions |
| `coverage_ratio_bps` | `net_reserve / at_risk_collateral` in basis points |
| `recovery_rate_bps` | Share of all recorded shortfalls the reserve covered |
| `total_shortfall`, `total_covered`, `total_written_off` | Lifetime totals |

`coverage_ratio_bps` is the number to publish: how much of the liability
base the reserve can absorb right now, net of what it already owes.

## Reconciliation

`insurance::verify(pool)` returns every violation of:

- reserve balance = sum of the journal = last entry's `balance_after`;
- each deficit's `covered` = the cover draws journaled against it.

Run it in the nightly reconciliation job and alert on any non-empty
result.

## Concurrency

Each mutating transaction writes before it reads, so it holds SQLite's
write lock before reading the balance it spends. Twenty concurrent
shortfalls against a reserve that can only cover ten cover exactly ten
(see `concurrent_shortfalls_never_overdraw_the_reserve`).
