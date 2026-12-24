# Fuzzing Guide — Zenith Backend

This directory contains [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)
(libFuzzer) targets for the attack surface described in
[issue #117](https://github.com/owner/repo/issues/117).

---

## Prerequisites

cargo-fuzz requires **Rust nightly** and **cargo-fuzz** to be installed:

```bash
rustup install nightly
cargo install cargo-fuzz --locked
```

You must run all `cargo fuzz` commands from the **workspace root**
(`/path/to/zenith-backend/`), not from inside `fuzz/`.

---

## Fuzz targets

| Target | What it fuzzes | Key properties asserted |
|---|---|---|
| `strkey_decode` | `decode_stellar_public_key` and `encode_stellar_public_key` | Never panics; encode→decode round-trip is identity; result always starts with `G` |
| `auth_nonce_message` | Wallet-address validation path in the nonce endpoint | Never panics on any UTF-8 input; valid addresses round-trip; padded addresses build the same message as clean ones; blank addresses are rejected |
| `auth_verify_request` | Signature verification: base64 decode, ed25519 key construction, `verify_strict` | Never panics on any byte sequence |
| `black_scholes` | `black_scholes()` pricing over the full f32-range input space | Finite output; premium ≥ 0; time_value ≥ 0; delta in [0,1]/[-1,0]; gamma/vega ≥ 0; put-call parity within 1e-4 × spot |
| `implied_vol` | `implied_vol()` Newton-Raphson solver | Never panics; `Some(iv)` is finite and positive; round-trip via BS within 1e-3 |
| `payoff_series` | `combined_pnl`, `combined_payoff_series`, `net_premium` | Series length = steps+1 (1 for a zero-width range); every point matches direct `combined_pnl`; long+short twin nets to ~0 |
| `json_open_position` | JSON deserialization of `OpenPositionRequest` and `RollPositionRequest` | Never panics; all f64 fields are finite when deserialization succeeds; past expiries are rejected |
| `json_payoff_request` | JSON deserialization of `PayoffRequest` (variable-length `legs` array) | Never panics; runs math on valid inputs |
| `json_alert_request` | JSON deserialization of `CreateAlertRequest`, `AddWatchlistRequest`, `NonceRequest`, `VerifyRequest` | Never panics |
| `cursor_query` | URL-encoded `limit`/`offset` query-string decoding for list endpoints | Never panics; limits below 1 rejected, accepted limit always ∈ [1, 200]; clamped limit always ∈ [1, 200]; offset always ≥ 0 |
| `settlement_price` | `validate_price` and `determine` | Only finite, strictly positive prices are accepted; a window containing a non-positive price never settles |

---

## Running a single target locally

```bash
# Run with the committed seed corpus (fast smoke-test):
cargo fuzz run strkey_decode fuzz/corpus/strkey_decode -- -timeout=30 -max_total_time=60

# Run with no time limit until Ctrl-C or a crash:
cargo fuzz run black_scholes fuzz/corpus/black_scholes -- -timeout=30

# Run with a larger max input size (default is 4096 bytes):
cargo fuzz run json_payoff_request -- -timeout=30 -max_len=65536
```

## Running all targets

```bash
for target in strkey_decode auth_nonce_message auth_verify_request \
              black_scholes implied_vol payoff_series \
              json_open_position json_payoff_request json_alert_request \
              cursor_query; do
  echo "=== $target ==="
  cargo fuzz run "$target" "fuzz/corpus/$target" \
    -- -timeout=30 -max_total_time=300 -max_len=4096
done
```

---

## Investigating a crash

When libFuzzer finds a crash it writes the minimised input to
`fuzz/artifacts/<target>/crash-<sha1>`.

```bash
# Reproduce the crash:
cargo fuzz run strkey_decode fuzz/artifacts/strkey_decode/crash-<sha1>

# Minimise the input further:
cargo fuzz tmin strkey_decode fuzz/artifacts/strkey_decode/crash-<sha1>

# Get a human-readable hex dump of the crashing input:
xxd fuzz/artifacts/strkey_decode/crash-<sha1>
```

Add a regression test in `src/<module>.rs` or `tests/<module>_test.rs`
that directly exercises the crashing input, so the crash stays fixed.

---

## CI integration

The workflow at `.github/workflows/fuzz.yml` runs two strategies:

| Trigger | Budget | Description |
|---|---|---|
| `pull_request` / `push` | 5 min per target | Smoke-test: catch obvious regressions introduced by a PR |
| `schedule` (nightly, 02:00 UTC) / `workflow_dispatch` | 10 min per target | Deeper batch run: grows the corpus over time |

Each run:
1. Restores the corpus from the previous nightly run (if available).
2. Fuzzes with `-timeout=30` (hang protection) and `-max_total_time=<budget>`.
3. Uploads the corpus snapshot as a GitHub Actions artefact.
4. On failure, uploads the `fuzz/artifacts/<target>/` directory.
5. On nightly failures, minimises each crash before uploading.

---

## Adding a new target

Use [`fuzz_targets/cursor_query.rs`](fuzz_targets/cursor_query.rs) as a template:
a target is a `#![no_main]` file that declares
`libfuzzer_sys::fuzz_target!(|data: &[u8]| { ... })` and asserts the properties
that must hold for every input. No new target is added by this guide; it only
documents the steps.

1. Create `fuzz/fuzz_targets/<name>.rs` following that template (from this
   README the same file is `fuzz_targets/<name>.rs`). Use lowercase with
   underscores for `<name>`: it is the binary name, the corpus directory and
   the `cargo fuzz run` argument.
2. Register the target in `fuzz/Cargo.toml` with its own `[[bin]]` entry.
   Paths in that file are relative to `fuzz/`:

   ```toml
   [[bin]]
   name = "<name>"
   path = "fuzz_targets/<name>.rs"
   test = false
   doc = false
   ```

3. Seed `fuzz/corpus/<name>/`: **one file per seed**, each named
   descriptively after the case it covers. For example,
   `fuzz/corpus/cursor_query/` contains `default_page`, `min_limit`,
   `over_max_clamped`, `non_numeric`, `i64_max`, etc. The filename is the
   documentation, so prefer `empty_object` over `seed1`.
4. Add `<name>` to both `matrix.target` lists in `.github/workflows/fuzz.yml`
   (PR/push and nightly) so CI picks the target up.
5. Smoke-test from the **workspace root**, not from `fuzz/`:

   ```bash
   cargo fuzz run <name> fuzz/corpus/<name> -- -timeout=30 -max_total_time=60
   ```

   libFuzzer grows the committed corpus with new interesting inputs and writes
   crashes to `fuzz/artifacts/<name>/`; see "Investigating a crash" above.

---

## Findings during development

| # | Target | Finding | Status |
|---|---|---|---|
| — | all | No panics, property violations, or hangs found in the seed corpus runs | N/A |

*(Update this table as crashes are discovered and fixed.)*
