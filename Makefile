# Makefile for the Zenith backend.
#
# `duckdb-demo` queries the Parquet exports produced by
# `zenith-admin export run` (see src/export.rs). It needs DuckDB installed
# (https://duckdb.org/docs/installation/) and at least one export run
# against a database that has data.
#
# Run `make help` to list targets grouped by section, sorted alphabetically.

# The export directory. Must match EXPORT_DIR used for the export run
# (default ./exports).
EXPORT_DIR ?= exports

.PHONY: help duckdb-demo chain-local-up chain-local-down chain-local-deploy sqlx-prepare

help:
	@awk ' \
		/^## / { section = substr($$0, 4); next } \
		/^[a-zA-Z_-]+:/ { \
			target = $$1; sub(/:$$/, "", target); \
			if (target == "help") next; \
			desc = ""; \
			if (match($$0, /## .*/)) desc = substr($$0, RSTART + 3); \
			if (desc == "") { \
				undoc = undoc " " target; \
			} else { \
				key = (section == "" ? "General" : section); \
				entries[key] = entries[key] target "\t" desc "\n"; \
			} \
		} \
		END { \
			for (k in entries) { \
				n = split(entries[k], lines, "\n"); \
				for (i = 1; i <= n; i++) if (lines[i] != "") sorted[k] = sorted[k] lines[i] "\n"; \
			} \
			for (k in sorted) { \
				printf "\n%s:\n", k; \
				cmd = "printf \"%s\" \"" sorted[k] "\" | sort"; \
				while ((cmd | getline line) > 0) { \
					split(line, parts, "\t"); \
					printf "  %-24s %s\n", parts[1], parts[2]; \
				} \
				close(cmd); \
			} \
			if (undoc != "") { \
				printf "\nWARNING: targets missing a ## comment:%s\n", undoc; \
			} \
		}' $(MAKEFILE_LIST)
	@echo "Available targets:"
	@echo "  help               Show this help message"
	@echo "  duckdb-demo        Query analytics exports with DuckDB"
	@echo "  chain-local-up     Start the local Soroban chain"
	@echo "  chain-local-down   Stop the local Soroban chain"
	@echo "  chain-local-deploy Deploy contracts to the local Soroban chain"
	@echo "  compose-reset      Reset the local compose stack (wipes local volumes)"

chain-local-up:
	docker compose -f deploy/soroban-local.yml up -d --wait

chain-local-down:
	docker compose -f deploy/soroban-local.yml down -v

chain-local-deploy:
	bash scripts/deploy-soroban.sh local deploy/local-contracts.json

## Regenerate the committed .sqlx offline query cache from a live database.
## Requires DATABASE_URL to be set in the environment.
sqlx-prepare:
	@if [ -z "$$DATABASE_URL" ]; then \
		echo "error: DATABASE_URL is not set. Export DATABASE_URL to a live database before running 'make sqlx-prepare'." >&2; \
		exit 1; \
	fi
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
