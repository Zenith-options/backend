# Settlement statements and confirmations

`GET /api/v1/settlement/statements?from=<unix>&to=<unix>&format=csv|pdf`
renders the authenticated wallet's settlement activity in stable
`(occurred_at, id)` order. Supply `record_id` to render a single activity
record as a trade confirmation. The endpoint rejects ranges longer than 366
days and periods containing more than 50 records. Periods with no settlement
activity respond with `404` and the standard API error envelope carrying the
machine-readable code `STATEMENT_EMPTY_PERIOD` (see `docs/error-codes.json`),
so clients can show an explanation instead of an empty document.

Statements are rendered from `settlement_activity`, which stores exercises,
assignments, transfers, cash movements, and fees with their chain transaction
hashes. The schema and both renderers avoid request-time timestamps, so the
same stored rows and query produce byte-identical output.

Generated PDFs carry a document title (the account and statement period) in
the info dictionary and a language tag (`en`) in the document catalog, so
assistive technology announces the statement by name and language rather than
by filename.

## Content negotiation

The endpoint honours the request `Accept` header. When the client sends
`Accept: text/plain` or `Accept: text/csv`, the same statement data is returned
as plain text with `Content-Type: text/plain; charset=utf-8`. The text rendering
contains the same figures as the PDF in a linear reading order and does not
rely on column alignment, so it is usable with screen readers. When no `Accept`
header is sent, or an unsupported media type is requested, the endpoint keeps
its default `application/pdf` response.

When statement generation fails, the endpoint responds with the standard API
error envelope instead of an empty body. The response carries the
machine-readable code `STATEMENT_GENERATION_FAILED` (see
`docs/error-codes.json`) so clients can distinguish a generation failure from
a missing statement. The success path and the generated file format are
unchanged.

The current repository has no configured document-signing key or chain-event
projection writer for this SQLite service. This endpoint therefore emits
deterministic, unsigned reports; it must not be represented as a signed
authoritative statement until those integrations are provided.
