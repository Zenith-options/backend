# Log diagnostics runbook

How to find out why an API request failed, using only the logs.

The API writes one line per event to stdout as `key=value` text, not JSON.
The format and default levels are set by `init_tracing` in `src/lib.rs`, and
the per-request lines come from the `TraceLayer` in the router.

## Before you filter

- **Strip the colour codes.** Lines contain ANSI escapes by default, even when
  stdout is not a terminal, and they split `status=503` so a plain `grep` for
  it finds nothing. Use the `sed` below, or set `NO_COLOR=1` on the container.
- **Check `RUST_LOG`.** The default is `zenith_backend=info,tower_http=debug`.
  `RUST_LOG=info` hides the `status` line, so 4xx responses disappear from the
  logs entirely. 5xx responses still log an `ERROR` line.
- **The request ID is not logged.** Responses carry an `x-request-id` header,
  but no log line includes it. Match on time, `method` and `uri` instead.

## Fields

Every line starts with a UTC timestamp, a level and, for events inside a
request, a `request{...}` block. The target (the module that logged the
event) follows.

| Field | Where | Meaning |
|---|---|---|
| `method` | `request{...}` | HTTP method |
| `uri` | `request{...}` | Path and query string as requested |
| `version` | `request{...}` | HTTP version |
| `status` | `tower_http::trace::on_response`, `DEBUG` | Response status code, for every response |
| `latency` | `on_response` and `on_failure` | Time to respond, in whole milliseconds |
| `classification` | `tower_http::trace::on_failure`, `ERROR` | Status code and reason, 5xx only |
| `error` | `zenith_backend` events | Underlying cause, such as the database error |
| `context` | `database operation failed` events | The operation that failed, such as `load alerts` |

Some `zenith_backend` events add their own fields, such as `underlying`.

## Filters

List failed requests from the API pods:

```bash
kubectl logs -l app.kubernetes.io/component=api --tail=-1 --since=1h \
  | sed 's/\x1b\[[0-9;]*m//g' \
  | grep -E 'status=[45][0-9]{2}'
```

This repository does not configure a log aggregator. If you ship the logs to
Loki, this is the equivalent query (adjust the label to your setup):

```logql
{app_kubernetes_io_component="api"} | decolorize |~ `status=[45][0-9]{2}`
```

## Worked example: `/health` returns 503

1. List failed requests with the filter above. It selects:

   ```text
   2026-12-22T15:07:10.450134Z DEBUG request{method=GET uri=/health version=HTTP/1.1}: tower_http::trace::on_response: finished processing request latency=0 ms status=503
   ```

2. Take the `uri` and look at everything logged for it around that time:

   ```bash
   kubectl logs -l app.kubernetes.io/component=api --tail=-1 --since=1h \
     | sed 's/\x1b\[[0-9;]*m//g' \
     | grep -F 'uri=/health '
   ```

   ```text
   2026-12-22T15:07:10.449966Z DEBUG request{method=GET uri=/health version=HTTP/1.1}: tower_http::trace::on_request: started processing request
   2026-12-22T15:07:10.450082Z ERROR request{method=GET uri=/health version=HTTP/1.1}: zenith_backend: health check: database unavailable error=attempted to acquire a connection on a closed pool
   2026-12-22T15:07:10.450134Z DEBUG request{method=GET uri=/health version=HTTP/1.1}: tower_http::trace::on_response: finished processing request latency=0 ms status=503
   2026-12-22T15:07:10.450147Z ERROR request{method=GET uri=/health version=HTTP/1.1}: tower_http::trace::on_failure: response failed classification=Status code: 503 Service Unavailable latency=0 ms
   ```

3. Read the `zenith_backend` line between `started` and `finished`. Its `error`
   field is the cause: here, the database pool was closed.

If there is no `zenith_backend` line, the handler rejected the request without
logging a reason, which is normal for 4xx responses. The reason, if there is
one, is in the response body. Concurrent requests to the same `uri` interleave
and cannot be told apart from the logs alone.
