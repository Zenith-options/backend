# Chain operations and safety

`/health` remains process liveness. Chain readiness combines hysteretic RPC probes, signer reachability, and indexer lag. Metrics use bounded labels only; correlation IDs link jobs to hashes in records and traces without using either as metric labels.

Privileged signing is default-deny: the contract and method must be allowlisted and fee, per-transaction amount, and per-asset rolling spend must remain below configured ceilings. `CHAIN_SUBMISSIONS_ENABLED=false` is an immediate kill switch; ingestion stays active and already-broadcast transactions may still confirm.

`CHAIN_MODE=paper` performs no RPC requests, `shadow` indexes and compares without changing user state, and `live` treats chain state as authoritative. Live mode fails closed during degradation and never falls back to paper accounting.

Start a disposable network with `make chain-up`, then deploy pinned contract WASM using a preconfigured secret-backed Stellar identity with `make chain-deploy`. The generated JSON descriptor is the contract registry input.

## Rolling restarts and graceful shutdown

On `SIGTERM` the server stops accepting new connections and drains in-flight requests before exiting. The drain timeout is read from configuration (not a hard-coded constant). At shutdown start the server logs the number of in-flight requests; if the timeout expires first, it logs the count still running and exits non-zero so the deploy is flagged. A clean drain exits with code 0. During rolling restarts, allow at least the configured drain timeout plus readiness probe slack before terminating the next instance.
