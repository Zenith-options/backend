# Zenith Soroban oracle

`zenith-oracle` stores signed settlement fixings keyed by `(underlying,
expiry)`. Only the configured Ed25519 publisher key can publish. Each fixing
must have a positive `i128` price, use a short uppercase symbol, and be
published from expiry through the following five minutes. A fixing is
immutable once stored; `get_fixing` serves it by key. The admin can rotate the
publisher key or transfer admin authority.

Signatures use the backend's `zenith:fixing:v1|<underlying>|<expiry>|<price>`
UTF-8 message. Contract state includes the fixing's publication timestamp and
emits an event on publication. Persistent entries are extended for up to
30 days on publish and read; deployments must account for Soroban storage TTL
and archival when designing long-term settlement history.

This crate does not connect to the backend publisher, choose or aggregate
market-data sources, or provide a production deployment configuration. The
single publisher key and five-minute policy are explicit trust assumptions,
not a claim that an oracle is safe to use with real funds. Review
[`../../docs/threat-model.md`](../../docs/threat-model.md) before deployment.

## Public API

All items below are exported from `src/lib.rs`.

### Types

- `Fixing` — stored settlement fixing for a `(underlying, expiry)` key.
  - `underlying: Symbol` — short uppercase underlying symbol.
  - `expiry: u64` — expiry timestamp (seconds).
  - `price: i128` — positive settlement price.
  - `published_at: u64` — publication timestamp (seconds).

### Functions

- `initialize(env, admin, publisher)` — sets the admin and Ed25519 publisher
  key. Errors if already initialized or if the admin/publisher is invalid.
- `publish_fixing(env, underlying, expiry, price, signature)` — verifies the
  publisher signature and stores an immutable `Fixing`. Errors if the caller
  is not the publisher, the price is not positive, the symbol is invalid, the
  current time is outside `[expiry, expiry + 5 minutes]`, the signature is
  invalid, or a fixing already exists for the key. Returns the stored
  `Fixing`.
- `get_fixing(env, underlying, expiry) -> Option<Fixing>` — returns the stored
  fixing for the key, or `None` if none exists. Extends the entry TTL on read.
- `rotate_publisher(env, new_publisher)` — admin-only; replaces the publisher
  key. Errors if the caller is not the admin or the new key is invalid.
- `transfer_admin(env, new_admin)` — admin-only; transfers admin authority.
  Errors if the caller is not the admin or the new admin is invalid.

## Build and test

```bash
cargo test -p zenith-oracle
cargo build -p zenith-oracle --target wasm32-unknown-unknown --release
```
