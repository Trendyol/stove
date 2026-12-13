# Recipe: Order Placement Flow

The [Spring showcase test](https://github.com/Trendyol/stove/blob/main/recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/tests/TheShowcase.kt) places an order through `POST /api/orders`. It checks the HTTP response, the PostgreSQL row and the Kafka events, then verifies that the consumer updates the user's statistics. The excerpts below come directly from that test and its setup.

## Run the example

From the root of a Stove checkout with JDK 25 and Docker running, execute the showcase test.

```bash
cd recipes/jvm
./gradlew :kotlin-recipes:spring-showcase:e2eTest --tests '*TheShowcase'
```

Start [Stove Server](../Components/18-dashboard.md) first if you want the dashboard, trace history and [heap diagnostics](../observability/heap-diagnostics.md). The test uses a new user ID each time.

## Systems used

| Operation | How the test handles it |
|---|---|
| Check fraud | [gRPC Mock](../Components/14-grpc-mock.md) returns a low risk score. |
| Check inventory and charge the payment | [WireMock](../Components/04-wiremock.md) answers `GET /inventory/{productId}` and `POST /payments/charge`. |
| Submit the order | The [HTTP client](../Components/05-http.md) expects 201 and a confirmed order. |
| Verify storage | [PostgreSQL](../Components/06-postgresql.md) returns one order for this user. |
| Verify messaging | [Kafka](../Components/02-kafka.md) observes `OrderCreatedEvent` and `PaymentProcessedEvent`. |

## What success looks like

```mermaid
sequenceDiagram
    participant Test
    participant App
    participant Fraud as gRPC mock
    participant WM as WireMock
    participant PG as PostgreSQL
    participant K as Kafka
    Test->>App: POST /api/orders
    App->>Fraud: CheckFraud
    Fraud-->>App: Low risk
    App->>WM: GET /inventory/{productId}
    WM-->>App: Available
    App->>WM: POST /payments/charge
    WM-->>App: Payment successful
    App->>PG: Save confirmed order
    App->>K: Publish order and payment events
    App-->>Test: 201 CONFIRMED
    Test->>PG: Check the order for this user
    Test->>Test: Check observed Kafka events
```

## Gradle dependencies

The [showcase build](https://github.com/Trendyol/stove/blob/main/recipes/jvm/kotlin-recipes/spring-showcase/build.gradle.kts) uses the checkout's `stoveLibs` catalog and shared test conventions. For an independent project, use the [published BOM and test task](../getting-started.md#add-the-minimum-dependencies).

```kotlin
--8<-- "recipes/jvm/kotlin-recipes/spring-showcase/build.gradle.kts:order-dependencies"
```

## `StoveConfig.kt`

[StoveConfig.kt](https://github.com/Trendyol/stove/blob/main/recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/setup/StoveConfig.kt) registers systems before the Spring runner. WireMock supplies the inventory and payment URLs. Both database clients point to the same PostgreSQL instance. The standalone Kafka integration passes its interceptor class to the application's producer and consumer.

```kotlin
--8<-- "recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/setup/StoveConfig.kt:order-systems"
```

## The test

[TheShowcase.kt](https://github.com/Trendyol/stove/blob/main/recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/tests/TheShowcase.kt) stubs fraud detection, inventory and payment before making this request inside `stove { }`. The response supplies the order ID for later checks.

```kotlin
--8<-- "recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/tests/TheShowcase.kt:order-request"
```

Query by the unique user ID so existing orders from other tests cannot satisfy the assertion.

```kotlin
--8<-- "recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/tests/TheShowcase.kt:order-row"
```

Check publication separately from [consumption](../Components/02-kafka.md#prove-the-application-consumed-a-message). The rest of the test checks the consumer and its effect on `user_order_statistics`.

```kotlin
--8<-- "recipes/jvm/kotlin-recipes/spring-showcase/src/test-e2e/kotlin/com/trendyol/stove/examples/kotlin/spring/e2e/tests/TheShowcase.kt:order-events"
```

## Variations

=== "Ktor"

    Adapt the exposed property names to your application and use a non-blocking runner.

    ```kotlin
    ktor(
        runner = { params -> com.yourcompany.orders.run(params, wait = false) },
        withParameters = listOf("server.port=8080")
    )
    ```

=== "Micronaut"

    ```kotlin
    micronaut(
        runner = { params -> com.yourcompany.orders.run(params) },
        withParameters = listOf("micronaut.server.port=8080")
    )
    ```

=== "Quarkus"

    ```kotlin
    quarkus(
        runner = { params -> com.yourcompany.orders.main(params) },
        withParameters = listOf("quarkus.http.port=8080")
    )
    ```

=== "Go (process mode)"

    Replace `stove-spring` with `stove-process` and point `heapDiagnostics` at the [Go application's pprof heap endpoint](../other-languages/go-process.md#dashboard-mcp). Configure Kafka via the [Go bridge](../other-languages/go.md), compile the Go binary before the test task, pass its path as `go.app.binary`, and map system configuration into env vars or CLI args:

    ```kotlin
    goApp(
        binaryPath = System.getProperty("go.app.binary")
            ?: error("go.app.binary system property not set"),
        target = ProcessTarget.Server(
            port = 8080,
            portEnvVar = "PORT",
            readiness = ReadinessStrategy.HttpGet(url = "http://localhost:8080/health")
        )
    )
    ```

## Common pitfalls

!!! warning "Kafka assertion times out"
    Check the topic, event predicate and [interceptor wiring](../Components/02-kafka.md#bridge-interceptor-required) before increasing timeouts.

!!! warning "WireMock stub never matches"
    Your app's external URL must point to WireMock. Use the `configureExposedConfiguration` lambda to inject `external-apis.inventory.url=${cfg.baseUrl}` and verify the app reads that property.

!!! warning "Database row not found"
    Confirm the table name matches your migrations. The showcase registers `OrderExampleInitialMigration` on its PostgreSQL options.

!!! tip "Diagnosing failures"
    With tracing and dashboard configured, a failure can show the call chain and timeline. See [When a test fails](../observability/when-it-fails.md).
