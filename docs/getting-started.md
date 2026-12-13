# Getting Started

Run a Ktor application in the test JVM, send `GET /hello`, and check the response. Stove starts and stops the application. This example needs no Docker, external service, or Stove Server.

**Already have an application?** Choose [Spring Boot](frameworks/spring-boot.md), [Ktor](frameworks/ktor.md), [Micronaut](frameworks/micronaut.md), [Quarkus](frameworks/quarkus.md), [a separate process](other-languages/index.md), [a container](Components/22-container.md), or [an existing deployment](Components/19-provided-application.md). The [setup wizard](wizard.md) generates a starting point for your stack.

## Prerequisites

Use a Kotlin/JVM project with a Gradle wrapper. The walkthrough uses JDK 25 and Gradle 9.9.3. Stove supports consumers on JDK 17+ subject to the requirements of your stack. Start in a directory with a `settings.gradle.kts` containing `rootProject.name = "greeting"`.

Pick **Kotest** or **JUnit Jupiter** and follow the same tab throughout. For Gherkin, follow the [runnable Cucumber example](testing-styles/cucumber.md#run-the-example).

## The five steps

### Add the minimum dependencies

Use this `build.gradle.kts` in the sample project. It creates a dedicated [test source set](best-practices.md#use-dedicated-source-set-for-e2e-tests) and the `e2eTest` task. In an existing project, reuse its test task, Kotlin version and aligned dependencies. The Stove BOM manages the Stove modules.

=== "Kotest"

    ```kotlin
    plugins { kotlin("jvm") version "2.5.0" }

    repositories { mavenCentral() }

    dependencies {
        implementation("io.ktor:ktor-server-cio:3.6.2")
        testImplementation(platform("com.trendyol:stove-bom:0.29.3"))

        testImplementation("com.trendyol:stove")
        testImplementation("com.trendyol:stove-http")
        testImplementation("com.trendyol:stove-ktor")
        testImplementation("com.trendyol:stove-extensions-kotest")
        testImplementation("io.kotest:kotest-runner-junit6:6.2.7")
        testImplementation("io.kotest:kotest-assertions-core:6.2.7")
        testRuntimeOnly("org.junit.platform:junit-platform-launcher:6.1.3")
    }

    val e2eSourceSet = sourceSets.create("test-e2e") {
        compileClasspath += sourceSets.main.get().output
        runtimeClasspath += sourceSets.main.get().output
    }
    configurations[e2eSourceSet.implementationConfigurationName]
        .extendsFrom(configurations.testImplementation.get())
    configurations[e2eSourceSet.runtimeOnlyConfigurationName]
        .extendsFrom(configurations.testRuntimeOnly.get())

    tasks.register<Test>("e2eTest") {
        testClassesDirs = e2eSourceSet.output.classesDirs
        classpath = e2eSourceSet.runtimeClasspath
        useJUnitPlatform { includeEngines("kotest") }
    }
    ```

=== "JUnit Jupiter"

    ```kotlin
    plugins { kotlin("jvm") version "2.5.0" }

    repositories { mavenCentral() }

    dependencies {
        implementation("io.ktor:ktor-server-cio:3.6.2")
        testImplementation(platform("com.trendyol:stove-bom:0.29.3"))

        testImplementation("com.trendyol:stove")
        testImplementation("com.trendyol:stove-http")
        testImplementation("com.trendyol:stove-ktor")
        testImplementation("com.trendyol:stove-extensions-junit")
        testImplementation("org.junit.jupiter:junit-jupiter-api:6.1.3")
        testImplementation("io.kotest:kotest-assertions-core:6.2.7")
        testRuntimeOnly("org.junit.jupiter:junit-jupiter-engine:6.1.3")
        testRuntimeOnly("org.junit.platform:junit-platform-launcher:6.1.3")
    }

    val e2eSourceSet = sourceSets.create("test-e2e") {
        compileClasspath += sourceSets.main.get().output
        runtimeClasspath += sourceSets.main.get().output
    }
    configurations[e2eSourceSet.implementationConfigurationName]
        .extendsFrom(configurations.testImplementation.get())
    configurations[e2eSourceSet.runtimeOnlyConfigurationName]
        .extendsFrom(configurations.testRuntimeOnly.get())

    tasks.register<Test>("e2eTest") {
        testClassesDirs = e2eSourceSet.output.classesDirs
        classpath = e2eSourceSet.runtimeClasspath
        useJUnitPlatform { includeEngines("junit-jupiter") }
    }
    ```

### Expose a reusable entrypoint

Create [`src/main/kotlin/example/Greeting.kt`](https://github.com/Trendyol/stove/blob/main/scripts/tests/Greeting.kt). Stove passes the configured port to the runner. Starting Ktor with `wait = false` lets the test proceed while the server listens.

```kotlin
--8<-- "scripts/tests/Greeting.kt"
```

<a id="step-3-create-test-configuration"></a>
<a id="configure-stove-once-per-suite"></a>
### Configure startup and teardown

Register systems before the application runner. Here the only system is the HTTP client. The reporting extension records test activity. The lifecycle callbacks own startup and teardown.

=== "Kotest"

    Kotest starts Stove once per project. For discovery, create `src/test-e2e/resources/kotest.properties`.

    ```properties
    kotest.framework.config.fqn=example.e2e.setup.StoveConfig
    ```

    Create `src/test-e2e/kotlin/example/e2e/setup/StoveConfig.kt`.

    ```kotlin
    package example.e2e.setup

    import com.trendyol.stove.extensions.kotest.StoveKotestExtension
    import com.trendyol.stove.http.HttpClientSystemOptions
    import com.trendyol.stove.http.httpClient
    import com.trendyol.stove.ktor.ktor
    import com.trendyol.stove.system.Stove
    import io.kotest.core.config.AbstractProjectConfig
    import io.kotest.core.extensions.Extension

    class StoveConfig : AbstractProjectConfig() {
      override val extensions: List<Extension> = listOf(StoveKotestExtension())

      override suspend fun beforeProject() {
        Stove().with {
          httpClient {
            HttpClientSystemOptions(baseUrl = "http://localhost:8080")
          }

          ktor(
            runner = { params -> example.run(params, wait = false) },
            withParameters = listOf("server.port=8080")
          )
        }.run()
      }

      override suspend fun afterProject() = Stove.stop()
    }
    ```

=== "JUnit Jupiter"

    Jupiter runs these callbacks once per concrete subclass. Keep classes that share Stove sequential, or use your existing suite-wide lifecycle. Create `src/test-e2e/kotlin/example/e2e/setup/BaseE2ETest.kt`.

    ```kotlin
    package example.e2e.setup

    import com.trendyol.stove.extensions.junit.StoveJUnitExtension
    import com.trendyol.stove.http.HttpClientSystemOptions
    import com.trendyol.stove.http.httpClient
    import com.trendyol.stove.ktor.ktor
    import com.trendyol.stove.system.Stove
    import kotlinx.coroutines.runBlocking
    import org.junit.jupiter.api.AfterAll
    import org.junit.jupiter.api.BeforeAll
    import org.junit.jupiter.api.TestInstance
    import org.junit.jupiter.api.extension.ExtendWith

    @ExtendWith(StoveJUnitExtension::class)
    @TestInstance(TestInstance.Lifecycle.PER_CLASS)
    abstract class BaseE2ETest {
      @BeforeAll
      fun start(): Unit = runBlocking {
        Stove().with {
          httpClient {
            HttpClientSystemOptions(baseUrl = "http://localhost:8080")
          }

          ktor(
            runner = { params -> example.run(params, wait = false) },
            withParameters = listOf("server.port=8080")
          )
        }.run()
      }

      @AfterAll
      fun stop() = Stove.stop()
    }
    ```

### Write the first assertion

Create `src/test-e2e/kotlin/example/e2e/tests/SampleE2ETest.kt`.

=== "Kotest"

    ```kotlin
    package example.e2e.tests

    import com.trendyol.stove.http.http
    import com.trendyol.stove.system.stove
    import io.kotest.core.spec.style.FunSpec
    import io.kotest.matchers.shouldBe
    import io.kotest.matchers.string.shouldContain

    class SampleE2ETest : FunSpec({
      test("end-to-end flow works") {
        stove {
          http {
            get<String>("/hello") { body ->
              body shouldContain "hello"
            }
          }
        }
      }
    })
    ```

=== "JUnit Jupiter"

    ```kotlin
    package example.e2e.tests

    import com.trendyol.stove.http.http
    import com.trendyol.stove.system.stove
    import example.e2e.setup.BaseE2ETest
    import io.kotest.matchers.shouldBe
    import io.kotest.matchers.string.shouldContain
    import kotlinx.coroutines.runBlocking
    import org.junit.jupiter.api.Test

    class SampleE2ETest : BaseE2ETest() {
      @Test
      fun `end-to-end flow works`(): Unit = runBlocking {
        stove {
          http {
            get<String>("/hello") { body ->
              body shouldContain "hello"
            }
          }
        }
      }
    }
    ```

Run the test with port 8080 free.

```bash
./gradlew e2eTest
```

Expect one passing test in `build/reports/tests/e2eTest/index.html`. If Gradle finds no tests, check the [test engine and discovery settings](testing-styles/index.md) and the resource paths above.

### Add the systems your app actually uses

Use `configureExposedConfiguration` for runtime values such as a container port or a mock URL. Use `withParameters` for static settings like `server.port=8080`. An [already running application](Components/19-provided-application.md) needs its configuration supplied externally.

Add only the modules your test needs. Choose one Kafka integration per classpath.

| Module | Use for |
|---|---|
| `stove-kafka`, `stove-spring-kafka` | event flows |
| `stove-postgres`, `stove-mysql`, `stove-mssql`, `stove-mongodb`, `stove-couchbase`, `stove-cassandra`, `stove-redis`, `stove-elasticsearch` | persistence |
| `stove-wiremock`, `stove-grpc-mock` | external surface mocks |
| `stove-grpc` | gRPC client |
| `stove-tracing`, `stove-dashboard` | observability |

Docker is required for Testcontainers. To reuse existing infrastructure, see [provided instances](Components/11-provided-instances.md). The [Spring order walkthrough](recipes/order-flow.md) shows the runner, dependency wiring, and assertions together.

## Optional Gradle plugin

The unified Gradle plugin is available from 0.29.0. Applying it alone attaches no agents and generates no code. Choose any combination in one Gradle `stove { ... }` block:

| Block | What it affects |
|---|---|
| [`tracing {}`](Components/15-tracing.md) | Attaches the OpenTelemetry agent to selected Gradle test JVMs. |
| [`profiling {}`](observability/profiling.md) | Attaches the Pyroscope agent independently. Trace correlation requires tracing and profiling together. |
| [`wiremock { api(...) { ... } }`](Components/04-wiremock.md#typed-mocks-from-openapi) | Generates Kotlin mocks for a source set; no agent is required. |

`serviceName` and `testTaskNames` are shared agent settings. An empty task list selects all Gradle `Test` tasks. For conditional builds, set `enabled` inside the tracing or profiling block. WireMock selects a Kotlin source set separately. If upgrading an existing build, follow the [migration notes](release-notes/0.29.0.md#one-stove-gradle-plugin).

!!! tip "Enable tracing with the Gradle plugin"
    `stove-tracing` is wired by the **`com.trendyol.stove`** Gradle plugin. For in-process JVM applications launched by Stove, it attaches the OpenTelemetry Java agent to your test JVM, starts an OTLP gRPC receiver, and exposes the endpoint to your AUT without application-code changes.

    ```kotlin
    plugins { id("com.trendyol.stove") version "0.29.3" }

    stove {
        tracing {}
        serviceName.set("my-service")
        testTaskNames.set(listOf("e2eTest"))
    }
    ```

    Failures then come with a full call chain inside your app. See [Tracing](Components/15-tracing.md) and [When a test fails](observability/when-it-fails.md).

## Do this, not that

<div class="stove-pair" markdown="0">
  <div class="stove-do">
Generate unique IDs per test run.

```kotlin
val userId = "user-${UUID.randomUUID()}"
```

No collisions, parallel-safe, and compatible with shared infrastructure.
  </div>
  <div class="stove-dont">
Hard-code identifiers.

```kotlin
val userId = "user-1"  // collides on re-run
```

  </div>
</div>

<div class="stove-pair" markdown="0">
  <div class="stove-do">
Use Stove's time-bounded assertions instead of sleeping.

```kotlin
shouldBePublished<E> {
  actual.userId == userId
}
```

  </div>
  <div class="stove-dont">
Block the thread.

```kotlin
Thread.sleep(5_000)  // flaky, slow
kafka { shouldBePublished<E>(...) }
```

  </div>
</div>

<div class="stove-pair" markdown="0">
  <div class="stove-do">
Reuse Stove across tests. Kotest can own it at project level, while the Jupiter example starts it per class.

```kotlin
override suspend fun beforeProject() = Stove().with { ... }.run()
```

  </div>
  <div class="stove-dont">
Start Stove per test.

```kotlin
@BeforeEach fun setup() = Stove().with { ... }.run()  // very slow
```

  </div>
</div>

## Local-loop optimizations

**Keep containers running between local runs** during development:

```kotlin hl_lines="2"
Stove {
    keepDependenciesRunning()
}.with { /* ... */ }.run()
```

**Custom registry** (firewalls, private mirrors):

```kotlin
DEFAULT_REGISTRY = "your.registry.com"  // global

kafka {                                  // per component
    KafkaSystemOptions(
        container = KafkaContainerOptions(registry = "your.registry.com")
    )
}
```

## Troubleshooting at a glance

| Symptom | Fix |
|---|---|
| Docker not found | Start Docker Desktop / colima |
| Port conflicts | Use port `0` for mocks; let Stove pick |
| Slow startup | `keepDependenciesRunning()` during local development |
| Serialization errors | Align `StoveSerde` with your app's mapper |
| Tests collide | Generate unique IDs per test |
| Kafka assertion times out | Check [Kafka observation and matching](Components/02-kafka.md#prove-the-application-consumed-a-message) |

Deeper [troubleshooting guide](troubleshooting.md) and [best practices](best-practices.md).

## Where to go next

<div class="grid cards" markdown>

-   :material-magic-staff: **Wizard for your stack** · [Open wizard](wizard.md)

-   :material-book-multiple: **Real flows** · [Recipes](recipes/index.md)

-   :material-cog-outline: **Per-framework setup** · [Frameworks](frameworks/index.md)

-   :material-database: **System reference** · [Components](Components/index.md)

-   :material-chart-timeline: **When a test fails** · [Observability story](observability/when-it-fails.md)

-   :material-github: **Working examples** · [GitHub](https://github.com/Trendyol/stove/tree/main/examples)

</div>
