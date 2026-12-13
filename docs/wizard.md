---
hide:
  - navigation
  - toc
---

# Setup Wizard

Choose your runtime, test framework and systems. The wizard generates a starting point for your project.

- **Gradle dependencies**, the `test-e2e` source set and an `e2eTest` task
- **`StoveConfig.kt`** for Kotest or Cucumber, or **`BaseE2ETest.kt`** for JUnit Jupiter
- a **sample test** with operations for the selected systems

Reuse existing tasks and source sets if your build already defines them. For a complete HTTP example that starts its own application, follow [Getting Started](getting-started.md).

Choose **Cucumber / Gherkin** for feature files backed by suspend Kotlin steps.
The output includes a JUnit Platform suite, Cucumber properties, run-level Stove
hooks, and an `e2eTest` Gradle task. Lambda steps extend `StoveSteps({ ... })` and
call `http {}`, `postgresql {}`, and other selected systems directly.
See [Cucumber testing style](testing-styles/cucumber.md) for typed steps,
annotation-style alternatives, and scenario isolation.

The wizard runs entirely in your browser. Nothing is sent anywhere. Your selections are reflected in the URL, so you can share or bookmark a configuration.

!!! note "Review before pasting"
    Replace `<stove-version>` with the release you use. The unified Gradle plugin requires 0.29.0 or later. Before committing it, review package names, imports, your application runner, fixed ports, property names, and version alignment between the Stove BOM, `stove` plugin, Stove dependencies, and `stove-server`.

<div id="stove-wizard" markdown="0">
  <noscript>
    <div class="admonition warning">
      <p class="admonition-title">JavaScript required</p>
      <p>The setup wizard needs JavaScript to run. If you'd rather not enable it, follow <a href="../getting-started/">Getting Started</a> instead. It walks through the same setup manually.</p>
    </div>
  </noscript>
</div>

!!! tip "Prefer the manual route?"
    The wizard is a shortcut. The full reference lives under [Getting Started](getting-started.md), [Supported Frameworks](frameworks/index.md), and [Components](Components/index.md).
