# Tracing Configuration

Tracing collects spans exported by the application and correlates them with the test. Add `stove-tracing` and the project's `stove-extensions-kotest` or `stove-extensions-junit` reporting integration. Instrumentation determines which operations are visible; enabling the receiver alone does not instrument an application.

## 1. Enable the receiver

Add inside the existing `Stove().with { ... }` lifecycle:

```kotlin
tracing { enableSpanReceiver() }
```

The receiver accepts OTLP **gRPC**. Its port is selected in order: explicit `enableSpanReceiver(port = ...)`, `STOVE_TRACING_PORT` environment variable, then `4317`.

| Endpoint | Purpose |
|---|---|
| OTLP receiver in the test JVM, default `4317` | Application spans |
| Stove server gRPC ingestion, default `4041` | Dashboard events |
| Stove server HTTP, default `4040` | UI, REST, MCP |
| Kafka observer in the test JVM, separate selected port | Kafka bridge events |

The dashboard ingestion port is not an OTLP endpoint.

## 2. Instrument the application

### JVM application running inside the test JVM

On 0.29.0 or later, apply `com.trendyol.stove` with the version declared in the project's plugin management or version catalog. Configure the actual test task names:

```kotlin
plugins { id("com.trendyol.stove") }

stove {
    tracing {}
    serviceName.set("my-service")
    testTaskNames.set(listOf("e2eTest"))
}
```

The plugin attaches the OpenTelemetry Java agent to those Gradle `Test` JVMs. It chooses an available port per task and sets `STOVE_TRACING_PORT` and the agent exporter endpoint together. Keep `enableSpanReceiver()` without a hardcoded port so the receiver reads the same value. Verify every custom test task is included and that concurrent forks do not share one receiver port.

On 0.28.0, apply `com.trendyol.stove.tracing` instead. It enables tracing by default. Set `serviceName` and `testTaskNames` in `stoveTracing { ... }` and keep the same runtime receiver. See the [plugin migration guide](https://trendyol.github.io/stove/release-notes/0.29.0/#one-stove-gradle-plugin) when upgrading.

### Process, container, or provided application

Instrument the AUT itself using its language SDK, Java agent, or existing telemetry setup. The Gradle plugin only instruments its test JVM. Configure the external app's exporter for OTLP gRPC and the receiver's reachable address; for standard OTel environment configuration on a host process:

```text
OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:<receiver-port>
OTEL_EXPORTER_OTLP_PROTOCOL=grpc
```

Use plaintext for Stove's local receiver. SDK APIs may take `host:port` instead of a URL (for example, Go's `otlptracegrpc.WithEndpoint`); follow the API actually used by the app. In a container or on another host, replace `localhost` with an address that reaches the test JVM. See [container.md](container.md#step-5-networking-strategies).

Configure W3C Trace Context propagation and preserve context across async work and messaging. Stove's HTTP client sends `traceparent`; the AUT must extract it to keep spans in the test trace. Use a short exporter batch delay, explicit flushing, or Go's `sdktrace.WithSyncer` in tests when export timing causes races. Flush/shut down the exporter gracefully.

## 3. JVM plugin options

With 0.29.0 or later, the Gradle plugin attaches the agent when the build declares `stove { tracing {} }`. The table uses paths relative to `stove`; tracing defaults apply inside the enabled block.

| Option | Default | Description |
|---|---|---|
| `serviceName` | `"stove-traced-app"` | Service name in traces |
| `tracing.enabled` | `false` without the block; `true` inside it | Toggle Java agent wiring |
| `testTaskNames` | `[]` | Task names; empty applies to all `Test` tasks |
| `tracing.otelAgentVersion` | `"2.24.0"` | OTel Java agent version |
| `tracing.disabledInstrumentations` | `[]` | Instrumentations to disable, such as `jdbc` |
| `tracing.additionalInstrumentations` | `[]` | Extra instrumentations |
| `tracing.customAnnotations` | `[]` | Annotation classes to instrument |
| `tracing.protocol` | `"grpc"` | Only `grpc` is supported; other values are rejected |
| `tracing.captureHttpHeaders` | `true` | Capture HTTP headers in spans |
| `tracing.captureExperimentalTelemetry` | `true` | Enable experimental HTTP telemetry |
| `tracing.bspScheduleDelay` | `100` | Batch span processor delay, milliseconds |
| `tracing.bspMaxBatchSize` | `1` | Maximum spans per export batch; export is still asynchronous |

## 4. Wait for evidence and assert

Await the business operation and span export before checking absence of failures or span counts. `waitForSpans` returns the collected list even when its timeout expires, so assert the needed count or content afterward. Example for an instrumented order flow:

```kotlin
tracing {
    waitForSpans(expectedCount = 5, timeoutMs = 3000)
    spanCountShouldBeAtLeast(5)
    shouldContainSpan("OrderService.processOrder")
    shouldContainSpanMatching { it.operationName.contains("Repository") }
    shouldNotContainSpan("AdminService.delete")
    shouldNotHaveFailedSpans()
    shouldHaveSpanWithAttribute("http.request.method", "POST")
    shouldHaveSpanWithAttributeContaining("url.path", "/orders")

    executionTimeShouldBeLessThan(500.milliseconds)

    println(renderTree())
    println(renderSummary())
}
```

Choose span names and counts from the instrumentation actually installed; method-level spans require that instrumentation. Attribute names also vary: recent OTel uses `http.request.method`, `url.path`, or `url.full`, while older agents may emit `http.method` / `http.url`.

For a test that expects a failure, use `shouldHaveFailedSpan("PaymentGateway.charge")` instead of the no-failures assertion. Other helpers include `spanCountShouldBe`, `spanCountShouldBeAtMost`, `executionTimeShouldBeGreaterThan`, `getFailedSpans`, `getTotalDuration`, and `findSpanByName`.

`TracingOptions` declares `spanCollectionTimeout`, `spanFilter`, and `maxSpansPerTrace`, but current `TracingSystem` does not apply those values to its collector. Do not rely on them as effective wait, filtering, or retention controls without checking the resolved source. Use the explicit wait above for export timing.

## Diagnose missing spans

Check the receiver startup log and port first, then the AUT's exporter protocol/address, installed instrumentation, sampling, and propagation. A receiver bind failure is logged and tests can continue without spans. If spans arrive under another trace, inspect `getAllTraceVisualizations()` and trace headers rather than repeatedly increasing timeouts.

Source: `lib/stove-tracing/`, `plugins/stove-gradle-plugin/`.

## Continuous profiling

From 0.28.0, the Gradle plugin also supports opt-in Pyroscope Java
profiling. Follow [profiling.md](profiling.md) for the version-specific DSL, HTTPS, lifecycle,
IntelliJ execution, and Drill Down. The plugin profiles the test JVM only. Native Go profiling uses the separate
`go/stove-profiler` wrapper and dashboard environment mappings described in that guide.
Other native runtime formats remain unsupported.

When JVM profiling is enabled alongside tracing, `profiling.traceCorrelation` defaults to true and loads the bundled Pyroscope OTel extension. Stove owns profiler startup/shutdown; do not enable the extension’s automatic startup. See [JVM correlation](profiling.md) for local root span attribution, selector contracts, and async/sampling limits.
