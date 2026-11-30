plugins {
  alias(libs.plugins.quarkus)
  id("com.trendyol.stove")
  id("org.jetbrains.kotlin.plugin.allopen") version libs.versions.kotlin
  java
}

allOpen {
  annotation("jakarta.ws.rs.Path")
  annotation("jakarta.enterprise.context.ApplicationScoped")
  annotation("jakarta.persistence.Entity")
  annotation("io.quarkus.test.junit.QuarkusTest")
}

kotlin {
  compilerOptions {
    jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_21
    javaParameters = true
  }
}

// Packaging and bean preservation are fixed in application.properties for this e2e fixture.
quarkus {
  quarkusBuildProperties.put("quarkus.profile", "e2e")
}

val augmentedJar = tasks.named<io.quarkus.gradle.tasks.QuarkusBuild>("quarkusBuild").map { it.runnerJar }

tasks.e2eTest {
  dependsOn("quarkusBuild")
  classpath = files(augmentedJar) +
    (sourceSets["test-e2e"].runtimeClasspath - sourceSets.main.get().output)
  systemProperty("quarkus.profile", "e2e")
  systemProperty("java.util.logging.manager", "org.jboss.logmanager.LogManager")
}

dependencies {
  implementation(enforcedPlatform(libs.quarkus)) {
    // The reporter must use a protobuf runtime at least as new as its generated messages.
    exclude(group = "com.google.protobuf")
  }
  implementation(libs.quarkus.rest)
  implementation(libs.quarkus.arc)
  implementation(libs.quarkus.kotlin)
  implementation(libs.logback.classic)
  implementation(libs.slf4j.api)
  implementation(libs.kotlinx.reactor)
  implementation(libs.kotlinx.core)
}

dependencies {
  testImplementation(stoveLibs.stove)
  testImplementation(stoveLibs.stoveDashboard)
  testImplementation(stoveLibs.stoveQuarkus)
  testImplementation(stoveLibs.stoveCouchbase)
  testImplementation(stoveLibs.stoveExtensionsKotest)
  testImplementation(stoveLibs.stoveHttp)
  testImplementation(stoveLibs.stoveTracing)
  testImplementation(stoveLibs.stoveWiremock)
  testImplementation(stoveLibs.stoveKafka)
}

stove {
  serviceName.set("quarkus-basic-recipe")
  testTaskNames.set(listOf("e2eTest"))
  tracing {
    otelAgentVersion.set(libs.opentelemetry.instrumentation.annotations.get().version!!)
  }
}
