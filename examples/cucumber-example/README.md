# Cucumber + Stove: reserve inventory

A Ktor inventory application tested through Gherkin features and Kotlin suspend
lambda steps with an implicit Stove validation receiver. It runs locally without Docker, with dashboard reporting, tracing, and profiling
enabled by default. Start `stove` in another terminal to view the collected evidence.

From the repository root:

```shell
./gradlew :examples:cucumber-example:test
```

This executes the four rows in `src/test/resources/features/inventory.feature`
in parallel, using up to four Cucumber workers. Steps within each row remain sequential.
Cucumber owns discovery, outlines, tags, hooks, and scenario-scoped injection.
The JUnit Platform suite selects the Cucumber engine; Kotest supplies assertions.
Gradle selects only the suite engine at the top level to avoid running features twice.
In an IDE, run the Gradle test task so the tracing and profiling agents are attached.

Glue-loading hints are disabled to avoid Cucumber 8.0.4's performance advisor
crashing on generated Kotlin inline-coroutine classes during slower scans.
The Gradle test task sets the hint threshold to zero so removing this workaround
is exercised even on fast machines. Discovery and parallel execution stay enabled.

To select scenarios by tag:

```shell
./gradlew :examples:cucumber-example:test -Pcucumber.tags='@reservation'
```

## See a failure

```shell
./gradlew :examples:cucumber-example:test -Pcucumber.tags='@failure-demo'
```

This command **intentionally fails**: the feature expects 999 units after reserving
3 of the available 10. Open `build/reports/cucumber.html` inside this example and
expand the failed scenario's `Stove diagnostics` attachment. It includes the HTTP
operations, expected/actual values, and the feature's location. The original
Cucumber failure is preserved. JSON is written to `build/reports/cucumber.json`.
The failure demo is excluded by default, including when running the IDE suite.

## Demonstrate a CPU hotspot and a memory leak

Start a Stove Server from the same checkout on its default ports. From the
repository root, run the same four scenarios three times:

```shell
for mode in baseline leak leak; do
  ./gradlew :examples:cucumber-example:test --rerun -PinventoryAudit="$mode" || break
done
```

All four scenarios should pass every time. In `baseline`, a successful reservation
only updates stock. In `leak`, [ReservationAudit](src/main/kotlin/stove/cucumber/example/audit/ReservationAudit.kt)
also fingerprints and archives 524,288 receipts per successful reservation.
The archive keeps them after the request finishes. The demo stops after two batches;
ordinary test runs do not create an archive or request a shutdown dump.

In <http://localhost:4040>, select **cucumber-inventory-audit** and open **Drill Down**.
Leave the dashboard's metadata filters clear so both modes are in the history.

1. In **This run → Profiles**, select **CPU time**. Set **Code scope** to
   **Application packages**, enter `stove.cucumber.example.audit`, and click
   **Apply scope**. Look for `ReservationAudit.fingerprint` in the flame graph
   and hotspot table. In one local recording it accounted for 41% of sampled
   CPU; the percentage will vary.
2. Switch to **Memory**. The class table shows 1,048,576 additional
   `ReservationAudit$Receipt` instances. Choose **View shutdown dominators**. The backing
   `java.util.ArrayList` shows **Held by** `ReservationAudit.archive`; expand it
   to follow the reference path. The local capture attributed 32 MiB to the receipts
   themselves and 36 MiB to the audit object including its arrays. These sizes overlap.
3. In **Run history → Memory**, select `stove.cucumber.example.audit.ReservationAudit`
   as the **Dominator class**. Compare all three runs: the baseline had no reported
   audit dominator; both faulty runs did. Set the **Baseline run** to the second
   run and the **Target run** to the third to see recurring receipt growth in
   both. Under **Run history → Profiles**, the CPU series shows whether
   `fingerprint` was also hot in those runs.

## Dashboard, tracing, and profiling

Start `stove` in another terminal, then run the tests:

```shell
./gradlew :examples:cucumber-example:test --rerun
```

