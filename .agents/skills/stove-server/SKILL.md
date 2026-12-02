---
name: stove-server
description: Configure a local or shared Stove Server, including storage, gateway routes, retention, and dashboard ingestion performance. Use for server deployments and tuning; use the stove skill to configure a test suite.
---

# Configure Stove Server

Identify the deployed binary or image and the file or manifest that starts it. Check `stove --version` and `stove --help` on that build; a released server may predate the batching options. For a running deployment, `GET /api/v1/meta` reports `stove_server_version`. Change the configuration used by that deployment.

## Choose storage and endpoints

- For one local process, run `stove`: UI, REST and MCP use HTTP port 4040; dashboard event ingestion also accepts gRPC on 4041. The CLI stores SQLite data in `~/.stove-dashboard.db`. In the container, mount `/data` to persist SQLite.
- For multiple replicas, use the same PostgreSQL database and server version on every replica. Never share a SQLite volume between replicas. Mount the PostgreSQL URL as a read-only secret and set `database_url_file` to its path. Keep both ports on a trusted network: Stove has no built-in authentication.
- Behind an HTTPS gateway, set `public_url` to the external base URL including its path prefix (for example, `https://stove.example/observe`). The HTTP event client uses this base URL; MCP uses `<base>/mcp`. Forward both event POST routes and preserve the `Stove-Event-Batch-Size` response header. If profiling is enabled, also forward `POST /ingest`.

## Set startup options

Start with `stove --config-file /etc/stove/stove.toml`, or set `STOVE_CONFIG_FILE`. TOML and JSON use the same keys. Precedence is CLI flag, environment variable, file, then built-in default. Restart each replica after changing startup settings.

| File key | Environment variable | CLI flag | Default and effect |
| --- | --- | --- | --- |
| `http_batch_size` | `STOVE_HTTP_BATCH_SIZE` | `--http-batch-size` | 256 events per HTTP request, subject to the 1 MiB batch limit. The client sends a lone event immediately. |
| `grpc_batch_size` | `STOVE_GRPC_BATCH_SIZE` | `--grpc-batch-size` | 256 events per gRPC batch, subject to the same 1 MiB limit. |
| `postgres_group_size` | `STOVE_POSTGRES_GROUP_SIZE` | `--postgres-group-size` | 32 consecutive events from one run per PostgreSQL transaction, within one HTTP or gRPC batch. SQLite commits each event separately. |

All counts accept 1–1024. Set a count to 1 to turn off that form of grouping. `STOVE_HTTP_EVENT_LIMIT_MIB` (default 64) limits **individual HTTP** events; raising it does not raise the 1 MiB batch limit.

Retention and idle expiry behave differently from batching: startup settings seed a new database. On an existing database, inspect `/admin` for the persisted policy. Defaults are 3 passed and 5 failed runs per app and 3600 seconds without ingestion for an active run. Lower retention quotas can prune evidence immediately.

## Verify delivery and tune

1. From the runner's network, check `GET <base>/api/v1/health` for storage health. For HTTP batching, confirm `<base>/api-docs/openapi.json` lists `POST /api/v1/events/batch`.
2. Run a representative suite. For gRPC, check that the first `SendEvent` acknowledgement sets `max_batch_events` and queued events then use `SendEventBatch`. For HTTP, the first successful `POST /api/v1/events` should return `Stove-Event-Batch-Size: 256` (or the configured count). Check that queued events then reach `POST /api/v1/events/batch`. If the header or route is missing, check the deployed versions and gateway before increasing limits.
3. Measure from the last test to process exit with the same suite, concurrency and network conditions. Start at 256/32; change one count at a time. Compare repeated runs and verify that the recorded run ended with the expected test count and evidence. Larger PostgreSQL groups reduce commits but can hold locks longer. The runner's `Stove.stop(gracefulTerminationWait = …)` controls waiting **without progress**, not a hard deadline or a server batching setting.

See the [server options reference](https://trendyol.github.io/stove/Components/18-dashboard/#server-options-reference) for other flags and [multi-replica deployment](https://trendyol.github.io/stove/Components/18-dashboard/#run-multiple-replicas) for a Kubernetes manifest, connection budget and shutdown settings.
