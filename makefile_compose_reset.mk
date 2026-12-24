# Docker Compose targets, included by the main Makefile (which defines
# check-docker).

.PHONY: compose-up compose-down compose-reset compose-logs compose-ps

compose-up: check-docker
	docker compose -f deploy/docker-compose.yml up -d

compose-down: check-docker
	docker compose -f deploy/docker-compose.yml down

compose-reset: check-docker
	@echo "Resetting Docker Compose stack..."
	@echo "⚠️  WARNING: This will delete all local data in volumes (database, etc.)"
	docker compose -f deploy/docker-compose.yml down -v
	@echo "✓ Volumes deleted"
	docker compose -f deploy/docker-compose.yml up -d
	@echo "✓ Stack brought back up with clean schema"
	@echo ""
	@echo "The local API and database are ready at:"
	@echo "  - API: http://localhost:8080"
	@echo "  - Postgres: localhost:5432"

# Local development helper
compose-logs: check-docker
	docker compose -f deploy/docker-compose.yml logs -f

compose-ps: check-docker
	docker compose -f deploy/docker-compose.yml ps
