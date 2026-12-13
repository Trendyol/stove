---
hide:
  - navigation
  - toc
---

<div class="stove-hero" markdown="0">
  <div class="stove-hero-text">
    <span class="stove-hero-kicker">End-to-end testing in Kotlin</span>
    <h1>Test your application and its dependencies together.</h1>
    <p>Start your application, connect its databases and brokers, mock external services and verify the whole flow in one test.</p>
    <p>Run JVM apps in the test process, launch an executable or container in any language, or test an existing deployment.</p>
    <div class="stove-hero-actions">
      <a class="stove-btn primary" href="getting-started/">Run your first test</a>
      <a class="stove-btn" href="#setup-wizard">Setup wizard</a>
      <a class="stove-btn" href="recipes/order-flow/">Full order test</a>
      <a class="stove-btn" href="https://github.com/Trendyol/stove">GitHub →</a>
    </div>
  </div>
  <div class="stove-term">
<span class="stove-term-body"><span class="c">// Spring showcase excerpt</span>
<span class="f">stove</span> {
  <span class="f">http</span> {
    <span class="f">postAndExpectBody</span>&lt;OrderResponse&gt;(
      uri = <span class="s">"/api/orders"</span>,
      body = CreateOrderRequest(
        userId, productId, amount
      ).some()
    ) { response -&gt;
      response.status <span class="k">shouldBe</span> <span class="n">201</span>
      response.body().status <span class="k">shouldBe</span> <span class="s">"CONFIRMED"</span>
    }
  }
  <span class="f">kafka</span> {
    <span class="f">shouldBePublished</span>&lt;OrderCreatedEvent&gt;(<span class="n">10</span>.seconds) {
      actual.userId == userId &amp;&amp;
        actual.productId == productId
    }
  }
}<span class="blink"></span></span></div>
</div>

## Find your task

| I want to… | Start here |
|---|---|
| Run an existing test | [Spring order flow](recipes/order-flow.md#run-the-example) or [Ktor with Cucumber](testing-styles/cucumber.md#run-the-example) |
| Add Stove to my project | [Getting Started](getting-started.md) · [Choose a test framework](testing-styles/index.md) |
| Test a deployed service | [Provided application](Components/19-provided-application.md) |
| Use a database I already run | [Provided instances](Components/11-provided-instances.md) |
| Prove my app consumed a message | [Kafka observation and assertions](Components/02-kafka.md#prove-the-application-consumed-a-message) |
| Stub an HTTP service and verify calls | [WireMock](Components/04-wiremock.md#reuse-a-request-for-stubbing-and-verification) |
| Access an application bean | [Bridge](Components/10-bridge.md#setup) |
| Investigate a failed test | [Read the failure report](observability/when-it-fails.md) |
| Let a coding agent inspect a run | [Install the skill](agent-setup.md) · [Connect MCP](Components/21-mcp.md#connect-an-agent) |

## What you actually get

<div class="stove-ribbon" markdown="0">
  <div class="stove-ribbon-item">
    <div class="icon">🧱</div>
    <strong>Real dependencies</strong>
    <p>Testcontainers by default, or provided instances when existing infrastructure should be reused.</p>
  </div>
  <div class="stove-ribbon-item">
    <div class="icon">🎛️</div>
    <strong>One DSL, many systems</strong>
    <p>The same <code>stove { }</code> shape works across Postgres, Kafka, gRPC, WireMock, Redis, MongoDB, Elasticsearch, and custom systems.</p>
  </div>
  <div class="stove-ribbon-item">
    <div class="icon">🌐</div>
    <strong>Application runners</strong>
    <p>Run Spring, Ktor, Micronaut or Quarkus in the JVM. Launch Go, Python, Rust or Node applications as processes or containers.</p>
  </div>
  <div class="stove-ribbon-item">
    <div class="icon">🛰️</div>
    <strong>Failures with context</strong>
    <p>Reporting is built in; tracing adds span trees, dashboard stores run evidence, and MCP exposes agent-readable evidence when enabled.</p>
  </div>
</div>

## See the run while it happens

When `dashboard { }` is registered and the `stove` server is running, registered systems stream local run evidence into a dashboard you can keep open while iterating. Timeline entries, system snapshots, Kafka observations, and exported spans stay attached to the test that produced them.

<iframe
  class="stove-dashboard-demo"
  src="https://trendyol.github.io/stove/dashboard-demo/"
  title="Interactive Stove dashboard demo"
  loading="lazy"
  allow="fullscreen"
></iframe>

<p><a class="stove-btn primary" href="https://trendyol.github.io/stove/dashboard-demo/">Explore the interactive demo</a> <a class="stove-btn" href="Components/18-dashboard/">Dashboard setup</a></p>

The demo runs in your browser with fictional test data. Switch applications and runs, inspect traces and mock calls, replay a test, or try the SQL workbench. Reset the demo whenever you want to start over.

## <a id="setup-wizard"></a>Setup wizard

Pick runtime, framework, systems, mocks, and observability. The wizard generates Gradle wiring, lifecycle callbacks and a sample test. Adapt the application entrypoint, properties and domain types before running it. Bookmark the URL to reuse your selections.

<div id="stove-wizard" markdown="0">
  <noscript>
    <div class="admonition warning">
      <p class="admonition-title">JavaScript required</p>
      <p>Wizard needs JavaScript. Follow <a href="getting-started/">Getting Started</a> for manual setup.</p>
    </div>
  </noscript>
</div>

## Why Stove exists

JVM frameworks solve application startup well, but e2e suites still need the same surrounding mechanics in every service: dependency lifecycle, dynamic ports, runtime configuration, application boot, cleanup, and diagnostics.

<div class="stove-compare" markdown="0">
  <div>
    <h4>Without Stove</h4>
    <ul>
      <li>Hand-rolled Testcontainers setup per service</li>
      <li>Mocks where they shouldn't be (the bug hides there)</li>
      <li>Framework-specific test harness rewritten each time</li>
      <li>Stack traces without the system timeline</li>
      <li>Separate test harnesses for polyglot services</li>
    </ul>
  </div>
  <div>
    <h4>With Stove</h4>
    <ul>
      <li>Declarative <code>Stove().with { ... }</code> wiring</li>
      <li>Real DB, real broker, and external services mocked only at the network boundary</li>
      <li>One DSL across Spring · Ktor · Micronaut · Quarkus</li>
      <li>Failures include timeline and snapshots; tracing, dashboard, and MCP add deeper evidence when enabled</li>
      <li>Go/Python/Rust apps drop in via process/container mode</li>
    </ul>
  </div>
</div>

<span data-rn="highlight" data-rn-color="#00968855" data-rn-duration="800">One testing model. Many stacks.</span>

## Architecture

![Stove architecture](./assets/stove_architecture.svg)

## Building from source

```shell
# requires JDK 25 and Docker
./gradlew build
```

Background and motivation: original [Medium article](https://medium.com/trendyol-tech/a-new-approach-to-the-api-end-to-end-testing-in-kotlin-f743fd1901f5).