Open <http://localhost:4040> and select `cucumber-example`. The example sends events
over gRPC to `localhost:4041`. Each outline row has its own scenario and HTTP timeline.
Select an HTTP event to inspect its result, error, and metadata.

After the suite stops, open **Drill Down → This run → Memory** to compare the JVM heap before and after the scenarios. Parallel scenarios share one application, so the comparison covers the whole suite.

The Gradle test task attaches the OpenTelemetry and Pyroscope agents and enables:

- **Trace:** HTTP client spans and Ktor server spans for PUT, POST, and GET,
  correlated with each scenario, including request/response metadata.
- **Drill Down:** CPU, allocation, live allocation, and lock/contention profiles
  for the test JVM. Profiles include the in-process application and test harness.
- **Span-to-profile correlation:** server spans carry `pyroscope.profile.id` so
  the dashboard can filter samples associated with that span.

A shared `@After` hook waits up to 15 seconds for the three requests' six spans before scenario
cleanup and asserts the server routes for successful scenarios. Failed scenarios
still wait for export, preserving their original failure. This matters for this
small application: scenario execution can finish before asynchronous export, especially on busy CI workers.
An export timeout reports the collected span names and IDs; the six-span requirement remains unchanged.
Expected HTTP 400/409 responses may appear as error **client spans** even though
the scenario passes, because the feature explicitly expects those responses.

Profiles are sampled: short requests may have no matching CPU samples, and live
allocation or contention data depends on GC and workload. Use the whole-run view
in Drill Down to explore the available samples.

To see passing scenarios alongside an intentional failure:

```shell
./gradlew :examples:cucumber-example:test -Pcucumber.tags='@reservation or @failure-demo'
```

The dashboard shows four passed scenarios and one failed scenario, with the failed
GET reporting `expected:<999> but was:<7>`. This command intentionally fails.
Observability is enabled on every run. Use the Gradle task from the terminal or
IDE: a native IDE suite run without the agents will fail the tracing checks.

## How it fits together

- `InventoryApplication.kt`: the real HTTP API, with atomic stock reservations.
- `InventoryEnvironment.kt`: one Stove start/stop pair per Cucumber run.
- `InventoryScenario`: one fresh state object and unique SKU per scenario/outline row.
- `InventorySteps.kt`: thin bindings from Gherkin to the existing Stove HTTP DSL.
- `InventorySteps` extends `StoveSteps` and registers `Given`/`When`/`Then`/`And`
  suspend steps in its constructor lambda. Each body calls `http { ... }` directly. Cucumber's
  Java8 backend discovers the glue; Stove executes each body inside the scenario
  session, carrying Stove, reporting, and tracing across suspensions. Reuse operations
  as `suspend fun ValidationDsl...` helpers. Lifecycle hooks keep native Cucumber imports.
- `junit-platform.properties`: glue, reporting, parallel worker limits, and default tags.

The example uses the local `stove-extensions-cucumber` project. Reporting lifecycle
code is shared with Stove's Kotest and Jupiter adapters through
`stove-extensions-common`. Feature files define the cases, and step implementations
are shared across scenarios.

## Scenario isolation and diagnostics

There is one report/trace session per scenario, including all its hooks, isolated
across concurrent scenarios. Set `cucumber.execution.parallel.enabled=false` in
`junit-platform.properties` if you need sequential execution. The application is
shared: each scenario uses a unique SKU, and system cleanup runs at suite shutdown.

Stove's diagnostic hook runs at `Int.MIN_VALUE`, after ordinary `@After` hooks.
A hook failure after attachment is printed to stderr before the session closes.

See the [Cucumber guide](../../docs/testing-styles/cucumber.md) for dependencies,
lambda steps, the annotated alternative, shared helpers, and troubleshooting.
The [side-by-side comparison](../../docs/testing-styles/cucumber.md#the-same-scenario-lambdas-and-annotations)
shows the same feature implemented both ways and explains how lambda steps embed the Stove DSL.
