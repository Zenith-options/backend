# Zero-Downtime Migration Policy (Expand / Contract)

## Guidelines
1. **Never Drop or Rename Columns Directly**: Use the expand/contract parallel change pattern across two release cycles.
2. **Nullable or Default Values**: Always supply a `DEFAULT` for newly added `NOT NULL` columns.
3. **Down Migrations**: Every `.sql` migration must have a matching `.down.sql` file.
4. **Linter Annotations**: If a destructive operation is strictly required, annotate with `-- lint:allow reason: <explanation>`.

## Failure Output
When a migration fails, the runner exits non-zero and reports the migration name together with the database driver's error message and SQLSTATE code (where available). The full SQL statement is not logged, since it may contain secrets.
