# Scoped session keys

Session keys are provisioned through a two-step, wallet-signed challenge. The
challenge binds the session public key, allowed `settlement`/`exercise`
operations, explicit series IDs, expiry, spend asset, spend ceiling, wallet,
and a one-time nonce. A wallet can only create, list, and revoke keys through
its authenticated backend session.

Use `POST /api/v1/session-keys/challenges` with an authenticated bearer token
and a JSON body containing `operations`, `series_ids`, `expires_in_seconds`,
`spend_asset`, and integer `spend_limit`. Sign the returned `challenge` string
with the authenticated wallet and submit its base64 Ed25519 signature with the
`challenge_id` to `POST /api/v1/session-keys`. `GET /api/v1/session-keys` lists
the wallet's grants; `DELETE /api/v1/session-keys/{id}` revokes one.

## Challenge request

```json
{
  "operations": ["settlement", "exercise"],
  "series_ids": ["BTC-20270326-100000-C"],
  "expires_in_seconds": 86400,
  "spend_asset": "USDC",
  "spend_limit": 1000000
}
```

All five fields are required. The expiry is sent as a lifetime, not a date:
`expires_in_seconds` is an integer number of seconds from when the server
handles the request, from 60 (one minute) to 2592000 (30 days). The server
turns it into an absolute time and returns it as `expires_at`, an RFC 3339 UTC
timestamp such as `2027-01-01T00:00:00.000Z`. That timestamp is part of the
`challenge` string the wallet signs.

`expires_at` is a response field only. If a request sends it, it is ignored, and
a request that sends it instead of `expires_in_seconds` is rejected.

| Problem with `expires_in_seconds` | Status | Body |
|---|---|---|
| Missing | 422 | plain text containing ``missing field `expires_in_seconds` `` |
| Negative, fractional or not a number | 422 | plain text describing the invalid value |
| Below 60 (including 0) or above 2592000 | 400 | the JSON below |

```json
{
  "error": "Session-key scopes, expiry, asset, or spend limit are invalid.",
  "code": "INVALID_REQUEST"
}
```

An expiry in the past cannot be expressed as a lifetime, so it has no error of
its own: a negative value fails with the 422 above.

## Key derivation and signing

Set `ZENITH_SESSION_KEY_MASTER` to at least 32 random bytes through the
deployment secret manager. The backend derives a distinct Ed25519 key from this
secret and the random session-key ID; private key material is not stored in the
database or returned by the API. Rotating the master secret changes the derived
keys and invalidates existing grants, so revoke or let grants expire before
rotation.

The spend limit is an integer in the smallest unit of the declared asset.
Transaction builders must call the internal scoped signing function only after
constructing a trusted settlement/exercise transaction hash and supplying its
validated operation, series, asset, and spend amount. The spend reservation is
atomic and is intentionally not refunded when signing fails. Generic
user-supplied transaction payloads are not exposed as a signing endpoint.

The Soroban contract/account must also recognize the derived public key for
transaction authorization. The wallet-signed challenge establishes backend
consent and backend scope enforcement; it does not itself mutate Stellar
account signers or replace a contract's `__check_auth` policy.
