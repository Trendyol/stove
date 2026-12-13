# Recipes

End-to-end scenarios that combine multiple systems. Start with the run command in each walkthrough, then adapt the linked test and setup to your application.

Recipes complement the [Setup Wizard](../wizard.md) (which composes systems) and the [Components reference](../Components/index.md) (which documents each system in isolation).

Every runnable example and recipe collects [heap diagnostics](../observability/heap-diagnostics.md) at startup and just before shutdown. The recipes use the Stove libraries from your checkout by default. Start a matching Stove Server, run a suite, then open **Drill Down → This run → Memory**. Choose **Run history → Memory** to see recurring growth across passing and failing runs. Agents can use `stove_heap_diagnostics` and `stove_heap_trends` for the same reports.

<div class="stove-tldr" markdown>
<span class="stove-tldr-title">Working source on GitHub</span>
Recipes walk through projects in the Stove repo's <a href="https://github.com/Trendyol/stove/tree/main/recipes" target="_blank"><code>recipes/</code></a> folder or incubating integrations in <a href="https://github.com/Trendyol/stove/tree/main/examples" target="_blank"><code>examples/</code></a>. Clone, open in your IDE, run the documented test task, then adapt the wiring to your application.
</div>

## Available recipes

<div class="grid cards" markdown>

-   :material-cart-check: **Order placement flow**

    HTTP order → fraud, inventory and payment checks → PostgreSQL → Kafka publication and consumption.

    [Walkthrough](order-flow.md) · [source ↗](https://github.com/Trendyol/stove/tree/main/recipes/jvm/kotlin-recipes/spring-showcase)

-   :material-test-tube: **Cucumber suspend steps (incubating)**

    Gherkin Scenario Outlines → Kotlin suspend steps → Stove HTTP validation and shared reporting.

    [Walkthrough](../testing-styles/cucumber.md) · [source ↗](https://github.com/Trendyol/stove/tree/main/examples/cucumber-example)

</div>

## Browse the source

Don't see your scenario? Jump straight to the working projects.

<div class="stove-catalog">

  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>JVM · Kotlin</strong><span class="stove-sys-card-badge">3 recipes</span></div>
    <p class="stove-sys-card-desc">Spring showcase (HTTP + Postgres + Kafka + WireMock + tracing), Ktor + Postgres, Ktor + Mongo.</p>
    <div class="stove-sys-card-actions">
      <a href="https://github.com/Trendyol/stove/tree/main/recipes/jvm/kotlin-recipes" target="_blank">recipes/jvm/kotlin-recipes ↗</a>
    </div>
  </div>

  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>JVM · Java</strong><span class="stove-sys-card-badge">3 recipes</span></div>
    <p class="stove-sys-card-desc">Spring Boot + Postgres, Micronaut + Postgres, and Quarkus basic. Kotlin tests run against a Java application.</p>
    <div class="stove-sys-card-actions">
      <a href="https://github.com/Trendyol/stove/tree/main/recipes/jvm/java-recipes" target="_blank">recipes/jvm/java-recipes ↗</a>
    </div>
  </div>

  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>JVM · Scala</strong><span class="stove-sys-card-badge">1 recipe</span></div>
    <p class="stove-sys-card-desc">Spring Boot basic. Scala AUT, Kotlin tests.</p>
    <div class="stove-sys-card-actions">
      <a href="https://github.com/Trendyol/stove/tree/main/recipes/jvm/scala-recipes" target="_blank">recipes/jvm/scala-recipes ↗</a>
    </div>
  </div>

  <div class="stove-sys-card">
    <div class="stove-sys-card-head"><strong>Polyglot · Go</strong><span class="stove-sys-card-badge">process + container</span></div>
    <p class="stove-sys-card-desc">Full Go showcase: HTTP + Postgres + Kafka (sarama / franz / segmentio) + OTel + dashboard + coverage. Single project, both modes via <code>go.aut.mode</code>.</p>
    <div class="stove-sys-card-actions">
      <a href="https://github.com/Trendyol/stove/tree/main/recipes/process/golang" target="_blank">recipes/process/golang ↗</a>
    </div>
  </div>

</div>

## Want a recipe for your flow?

If you have a scenario that's not covered, open an issue with a brief description (systems + the assertion you want to make). Recipes are derived from real test suites, so contributions are welcome.
