# Makefile for the Zenith backend.
#
# `duckdb-demo` queries the Parquet exports produced by
# `zenith-admin export run` (see src/export.rs). It needs DuckDB installed
# (https://duckdb.org/docs/installation/) and at least one export run
# against a database that has data.

# The export directory. Must match EXPORT_DIR used for the export run
# (default ./exports).
EXPORT_DIR ?= exports

.PHONY: check-docker duckdb-demo chain-local-up chain-local-down chain-local-deploy setup sqlx-prepare help

help:
	@echo "Available targets:"
@echo "  setup               Prepare a local checkout (.env, .sqlx cache)"
	@echo "  chain-local-up      Start the local Soroban chain (requires Docker)"
	@echo "  chain-local-down    Stop the local Soroban chain (requires Docker)"
	@echo "  chain-local-deploy  Deploy contracts to the local chain"
	@echo "  compose-up          Start the local API and database (requires Docker)"
	@echo "  compose-down        Stop the local API and database (requires Docker)"
	@echo "  compose-reset       Delete local data and restart the stack (requires Docker)"
	@echo "  compose-logs        Follow the local stack's logs (requires Docker)"
	@echo "  compose-ps          Show the local stack's containers (requires Docker)"
	@echo "  duckdb-demo         Query analytics exports with DuckDB"
	@echo "  sqlx-prepare        Regenerate the .sqlx offline query cache (requires DATABASE_URL)"

## Fail early, with instructions, when Docker is missing or not running.
check-docker:
	@if ! command -v docker >/dev/null 2>&1; then \
		echo "error: Docker is not installed or not on PATH. Install it (https://docs.docker.com/get-docker/), then run 'docker info' to verify." >&2; \
		exit 1; \
	elif ! docker info >/dev/null 2>&1; then \
		echo "error: cannot reach the Docker daemon. Start Docker Desktop or run 'sudo systemctl start docker', then run 'docker info' to verify." >&2; \
		exit 1; \
	fi

include makefile_compose_reset.mk

chain-local-up: check-docker
	docker compose -f deploy/soroban-local.yml up -d --wait

chain-local-down: check-docker
	docker compose -f deploy/soroban-local.yml down -v

chain-local-deploy:
	bash scripts/deploy-soroban.sh local deploy/local-contracts.json

## Prepare a local checkout. Never needs a database: the .sqlx cache is only
## regenerated when DATABASE_URL is set in the environment.
setup:
	@if [ -f .env ]; then \
		echo ".env already exists, leaving it alone"; \
	else \
		cp .env.example .env && echo "Created .env from .env.example; review it before running"; \
	fi
	@if [ -n "$$DATABASE_URL" ]; then \
		$(MAKE) sqlx-prepare; \
	else \
		echo "DATABASE_URL is not set; keeping the committed .sqlx cache. After changing a query or migration, run: DATABASE_URL=<migrated database> make sqlx-prepare"; \
	fi
	@echo "Setup complete. To build without a database, run: SQLX_OFFLINE=true cargo build"

## Regenerate the committed .sqlx offline query cache from a live database.
## Requires DATABASE_URL to be set in the environment. If the run fails or is
## interrupted, the previous .sqlx is put back; the failed attempt and the
## backup stay under target/ (gitignored, cleared by `cargo clean`).
sqlx-prepare:
	@if [ -z "$$DATABASE_URL" ]; then \
		echo "error: DATABASE_URL is not set. Export DATABASE_URL to a live database before running 'make sqlx-prepare'." >&2; \
		exit 1; \
	fi
	@mkdir -p target && backup=$$(mktemp -d target/sqlx-backup.XXXXXX) || exit 1; \
	cp -a .sqlx "$$backup/previous" || exit 1; \
	restore() { \
		status=$$?; \
		if [ "$$status" -ne 0 ]; then \
			if mv .sqlx "$$backup/failed" && cp -a "$$backup/previous" .sqlx; then \
				echo "error: sqlx prepare failed; previous .sqlx restored" >&2; \
			else \
				echo "error: could not restore .sqlx; the previous cache is in $$backup/previous" >&2; \
			fi; \
		fi; \
		exit "$$status"; \
	}; \
	trap restore EXIT; \
	trap 'exit 130' INT; \
	trap 'exit 143' TERM; \
	cargo sqlx prepare --workspace

## Query the analytics exports with DuckDB: row counts per dataset, a
## per-underlying settlement summary, and the top wallets by realized P&L
## (addresses are hashed, so this is PII-safe by default).
duckdb-demo:
	duckdb -c " \
		SELECT 'positions' AS dataset, COUNT(*) AS rows FROM read_parquet('$(EXPORT_DIR)/positions/*/*.parquet', union_by_name=true) \
		UNION ALL \
		SELECT 'ledger_entries', COUNT(*) FROM read_parquet('$(EXPORT_DIR)/ledger_entries/*/*.parquet', union_by_name=true) \
		UNION ALL \
		SELECT 'price_candles', COUNT(*) FROM read_parquet('$(EXPORT_DIR)/price_candles/*/*.parquet', union_by_name=true) \
		UNION ALL \
		SELECT 'settlements', COUNT(*) FROM read_parquet('$(EXPORT_DIR)/settlements/*/*.parquet', union_by_name=true);"
	duckdb -c " \
		SELECT underlying, COUNT(*) AS settlements, ROUND(SUM(realized_pnl), 2) AS total_realized_pnl \
		FROM read_parquet('$(EXPORT_DIR)/settlements/*/*.parquet', union_by_name=true) \
		GROUP BY underlying ORDER BY total_realized_pnl DESC;"
	duckdb -c " \
		SELECT wallet_address, COUNT(*) AS trades, ROUND(SUM(realized_pnl), 2) AS total_realized_pnl \
		FROM read_parquet('$(EXPORT_DIR)/settlements/*/*.parquet', union_by_name=true) \
		GROUP BY wallet_address ORDER BY trades DESC LIMIT 10;"
