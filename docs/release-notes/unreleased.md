# Unreleased

## One Stove Gradle plugin

Replace the plugin ID `com.trendyol.stove.tracing` with `com.trendyol.stove` and the implementation artifact `com.trendyol:stove-tracing-gradle-plugin` with `com.trendyol:stove-gradle-plugin`. The new release does not publish aliases for the old names.

**Applying the new plugin alone no longer activates tracing.** Add `stove { tracing {} }` even if the old build never configured `stoveTracing`. Move `serviceName` and `testTaskNames` to `stove`, OTel options into `tracing`, and Pyroscope options into its sibling `profiling`. For profiling alone, use `stove { profiling {} }`. Runtime Stove registration is unchanged.

The new [WireMock contract DSL](../Components/04-wiremock.md#typed-mocks-from-openapi) generates Kotlin stubs and request matchers from Swagger 2.0 or OpenAPI 3.0/3.1 contracts supplied as a file, URL, or inline spec.

Gradle tracks the effective tracing and profiling settings and agent JARs as test inputs. Changing a service name or profiling interval reruns the affected test tasks. WireMock-only builds do not attach either agent, and agent-only builds do not resolve OpenAPI Generator.

## Heap diagnostics

Opt in with [`heapDiagnostics()`](../observability/heap-diagnostics.md) to compare the heap at startup and shutdown. Capture from the test JVM, an HPROF endpoint such as Spring Boot Actuator, or a Go pprof endpoint. Drill Down and Stove MCP show recurring growth across passing and failing runs. Set `retainedObjects = true` for JVM captures to analyze GC root paths locally.
