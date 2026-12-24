# Public transparency API

`/api/v1/public/*` serves only precomputed protocol aggregates for daily volume, open interest, P&L distributions, strategy popularity, settlements, insurance fund history, governance participation, treasury, fees, and DefiLlama-compatible TVL/volume snapshots.

Buckets representing fewer than ten wallets are suppressed. Time windows are coarse and fixed to reduce differencing risk. Responses include an ETag and `Cache-Control: public, max-age=300, stale-while-revalidate=60`; breaking field changes require a new API version.

## Request correlation (`X-Request-Id`)

Every response carries an `x-request-id` header. If the request already
has an `X-Request-Id` header, its value is echoed back unchanged; if it
does not, the server generates a fresh UUIDv4 for that request
(`SetRequestIdLayer` with `request_id::MakeRequestUuid` in `src/lib.rs`
and `src/request_id.rs`, propagated to the response by
`PropagateRequestIdLayer`). Two requests sent without the header get
different ids.

The header is present on error responses as well as successful ones; for
example, a structured `404` error body also carries the same value as
`error.request_id`. Quote the id when reporting a problem so the request
can be correlated server-side. This behaviour is covered by
`tests/request_id_test.rs` (generated id, echoed client id, distinct ids
per request, and the error-response case).

## Timestamps

Every timestamp field is returned twice: the original integer epoch (seconds since the Unix epoch, kept for backward compatibility) and an ISO-8601 companion named `<field>_iso`. The companion is always UTC and ends with a `Z` suffix, so it can be announced directly by screen readers and parsed by clients without extra formatting.

For example, a response containing `"updated_at": 1700000000` also contains `"updated_at_iso": "2023-11-14T22:13:20Z"`. Both values always refer to the same instant; clients may use either, but new integrations should prefer the `_iso` string.

## Display fields

Some response fields are intended to be shown to a user (for example, announced by a screen reader), while others are machine-oriented values such as identifiers, raw counters, or cache metadata. Fields intended for display are marked in `openapi/openapi.yaml` with the `x-display: true` extension. Client authors building accessible interfaces should prefer these fields for human-facing output and treat unmarked fields as machine use only.

The fields intended for display, per endpoint, are:

- `GET /api/v1/public/volume` — `date`, `volume_usd`
- `GET /api/v1/public/open-interest` — `date`, `open_interest_usd`
- `GET /api/v1/public/pnl-distribution` — `bucket`, `wallets`
- `GET /api/v1/public/strategies` — `strategy`, `wallets`
- `GET /api/v1/public/settlements` — `date`, `settled_usd`
- `GET /api/v1/public/insurance-fund` — `date`, `balance_usd`
- `GET /api/v1/public/governance` — `proposal`, `participation_pct`
- `GET /api/v1/public/treasury` — `date`, `balance_usd`
- `GET /api/v1/public/fees` — `date`, `fees_usd`
- `GET /api/v1/public/tvl` — `date`, `tvl_usd`

Every field listed above carries `x-display: true` in the OpenAPI spec. This section does not change any response shape; it only documents which existing fields are meant for display.

## Rate limits

A request over the rate limit gets a 429 response. The `Retry-After` header is a whole number of seconds to wait, never a date, and `error.retry_after_seconds` in the JSON body carries the same value:

```json
{
  "error": {
    "code": "RATE_LIMITED",
    "message": "Too many requests. Retry after 7 seconds.",
    "retry_after_seconds": 7
  }
}
```

## Errors

Errors are JSON, with a human-readable `error` and, where one applies, a `code` from [`error-codes.json`](./error-codes.json). This includes requests that match no route (404, `NOT_FOUND`) and unsupported methods on a known route (405, `METHOD_NOT_ALLOWED`):

{ "error": "the requested route does not exist", "code": "NOT_FOUND" }


These limits apply to the authentication and account write endpoints of the wider API. The read-only `/api/v1/public/*` routes are not covered by them.

| Endpoints | Counted per | Burst | Refill |
|---|---|---|---|
| `POST /api/v1/auth/nonce`, `POST /api/v1/auth/verify` | client IP | 10 requests | 1 request every 2 seconds |
| Trading and account writes (positions, strategies, watchlist, alerts, triggers, RFQs, auctions, transactions), series adjustments and session keys | bearer token | 20 requests | 1 request every 5 seconds |

A request over the limit gets a `429 Too Many Requests` response with a plain-text body and a `Retry-After` header. The header is always a positive whole number of seconds, never a date. Wait at least that long before retrying. Other responses from these limits do not carry `Retry-After`.
