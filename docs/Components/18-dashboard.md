# Dashboard

A web UI for evidence emitted by registered Stove systems. Timelines, span trees, snapshots, and Kafka explorer views live in SQLite by default, or in PostgreSQL for a shared deployment. The browser reads the selected run over REST. Choose **1s**, **2s**, **5s** (default), **10s**, or **Off** in the header, or use **Refresh now**.

<div class="stove-tldr" markdown>
<span class="stove-tldr-title">In 30 seconds</span>
Install <code>stove-server</code>, run <code>stove</code>, add <code>dashboard { }</code> in <code>Stove().with</code>, then open <code>http://localhost:4040</code>. The dashboard stays empty until tests stream events to the server.
</div>

Current server versions start the dashboard with bare `stove`; older docs and scripts may still show `stove serve`.

## Preview

**[Open the interactive dashboard demo →](https://trendyol.github.io/stove/dashboard-demo/)**

Explore the full dashboard with fictional checkout runs: follow a payment timeout through the timeline and trace, inspect mock requests and OIDC snapshots, browse Kafka evidence, and compare historical runs. **Replay a test** starts a fresh run that you can follow with the refresh controls. The admin page includes a working SQLite workbench and retention controls.

The demo stores its data only in browser memory. **Reset demo** restores the sample runs; reloading starts fresh too. No Stove server, Docker, or installation is required.

<iframe
  class="stove-dashboard-demo"
  src="https://trendyol.github.io/stove/dashboard-demo/"
  title="Interactive Stove dashboard demo"
  loading="lazy"
  allow="fullscreen"
></iframe>

## Run environment and lifecycle

From 0.29.0, **Run environment** lists every registered system, keyed instance, and the application under test (AUT), including components with no observed activity. Expand a component to inspect preparation, startup, and cleanup phases with their status, duration, and failure. Registration describes the run's scope; test evidence shows what actually happened.

Reading `stove.runComponents()` during configuration previews the current registrations. The inventory is captured when `run()` starts, updated live, and persisted by `stove-server` in SQLite or PostgreSQL. Failed startup and cleanup mark the run failed without inventing failed tests. Startup failures remain visible alongside successful cleanup. Older runs without inventory fall back to their reported system names.

The dashboard exports observations through one `stove.events` subscription. You can also register lifecycle callbacks in the Stove configuration, even when the dashboard is disabled.

```kotlin
import com.trendyol.stove.events.SystemStarted
import com.trendyol.stove.postgres.PostgresqlSystem
import com.trendyol.stove.system.Stove

val stove = Stove {
  events {
    observe<SystemStarted> { println("${it.source.name} started in ${it.duration}") }
    onSystemStarted<PostgresqlSystem> { println("PostgreSQL is ready") }
    onSystemStopped<PostgresqlSystem> { println("PostgreSQL cleanup completed") }
    onSystemFailed<PostgresqlSystem> { println("PostgreSQL ${it.phase} failed: ${it.error.message}") }
  }
}
```

Each successful system start or close produces one event per registration. `SystemStopped` means `close()` succeeded, including cleanup after a failed startup; it does not imply the system started successfully. `SystemFailed` identifies a failed lifecycle phase and its exception; cancellation is recorded in the environment instead. Run observers close after the event stream is disconnected, so their close is not reported as a system event. Pass a registration key to any of the three helpers to select one database, for example `onSystemStarted<PostgresqlSystem>(AnalyticsDb) { ... }`. Callbacks run in registration order on the asynchronous event dispatcher. Keep them short; startup proceeds independently. Let the lifecycle owner call `flush()` and `close()` outside callbacks.

To manage subscriptions in your own coroutine scope, collect the flows directly.

```kotlin
import arrow.core.getOrElse
import com.trendyol.stove.events.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*

// Use a scope you own. Start collecting before stove.run().
val observations = scope.launch(start = CoroutineStart.UNDISPATCHED) {
  stove.events.stream.collect { envelope ->
    when (val event = envelope.event) {
      is RunStarting -> println("${envelope.runId}: ${event.components.size} components")
      is EnvironmentChanged -> println(event.components)
      is RunFinished -> println(event.failure.getOrElse { "Run finished" })
    }
  }
}

// StateFlow also gives late collectors the latest inventory.
val inventory = scope.launch {
  stove.events.environment.collect { components -> println(components) }
}
// After handling the final event, cancel your collectors or their scope.
```

Events also include test starts, failures and ends, report entries, snapshots, spans, mock interactions, and mock warnings. Existing evidence stores remain authoritative. `stream` is a `SharedFlow` of ordered envelopes with run ID, event ID, sequence, and timestamp, with no replay. `environment` is a `StateFlow` of the latest inventory; intermediate states may be conflated. Custom systems appear automatically when registered; their existing lifecycle interfaces determine which phases are recorded.

`stove.events` is an observation view: it exposes the streams, run identity, and `flush()`. Integrations publish observed facts with `stove.publish(event)`. Stove owns source connections, dispatch, and shutdown; observers cannot close or mutate its dispatcher.

The first failed report entry in each test triggers a synchronous snapshot of matching systems. Later failures in that test still produce report entries, but do not trigger more failure snapshots. Test end captures all reporting systems before ordinary end listeners clean up. Closing a standalone dashboard takes a checkpoint; the test remains active for other observers. Their captured values are then delivered through the same stream. At shutdown, Stove waits up to 30 seconds for unfinished snapshots before continuing cleanup and discarding late snapshot results. Dashboard test timestamps and durations use the time Stove observed each event.

Source callbacks enqueue observations into an unbounded channel. Enqueuing does not suspend; snapshot capture runs synchronously. Slow collectors can increase memory use, and events dispatched without subscribers are not retained. Collectors own their coroutine scope and error handling; catch recoverable exceptions inside `collect` if collection should continue. Cancelling one collector does not cancel the event stream. `flush()` waits for in-flight capture and returns the last dispatched sequence; consumers that need a processing guarantee must acknowledge that sequence themselves. Flows remain open after shutdown, so cancel collectors when finished.

The dashboard keeps observing through cleanup, waits up to 30 seconds for its collector to process pending observations, then drains its export queue until it finishes or goes 30 seconds without processing an event. To give a slow receiver more time, call `Stove.stop(gracefulTerminationWait = 5.minutes)` (import `kotlin.time.Duration.Companion.minutes`). This changes the export inactivity timeout, not the total runtime of teardown. Delivery is best effort: an unavailable receiver can leave observations undelivered, which is logged. Upgrade both client and server to ingest the environment event. Inventory does not inspect system configuration; phase errors contain the original exception message or, when absent, the exception class name.

## Open evidence from a report

Agent reports can link directly to a run, test, or specific record. Opening a citation selects the right tab, highlights the record, and opens its inspector. You can copy that link from the dashboard, expand the surrounding context, or choose **Show full test**. Browser back and forward restore earlier selections.

A cited retry stays on that exact attempt even if a later attempt passed. Snapshot links can open one JSON value and let you return to the complete snapshot. Evidence with no test attribution opens at run scope. If a record was removed by retention or a link points to the wrong scope, the dashboard shows it as unavailable.

Set `public_url = "https://stove.example/observe"` in the server configuration to publish links for readers. Stove serves UI assets, REST, and MCP under that prefix as well as its usual root paths, so gateways can preserve or strip the prefix. The URL accepts HTTP(S), with no credentials, query, or fragment. This configures addresses only; existing deployment access controls still apply.

## Monitor deployed storage

Stove exports Prometheus metrics at `/metrics` on its HTTP port, including database operation latency, connection/lock contention, ingestion and retention counters, and SQLite/PostgreSQL diagnostics. A configured public URL prefix also applies to this endpoint. Scrape each deployed server instance directly and use Grafana for charts.

See the [monitoring guide, scrape configuration, alert rules, and PromQL examples](https://github.com/Trendyol/stove/tree/main/server/stove-server/monitoring). Metrics collection is automatic; scrapes remain available when the database is busy or unavailable.

## Install the server

=== "Homebrew"

    ```bash
    brew install trendyol/trendyol-tap/stove
    ```

=== "curl"

    ```bash
    curl -fsSL https://raw.githubusercontent.com/Trendyol/stove/main/server/stove-server/install.sh | bash
    ```

=== "Manual"

    Download the right binary from [releases](https://github.com/Trendyol/stove/releases) and add to `$PATH`.

=== "Docker"

    Pull the published GHCR image that matches the Stove version used by your tests:

    ```bash
    docker pull ghcr.io/trendyol/stove-server:0.29.0
    ```

Verify: `stove --version`.

Upgrade an existing install (Homebrew caches the tap, so refresh it first):

```bash
brew update           # refresh the tap manifests so new versions are visible
brew upgrade stove
```

### Dev channel (`stove-next`)

Want the latest changes before a release? Every Maven snapshot publish also ships the server as a rolling dev channel, versioned to match the snapshot (e.g. `1.0.0.57-SNAPSHOT`):

```bash
brew install trendyol/trendyol-tap/stove-next
```

Both formulae install the same `stove` binary, so they conflict — switch channels by uninstalling one first:

```bash
brew uninstall stove && brew install trendyol/trendyol-tap/stove-next   # stable → next
brew uninstall stove-next && brew install trendyol/trendyol-tap/stove   # next → stable
```

New snapshots replace the channel in place; `brew update && brew upgrade stove-next` moves you to the latest. Older snapshot binaries are not kept — if you need a version that stays put, use the stable `stove` formula.

## Start the dashboard

```bash
stove                                  # default UI/REST/MCP port 4040, gRPC port 4041
stove --public-url https://stove.example/observe  # public browser URL and optional gateway prefix
stove --port 9000 --grpc-port 9001     # override ports
stove --retention-passed-runs-per-app 3 --retention-failed-runs-per-app 5  # independent per-app quotas; 0: unlimited
stove --run-idle-timeout-seconds 3600  # delete idle runs after 1 hour without ingestion (0: disabled)
stove --fresh-start                    # back up and recreate the DB, then start
stove --db ./my-stove.sqlite           # custom DB path
stove --database-url postgresql://stove:secret@db.example/stove
stove --config-file /etc/stove/stove.toml
stove --clear                          # clear stored runs and exit
```

Open the printed URL. Empty until tests run.

### Configuration files and secrets

Production deployments can mount a TOML or JSON configuration file and keep the PostgreSQL URL in a separate secret file. For example, `/etc/stove/stove.toml` can contain:

```toml
port = 4040
grpc_port = 4041
http_batch_size = 256
grpc_batch_size = 256
postgres_group_size = 32
database_url_file = "/run/secrets/stove/database-url"
retention_passed_runs_per_app = 3
retention_failed_runs_per_app = 5
run_idle_timeout_seconds = 3600
log_format = "json"
```

The equivalent JSON keys are identical:

```json
{
  "port": 4040,
  "grpc_port": 4041,
  "http_batch_size": 256,
  "grpc_batch_size": 256,
  "postgres_group_size": 32,
  "database_url_file": "/run/secrets/stove/database-url",
  "retention_passed_runs_per_app": 3,
  "retention_failed_runs_per_app": 5,
  "run_idle_timeout_seconds": 3600,
  "log_format": "json"
}
```

Start it with `stove --config-file /etc/stove/stove.toml`, or set `STOVE_CONFIG_FILE` to the path. A secret file contains only the connection URL and may end with a newline. `--database-url-file` and `STOVE_DATABASE_URL_FILE` provide the same indirection without a general configuration file.

CLI arguments and `STOVE_*` environment variables override the configuration file, which overrides built-in defaults. Configure only one of `database_url` and `database_url_file` at a given precedence level. Relative `db` and `database_url_file` paths inside a configuration file are resolved from that file's directory. Stove reads configuration and secrets once during startup, so restart replicas after rotating either file. Prefer a read-only secret mount over an inline URL, an environment variable, or a command-line argument because those values can be exposed by deployment inspection or process listings.

### Server logging

Server logs default to newline-delimited JSON on stdout, suitable for ingestion into Elasticsearch and viewing in Kibana. Each event includes `timestamp`, `level`, `target`, and a `fields` object containing `message` and any structured event fields. Startup endpoints are also logged as structured fields, without a plain-text banner in JSON mode.

Use `stove --log-format text` for readable terminal output, or set `STOVE_LOG_FORMAT=text`. Configuration files accept `log_format = "json"` or `log_format = "text"` (JSON files use the same key). Precedence is CLI flag, environment variable, configuration file, then the JSON default.

`RUST_LOG` controls filtering for either format and defaults to `info`, for example `RUST_LOG=stove=debug,info stove`. CLI help, configuration errors before logging initializes, and interactive skills prompts remain plain text; prompts go to stderr.

## Run with Docker

The image serves the dashboard, REST API, and MCP on port `4040`, and receives test events over gRPC on port `4041`. It runs as a non-root user. The current release workflow publishes Linux AMD64 images; ARM64 publishing is disabled. Check a specific tag with `docker buildx imagetools inspect ghcr.io/trendyol/stove-server:<version>` before choosing another architecture.

Use `ghcr.io/trendyol/stove-server:latest` to follow stable releases or `ghcr.io/trendyol/stove-server:snapshot` to follow development snapshots. Publishing a Maven snapshot also publishes the matching server image with both its versioned tag (for example, `:1.0.0.558-SNAPSHOT`) and `:snapshot`. Snapshot publications never update `:latest`.

Manual container builds whose version ends in `-SNAPSHOT` (case-insensitive) also update `:snapshot`. Other prereleases, such as `0.28.0-beta.1`, receive only their versioned tag. Choose a versioned tag to select a specific build.

For a local or single-host installation, persist SQLite at `/data`:

```bash
docker run -d \
  --name stove \
  --restart unless-stopped \
  -p 4040:4040 \
  -p 4041:4041 \
  -v stove-data:/data \
  ghcr.io/trendyol/stove-server:0.29.0
```

### Build the image

Build from source at the repository root:

```bash
docker build -f server/stove-server/Dockerfile --build-arg STOVE_VERSION=dev -t stove-server:dev .
server/stove-server/scripts/verify-image.sh stove-server:dev dev
```

Image builds bundle the checked-in REST types; server CI verifies that they match the Rust API. After changing the API locally, run `npm run generate:api` in `server/stove-server/spa` before building the image.

The image publishing workflow builds the SPA and release binary on the runner with npm and Rust dependency caches, then packages only the binary using `BINARY_SOURCE=prebuilt-binary`. That build context must contain an executable named `stove` compiled for the target Linux architecture. Compilation uses Ubuntu 22.04 to keep its glibc requirement compatible with the Debian Bookworm runtime. The workflow checks health, version, embedded SPA, and Prometheus metrics in the resulting image before publishing tags.

### Local PostgreSQL stack

To run the current source against PostgreSQL without preparing a database manually:

```bash
cd server/stove-server
just postgres-up
```

This builds the local Stove image, starts PostgreSQL 19, waits for it to become healthy, applies Stove migrations, and exposes:

- dashboard, REST, admin, and MCP at `http://localhost:4040`;
- gRPC ingestion at `localhost:4041`;
- PostgreSQL at `localhost:5433`, using `stove` for the local-only database, user, and password.

The PostgreSQL volume survives normal restarts. Use `just postgres-logs` to follow Stove, `just postgres-down` to stop both containers, or `just postgres-reset` to stop them and permanently delete the local database volume. Override ports or retention with `STOVE_HTTP_PORT`, `STOVE_GRPC_PORT`, `STOVE_POSTGRES_PORT`, `STOVE_RETENTION_PASSED_RUNS_PER_APP`, `STOVE_RETENTION_FAILED_RUNS_PER_APP`, and `STOVE_RETENTION_RULES` before running `just postgres-up`.

If the volume contains a PostgreSQL 18 cluster, keep `postgres:18-alpine` in `compose.postgres.yml` until you migrate the cluster or restore a backup into PostgreSQL 19.

For a shared installation, mount a PostgreSQL URL secret and choose how many completed runs to retain per application:

```bash
docker run -d \
  --name stove \
  --restart unless-stopped \
  -p 4040:4040 \
  -p 4041:4041 \
  -v /secure/stove/database-url:/run/secrets/stove-database-url:ro \
  -e STOVE_DATABASE_URL_FILE=/run/secrets/stove-database-url \
  -e STOVE_RETENTION_PASSED_RUNS_PER_APP=3 \
  -e STOVE_RETENTION_FAILED_RUNS_PER_APP=5 \
  ghcr.io/trendyol/stove-server:0.29.0
```

The container applies database migrations when it starts. PostgreSQL uses TLS by default; append `?sslmode=disable` only when the database intentionally has no TLS and the connection stays inside a trusted private network. No `/data` volume is needed with PostgreSQL.

### Run multiple replicas

Multiple Stove pods must all use the same PostgreSQL database. SQLite is intentionally single-process and must not be placed on a shared volume. Put both HTTP and gRPC ports behind services or load balancers; session affinity is not required.

Each dashboard event carries a stable UUID and a per-run sequence. A pod commits the evidence and its deduplication receipt in the same transaction before acknowledging it. PostgreSQL advisory locks serialize ingestion for each run and coordinate retention for each application. A browser can read the committed evidence from any replica.

Allow seven pooled PostgreSQL connections per replica (four dashboard reads, one ingestion write, two database explorer queries), plus one temporary connection for idle-run cleanup and operational headroom. Run the same Stove image on every replica. Concurrent starts of that version are safe because PostgreSQL serializes migrations.

**Upgrading from the SSE dashboard:** Drain ingestion and stop all older Stove Server replicas before starting the first new one. Migration V18 removes the browser replay table and its receipt reference; old servers cannot ingest against the migrated schema. Runs, evidence, and producer receipts are preserved. Keep a pre-upgrade database backup if you need to roll back. Reload open dashboards after the upgrade.

Query connections are managed by Diesel’s `r2d2` integration and `r2d2_postgres`. The pools create connections on demand, validate them on checkout, and replace broken connections. Waiting for pool capacity times out after two seconds with HTTP 503 or gRPC `UNAVAILABLE`; idle connections expire after five minutes and connections are retired after thirty minutes. An interrupted operation is returned as an error rather than automatically replayed.

For Kubernetes, use `/api/v1/meta` as a startup/readiness endpoint, expose `4040` for UI/REST/MCP and `4041` for gRPC, and give SIGTERM at least 10 seconds to drain. Mount ordinary settings from a `ConfigMap` and the connection URL from a `Secret`:

```yaml
apiVersion: v1
kind: ConfigMap
metadata: { name: stove-config }
data:
  stove.toml: |
    port = 4040
    grpc_port = 4041
    database_url_file = "/run/secrets/stove/database-url"
    retention_passed_runs_per_app = 3
    retention_failed_runs_per_app = 5
    run_idle_timeout_seconds = 3600
---
apiVersion: apps/v1
kind: Deployment
metadata: { name: stove }
spec:
  replicas: 2
  selector: { matchLabels: { app: stove } }
  template:
    metadata: { labels: { app: stove } }
    spec:
      securityContext: { fsGroup: 10001 }
      terminationGracePeriodSeconds: 15
      containers:
        - name: stove
          image: ghcr.io/trendyol/stove-server:0.29.0
          args: ["--config-file", "/etc/stove/stove.toml", "--no-skills-check"]
          ports:
            - { name: http, containerPort: 4040 }
            - { name: grpc, containerPort: 4041 }
          volumeMounts:
            - { name: config, mountPath: /etc/stove, readOnly: true }
            - { name: database-url, mountPath: /run/secrets/stove, readOnly: true }
          readinessProbe:
            httpGet: { path: /api/v1/meta, port: http }
      volumes:
        - name: config
          configMap: { name: stove-config }
        - name: database-url
          secret:
            secretName: stove-postgres
            defaultMode: 0440
            items:
              - { key: url, path: database-url }
```

On a new PostgreSQL database, the first replica seeds the shared retention and idle-timeout values from its resolved startup configuration. Later replicas do not overwrite it. Changes made on `/admin` are stored in PostgreSQL, immediately visible to every replica, and survive restarts.

After deployment:

- Users open `http://stove.internal:4040` and administer retained evidence at `/admin`.
- Agents connect to the Streamable HTTP MCP endpoint at `http://stove.internal:4040/mcp`.
- Test processes set `ingestion = DashboardIngestion.Grpc(host = "stove.internal", port = 4041)` so events reach the exposed gRPC port.

The release workflow publishes exact (`0.29.0`), minor (`0.29`), major (`0`), and `latest` tags for stable releases. Pin the exact tag in production so a restart cannot pull a different server version. Keep that version aligned with the Stove dependencies used by the test process.

!!! warning "Trusted networks only"
    The container does not add authentication or authorization. Expose ports `4040` and `4041` only through an internal network, firewall, VPN, or private ingress. Do not publish either port directly to the internet.

## Wire your tests

```kotlin
Stove().with {
    dashboard {
        DashboardSystemOptions(
            appName = "checkout-api",
            metadata = mapOf(
                "team" to "checkout",
                "tribe" to "commerce",
                "gitlab.project" to (System.getenv("CI_PROJECT_PATH") ?: "local"),
                "gitlab.pipeline_id" to (System.getenv("CI_PIPELINE_ID") ?: "local")
            )
        )
        // If you start the server with `stove --grpc-port 9001`, match that here:
        // DashboardSystemOptions(
        //     appName = "my-service",
        //     ingestion = DashboardIngestion.Grpc(port = 9001)
        // )
    }
    // ... other systems + runner
}.run()
```

Now the registered Stove systems stream test events to the dashboard while the server is running.

Metadata is an immutable set of string key/value pairs attached when a run starts. Keys are intentionally open-ended, so CI jobs can describe a run with team, project, pipeline, branch, environment, or any other useful dimensions without a server schema change.

### Ingestion over HTTP(S)

By default the client sends events over plaintext gRPC at `localhost:4041`. Configure another endpoint with `DashboardIngestion.Grpc(host, port)`. When the server sits behind an HTTPS-only ingress or API gateway that cannot forward gRPC — for example a shared dashboard server for CI pipelines — select HTTP ingestion instead:

```kotlin
DashboardSystemOptions(
    appName = "checkout-api",
    ingestion = DashboardIngestion.Http("https://stove-gateway.internal/stove"),
    metadata = mapOf("gitlab.pipeline_id" to (System.getenv("CI_PIPELINE_ID") ?: "local"))
)
```

### Batching and retries

Both transports send the first event immediately and learn the server’s batch limit from its acknowledgement. When events from the same run are already queued, the client sends up to the advertised count (default 256) or 1 MiB per request. It never waits to fill a batch. A lone event or an event too large to batch uses the single-event call. With an older client or server, delivery continues one event at a time.

| Transport | First or single event | How the server advertises batching | Queued events |
| --- | --- | --- | --- |
| gRPC | `SendEvent` | `EventAck.max_batch_events` | One `SendEventBatch` RPC carrying a finite stream of `DashboardEvent` messages. The existing `StreamEvents` RPC still commits each message as it arrives. |
| HTTP(S) | `POST <baseUrl>/api/v1/events` | `Stove-Event-Batch-Size` response header | `POST <baseUrl>/api/v1/events/batch` with length-delimited protobuf events. Gateways must forward both routes and the header. Include any gateway prefix in the base URL, but omit the endpoint path, query, and fragment. |

The server commits a batch in order and acknowledges the last event only after every commit succeeds. By default PostgreSQL groups up to 32 consecutive events from one run per transaction; run start and run end commit separately. If a group fails, it rolls back. If an acknowledgement is lost or a request fails transiently, the client retries the batch once with its original event IDs. If the retry fails or the server rejects the batch, the client replays events individually. The server deduplicates any events already committed.

For a slow CI drain over HTTP, first check that the response to a successful single-event POST includes the batch header and that subsequent requests reach the batch route. Without that negotiation, every event costs one gateway round trip.

| Control | Default | What it changes |
| --- | --- | --- |
| `Stove.stop(gracefulTerminationWait = …)` | 30 seconds | How long the exporter waits without progress. It keeps draining past that interval while progress continues. |
| `STOVE_HTTP_EVENT_LIMIT_MIB` | 64 MiB | The size allowed for one HTTP event. Align the runner, server, and gateway limits for large events. Raising it does not enlarge batches. |
| `STOVE_HTTP_BATCH_SIZE` / `STOVE_GRPC_BATCH_SIZE` | 256 events each | Maximum per request, advertised separately for HTTP and gRPC (1–1024). Set to 1 to use single requests. The 1 MiB batch cap still applies; the client never waits to fill a batch. |
| `STOVE_POSTGRES_GROUP_SIZE` | 32 events | Maximum per PostgreSQL transaction (1–1024), within a single received batch. Set to 1 to commit each event separately. SQLite always commits one at a time. |

Start with the server defaults: 256 events per batch and 32 per PostgreSQL transaction. To tune either limit, change one at a time on every server replica and restart them. Compare time from the last test to process exit at the same concurrency, and check that every event was received.

The server exposes its HTTP API documentation at `/swagger-ui` and its OpenAPI document at `/api-docs/openapi.json`. The ingestion request and response are binary protobuf payloads; the shared `.proto` files in `stove-dashboard-api` remain the authoritative message schema.

For profiling on the same deployment, configure `stove.profiling.serverUrl` separately. Its multipart `POST /ingest` uses the HTTP port too. See [shared profiling deployment](../observability/profiling.md#shared-stove-server-over-https) for a common CI setting, path prefixes, required headers, upload limits, Java certificate trust, authentication limitations, and verification steps.

## What you see

<div class="stove-catalog">
  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>Timeline</strong><span class="stove-sys-card-badge">per test</span></div>
    <p class="stove-sys-card-desc">Chronological list of every HTTP call, DB op, Kafka publish, WireMock match, gRPC call. Click any entry to see request/response payloads.</p>
  </div>
  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>Trace</strong><span class="stove-sys-card-badge">OTel</span></div>
    <p class="stove-sys-card-desc">Interactive span tree with attribute search. Requires <a href="../15-tracing/">Tracing</a> enabled.</p>
  </div>
  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>Snapshots</strong><span class="stove-sys-card-badge">at failure</span></div>
    <p class="stove-sys-card-desc">System state captured when an assertion failed. WireMock unmatched, Kafka topics, DB rows.</p>
  </div>
  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>Kafka Explorer</strong><span class="stove-sys-card-badge">live</span></div>
    <p class="stove-sys-card-desc">All published + consumed messages. Filter by topic, partition, headers. Drill into payloads.</p>
  </div>
</div>

## Application metrics

From 0.29.0, set `metricsUrl` to the full URL of a Prometheus text endpoint the test runner can reach:

```kotlin
dashboard {
    DashboardSystemOptions(
        appName = "checkout-api",
        metricsUrl = "http://127.0.0.1:8080/actuator/prometheus"
    )
}
```

Stove scrapes once, just before it stops the app. It waits up to five seconds and accepts up to 512 KiB. Open **Drill Down → This run → Application Metrics** to find a metric, filter its series by label, inspect histogram buckets, or download the scrape. If the scrape fails, the same view shows why and your test results stay the same.

Counters and histogram buckets can include traffic from before the run. Stove saves the scrape with the run, including label values, so use an endpoint you’re comfortable sharing with dashboard readers.

## Data model

```
database
└── apps (one per appName)
    └── runs (one per test suite execution)
        └── tests (one per test case)
            ├── entries  (HTTP, DB, Kafka, ...)
            ├── spans    (OTel tree)
            └── snapshots (system state at failure)
```

Admins can choose **Browse by** on `/admin` and select a recorded metadata field such as `gitlab.team`. The dashboard then shows a **Team** selector above **Application**; other fields use their own label, such as **Environment** or **Region**. The full metadata key is available in the label's tooltip.

Choosing a value narrows the application list and its runs, tests, and evidence. An application appears if any retained run matches, and its summary reflects its latest matching run. The choice is remembered in that browser while switching applications and reloading. **All values** clears it. Existing run metadata filters further narrow the selected scope. Changing the admin field clears the previous scope, when the dashboard next reads the catalog. The admin setting persists across restarts on both SQLite and PostgreSQL.

**Load more tests** appends the next page and keeps your selection. Scheduled refreshes and **Refresh now** re-read only the last loaded page of tests. Earlier rows keep their last known status; an open running test still updates. Changing the run, search or outcome filter starts the list from the first page.

While a run is active, the header interval also refreshes its status and the live evidence in view. In **Drill Down**, this includes the open profile or memory panel. Switch to **Run history** and the same interval refreshes a comparison across up to ten matching runs. Leaving history stops those requests. Snapshot lists contain full state bodies: open State or Flow, use **Refresh now**, or leave the view open for the final read when the run ends.

**Off** stops scheduled reads. Opening a view still loads it, and **Refresh now** works even after the run ends. Polling pauses in a hidden browser tab. With a completed run selected, each tick checks only server health, even when the badge is closed. While a run is active, the health check joins scheduled refreshes only while the badge is open. It also runs on page load, when opened, and on **Refresh now**. The application and run pickers fetch the catalog when opened, so a newer run does not interrupt your selection.

The sidebar can switch between retained runs and filter them by any number of metadata key/value pairs. Keys and values are selectable from those present in the application's retained runs, so users do not have to type CI identifiers manually. Every pair uses exact string matching and all supplied pairs must match.

By default, Stove keeps the newest **3 passed runs and 5 failed runs per application**, counted independently. A green run cannot evict a failure. Set `--retention-passed-runs-per-app` / `STOVE_RETENTION_PASSED_RUNS_PER_APP` and `--retention-failed-runs-per-app` / `STOVE_RETENTION_FAILED_RUNS_PER_APP` to change the defaults. A limit of `0` keeps unlimited history for that outcome. Active runs are excluded. Runs are ordered by start time, end time, and the backend's stable tie-breaker. Ingestion protects a just-completed run until its ingestion transaction commits; a later retention pass removes it if it is outside its quota.

Metadata overrides use the same exact matching as dashboard filters: **OR within a key, AND across keys**. Rules are ordered; the first matching rule wins. Each rule gets its own quota per application and outcome, separate from unmatched runs. Values listed together in a rule share that quota. An omitted outcome limit inherits the default; `0` means unlimited. An omitted `app_name` matches across applications, each with a separate quota. For example, keep 12 failures for checkout or payments on the main branch:

```toml
retention_passed_runs_per_app = 3
retention_failed_runs_per_app = 5

[[retention_rules]]
app_name = "checkout-api"
failed_runs_per_app = 12
[retention_rules.metadata]
team = ["checkout", "payments"]
branch = ["main"]
```

JSON configuration uses the same fields. CLI and environment variables accept `retention_rules` as a JSON array:

```bash
stove --retention-rules '[{"metadata":{"team":["checkout"]},"failed_runs_per_app":12}]'
# Or:
export STOVE_RETENTION_RULES='[{"metadata":{"team":["checkout"]},"failed_runs_per_app":12}]'
```

CLI values take precedence over environment variables, then the configuration file. These values initialize a database's policy. Admin changes persist in both SQLite and PostgreSQL and take precedence on later starts; PostgreSQL replicas share the stored policy. Existing PostgreSQL single-limit settings are migrated to equal pass/fail limits. The old single-limit CLI, environment, config, and API fields have been removed.

Use **Admin → Retention** to edit both defaults, add metadata rules, reorder them, or remove them. Select recorded metadata values or enter future values. Applying a policy replaces the entire policy and immediately prunes excess completed runs and their evidence. Rules require at least one metadata key with a non-empty value list and at least one outcome override; at most 100 rules are allowed.

## Storage backends

SQLite remains the zero-configuration default and stores data at `~/.stove-dashboard.db`. For a server shared by CI jobs, teams, and agents, configure PostgreSQL with either form:

```bash
stove --database-url 'postgresql://stove:secret@db.example/stove'
STOVE_DATABASE_URL='postgresql://stove:secret@db.example/stove' stove
stove --database-url-file /run/secrets/stove/database-url
```

PostgreSQL connections use TLS by default. Add `?sslmode=disable` only for a trusted PostgreSQL endpoint that intentionally has no TLS. Stove applies versioned migrations at startup. [Refinery](https://github.com/rust-db/refinery) owns migration discovery and history (`refinery_schema_history`); backend-specific SQL lives in parallel `server/stove-server/src/storage/migrations/sqlite/` and `server/stove-server/src/storage/migrations/postgres/` directories. [Diesel](https://github.com/diesel-rs/diesel) owns normal reads and writes. Raw SQL is limited to backend-specific coordination and queries whose CTE, JSON attribution, aggregation, or SQLite `rowid` behavior is not usefully expressed by the ORM.

The [0.27 storage rewrite](../release-notes/0.27.x.md) did not import databases from versions that recorded migrations in `schema_migrations`. Those older installations need a new database or schema. Refinery-managed databases receive new migrations in place. Run metadata is stored as `JSONB` with a GIN `jsonb_path_ops` index, so dynamic exact-subset filters remain efficient without predeclaring keys.

`--db` and `--fresh-start` are SQLite-only; Stove rejects `--fresh-start` when PostgreSQL is selected. `--clear` operates on the selected backend.

## Fault tolerance

Dashboard is **opt-in** and **non-blocking**:

- Events queue locally; publishing (gRPC or HTTP) happens in the background.
- If the server is down or unreachable, the emitter auto-disables for the rest of the suite. Tests continue. No flakes.
- Tests never wait on the dashboard.

## Version reporting

Stove reports one exact version: the published coordinate that produced the artifact. It is the
release version for stable builds (`0.28.0`) and the snapshot coordinate for snapshot builds
(`1.0.0.566-SNAPSHOT`). The same value flows through every surface:

| Surface | Field | Meaning |
|---|---|---|
| Run and app payloads | `stove_version` | Published version of the client build that produced the run. |
| `GET /api/v1/meta`, `GET /api/v1/health` | `stove_server_version` | Published version of the running server build. |
| OpenAPI document | `info.version` | Published version of the running server build. |
| Dashboard header | `__STOVE_VERSION__` | Published version of the bundled SPA/server build. |
| MCP app/run/failure tools | `stove_version` | Published version of the run's client build. |

The dashboard compares the numeric parts of these versions. A snapshot coordinate such as
`1.0.0.566-SNAPSHOT` is valid, and a client and server from the same build produce no warning.
A genuinely older runtime (for example `0.27.6` against `0.28.0`) still shows the version-mismatch
banner with dependency-alignment guidance. Runs created before this reporting existed keep their
stored `stove_version`; if it is absent, the UI says "not reported" instead of inventing a value.

## REST API

The server exposes REST endpoints for integration:

| Endpoint | Use |
|---|---|
| `GET /api/v1/meta` | discovery; version, capabilities, MCP availability |
| `GET /api/v1/top-filter` | configured browsing field, recorded keys, values, and matching application summaries |
| `GET /api/v1/apps` | list registered apps |
| `POST /api/v1/events` | ingest a protobuf-encoded `DashboardEvent`; responds with a protobuf `EventAck` |
| `POST /api/v1/events/batch` | ingest ordered, length-delimited events; responds with the last `EventAck` |
| `GET /api/v1/runs` | list runs in cursor-paginated pages, with optional app, status, and metadata filters |
| `GET /api/v1/runs/metadata` | list metadata values and counts across matching runs |
| `GET /api/v1/runs/{run}/environment` | registered components and lifecycle phases; `null` for runs without inventory |
| `GET /api/v1/runs/{run}/tests` | tests in a run |
| `GET /api/v1/runs/{run}/mock-interactions` | mock exchanges for a run; append `/ambient` for unattributed exchanges |
| `GET /api/v1/runs/{run}/mock-warnings` | mock diagnostics for a run; append `/ambient` for unattributed diagnostics |
| `GET /api/v1/runs/{run}/tests/{test}/mock-interactions` | mock exchanges attributed to a test |
| `GET /api/v1/runs/{run}/tests/{test}/mock-warnings` | mock diagnostics attributed to a test |
| `GET /api/v1/traces/{trace_id}` | span tree |

Useful for CI artifact extraction, custom analyzers, or building tooling on top.

The `metadata` query value is a URL-encoded JSON object. Values may be strings or arrays of strings: any value within one key matches, and every key must match:

```bash
curl --get 'http://localhost:4040/api/v1/runs' \
  --data-urlencode 'app=checkout-api' \
  --data-urlencode 'metadata={"team":"checkout","gitlab.pipeline_id":"12345"}'
```

The response is `{ "runs": [...], "next_cursor": "..." }`. Pages default to 50 runs; `limit` accepts 1–100. Pass `next_cursor` as `cursor` with the same app, status, and metadata filters to fetch older runs, until it is null. Cursors are opaque and are not a security boundary. Pages are ordered by start time and run ID, descending. They are not a snapshot: new runs before the cursor do not appear in later pages, and deleted runs disappear. The dashboard loads older runs on demand and obtains metadata choices across retained runs from `GET /api/v1/runs/metadata`.

Agents can apply the same dynamic filter through `stove_runs`:

```json
{
  "app_name": "checkout-api",
  "metadata": {
    "team": "checkout",
    "gitlab.pipeline_id": "12345"
  }
}
```

## Idle run cleanup

Running runs left behind by cancelled CI jobs or failed runners are permanently deleted after **3600 seconds (1 hour)** without newly committed ingestion. A background worker checks at startup and every 60 seconds, even without incoming requests. Deletion cascades to all tests, evidence, and ingestion receipts belonging to the run. Completed runs are unaffected; no additional status is introduced.

Set **Admin → Idle run cleanup → Idle timeout (seconds)** to change the timeout. Use `0` to disable automatic expiry. This setting is persisted in both SQLite and PostgreSQL; PostgreSQL replicas share it. A change applies on the next sweep. Reducing the timeout can permanently delete runs already idle beyond the new value.

For a new database, `--run-idle-timeout-seconds`, `STOVE_RUN_IDLE_TIMEOUT_SECONDS`, or file property `run_idle_timeout_seconds` seeds the value, using normal configuration precedence. The default is `3600` everywhere. Once stored, the Admin value takes precedence over startup configuration and survives restarts.

Activity uses the database receipt clock, independent of producer timestamps. Duplicate retries and rejected events do not extend the deadline. A healthy test with no new ingestion for an hour can also expire; increase the timeout for long, silent work. Existing runs are migrated using their latest ingestion receipt, or migration time when receipt history is absent.

New valid ingestion before the sweep refreshes the deadline. Once deleted, late test or completion events cannot revive the run. A dashboard displaying that run detects its removal the next time it requests the run.

PostgreSQL uses the built-in `pg_try_advisory_lock` on a dedicated session so only one pod sweeps a shared database at a time. Losing or closing that session releases the lock. Per-run transaction locks serialize expiry with ingestion, and the worker rechecks activity after taking the lock. No extension or separate coordination service is required.

## Administration

Select **Admin** in the dashboard header to open the dedicated `/admin` page, where you can inspect storage, browse the active database, run SQL, change runtime retention, preview and purge matching runs, or clear all data. SQL mutations and destructive administration operations require confirmation. A retention change prunes excess completed runs immediately. The complete policy is persisted with SQLite and shared and persisted with PostgreSQL.

Purge preview accepts an optional application and RFC 3339 `older_than` cutoff, then returns the exact run IDs and evidence counts. Purging uses those IDs. Both preview and purge exclude active runs unless `include_running` is explicitly `true`.

| Endpoint | Use |
|---|---|
| `GET /api/v1/admin/status` | backend, retention, idle timeout, run, and evidence counts |
| `GET /api/v1/admin/database/schema` | active backend, tables, columns, nullability, and primary keys |
| `POST /api/v1/admin/database/query` | run one SQL statement with `sql` and optional `max_rows` |
| `PUT /api/v1/admin/top-filter` | set the browsing field with `{"metadata_key": "gitlab.team"}`; use `null` to disable |
| `PUT /api/v1/admin/idle-timeout` | persist idle timeout with `{"run_idle_timeout_seconds": 3600}`; `0` disables expiry |
| `PUT /api/v1/admin/retention` | replace the policy with `{"passed_runs_per_app": 3, "failed_runs_per_app": 5, "rules": []}` |
| `POST /api/v1/admin/purge/preview` | preview with `app_name`, `older_than`, and `include_running` |
| `POST /api/v1/admin/purge` | delete exact `run_ids`; active runs still require `include_running` |
| `DELETE /api/v1/data` | clear every run and all evidence |

### Database explorer

The database explorer is implemented by Stove itself and runs inside the Rust process; it does not require a sidecar or separate admin service. The UI provides table and column discovery, editable SELECT/INSERT/UPDATE/DELETE templates, a result grid, and confirmation before running a statement it considers mutating. The same operations are available through REST:

```bash
curl http://localhost:4040/api/v1/admin/database/schema

curl -X POST http://localhost:4040/api/v1/admin/database/query \
  -H 'Content-Type: application/json' \
  -d '{"sql":"SELECT id, app_name FROM runs ORDER BY started_at DESC","max_rows":100}'
```

The query endpoint accepts one statement up to 64 KiB. `max_rows` defaults to 100 and is clamped to 1–500. PostgreSQL SELECT results use a server-side cursor and fetch only `max_rows + 1` records, so the `truncated` flag does not require materializing an unbounded result in Stove. PostgreSQL statements have a 10-second timeout. SQLite uses a dedicated peer connection and stops stepping through the result after the truncation check. Non-row statements return `affected_rows`; row values are returned as strings or `null`.

The explorer has direct write access to Stove's tables. Confirmation in the browser is a safety prompt, not an authorization boundary, and direct SQL changes can violate application invariants. Keep the endpoint on a trusted operator network and prefer the purpose-built retention, purge, and clear controls for routine operations.

!!! warning "Trusted networks only"
    The dashboard, REST API, database explorer, admin operations, gRPC ingestion, and MCP endpoint intentionally have no authentication or authorization. The servers listen on all interfaces so remote CI jobs and agents can connect. Deploy Stove only on an internal trusted network and control exposure outside Stove (for example with firewall rules or a private ingress).

## Server options reference

For agent-assisted configuration, install the [`stove-server` skill](../agent-setup.md).

| Flag | Default | Notes |
|---|---|---|
| `--config-file` | unset | TOML or JSON configuration path; also `STOVE_CONFIG_FILE` |
| `--log-format` | `json` | `json` or `text`; also `STOVE_LOG_FORMAT` or config-file `log_format`. Verbosity is controlled by `RUST_LOG` (default `info`) |
| `--public-url` | unset | browser URL for MCP citations, including an optional path prefix; also `STOVE_PUBLIC_URL` or config-file `public_url` |
| `--port` | 4040 | web UI, REST, and MCP; also `STOVE_PORT` |
| `--grpc-port` | 4041 | event ingestion from Stove tests; also `STOVE_GRPC_PORT` |
| `--db` | `~/.stove-dashboard.db` | persistence path; also `STOVE_DB` |
| `--database-url` | unset | PostgreSQL URL; replaces SQLite. Also configurable with `STOVE_DATABASE_URL` |
| `--database-url-file` | unset | file containing the PostgreSQL URL; also `STOVE_DATABASE_URL_FILE` |
| `--http-batch-size` | 256 | Events per HTTP batch (1–1024). Also `STOVE_HTTP_BATCH_SIZE` or file property `http_batch_size`. |
| `--grpc-batch-size` | 256 | Events per gRPC batch (1–1024). Also `STOVE_GRPC_BATCH_SIZE` or file property `grpc_batch_size`. |
| `--postgres-group-size` | 32 | Events per PostgreSQL transaction (1–1024). Also `STOVE_POSTGRES_GROUP_SIZE` or file property `postgres_group_size`. |
| `--http-event-limit-mib` | 64 | Max request size for `POST /api/v1/events`. Also `STOVE_HTTP_EVENT_LIMIT_MIB` or file property `http_event_limit_mib`. Set the same environment variable on the Stove test runner and align any gateway request limit. |
| `--run-idle-timeout-seconds` | 3600 (1 hour) | initial idle timeout; `0` disables expiry. Also `STOVE_RUN_IDLE_TIMEOUT_SECONDS` or file property `run_idle_timeout_seconds`; persisted Admin changes override this seed |
| `--retention-passed-runs-per-app` | 3 | passed runs kept per app; `0` is unlimited. Env: `STOVE_RETENTION_PASSED_RUNS_PER_APP` |
| `--retention-failed-runs-per-app` | 5 | failed runs kept per app; `0` is unlimited. Env: `STOVE_RETENTION_FAILED_RUNS_PER_APP` |
| `--retention-rules` | `[]` | ordered metadata rules as a JSON array. Env: `STOVE_RETENTION_RULES` |
| `--clear` | off | clear stored runs and exit |
| `--fresh-start` | off | back up and recreate the SQLite DB before serving; unsupported with PostgreSQL |

## Acceptance and load tests

From `server/stove-server`, run the public-boundary acceptance suite with a Docker-compatible daemon available:

```bash
cargo test --test acceptance
cargo test --test load -- --nocapture
```

The acceptance suite verifies the same ingestion, filtering, retention, administration, UI, and MCP behavior against SQLite and a disposable PostgreSQL instance created with `testcontainers` 0.28.0. The separate load test seeds 50,000 PostgreSQL runs, requires the planner to use the metadata GIN index, and mixes concurrent dashboard, REST, admin, and MCP reads under a configurable p95 latency budget. See `server/stove-server/acceptance-tests/README.md` for tuning variables and the manual browser workflow.

## Pairs well with

<div class="grid cards" markdown>

-   :material-chart-timeline-variant: **[Tracing](15-tracing.md)**. Span tree shows up in Trace view.

-   :material-robot-outline: **[MCP](21-mcp.md)**. Same database, agent-readable.

-   :material-text-box-search-outline: **[Reporting](13-reporting.md)**. Console reports plus dashboard history cover complementary debugging surfaces.

-   :material-chart-arc: **[When a test fails](../observability/when-it-fails.md)**. Dashboard is step 3 of the failure flow.

</div>

## Troubleshooting

| Symptom | Check |
|---|---|
| Dashboard empty | `stove` running? `dashboard { }` registered in `Stove().with`? `appName` set? |
| Events not arriving | Port mismatch. `DashboardIngestion.Grpc(port = ...)` must match `--grpc-port` |
| "gRPC disabled" warning | Expected if the server started after tests; restart in correct order |
| Cancelled CI run remains running | After 1 hour without newly committed ingestion, the next sweep deletes the run and its tests and evidence. Check Admin’s idle timeout and worker health if it remains running. |
| Disk filling up | Set passed/failed retention limits and metadata overrides in Admin |

## Continuous profiling

In **0.28.0**, Stove Server receives Pyroscope Java JFR and native Go pprof recordings and
provides **Drill Down** for CPU and memory investigation, with no separate
profiling backend. Enable collection in the Stove Gradle plugin and keep the
normal dashboard integration. The plugin profiles the test JVM; Go applications use `go/stove-profiler`
and dashboard-exposed run configuration.

See [Profiling and Drill Down](../observability/profiling.md) for the complete
setup, HTTPS configuration, language support, recording lifecycle, memory-leak
interpretation, MCP workflow, ingestion contract, and resource limits.

Test lists use the same bounded cursor model: `GET /api/v1/runs/{run_id}/tests`
returns `{tests, next_cursor, total, remaining, summary}` with a default page size
of 50 and a maximum of 100. Follow `next_cursor` with unchanged `outcome` and
`search` filters. Tests are ordered by `(started_at, id)` ascending. `outcome`
accepts `all`, `pass`, or `fail` (including errors); `search` matches test names,
spec names, and test-path segments before the page limit is applied.
`total` counts matching tests; `summary` counts all tests in the run regardless
of filters. The dashboard loads more tests on demand and resolves selected tests
by ID. Counts and pages reflect live data and are not a database snapshot.
