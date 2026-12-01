import org.jetbrains.kotlin.gradle.dsl.KotlinJvmProjectExtension

plugins {
  alias(libs.plugins.protobuf)
}

protobuf {
  protoc {
    artifact = libs.protoc.get().toString()
  }
  generateProtoTasks {
    all().configureEach {
      builtins.named("java") { option("lite") }
    }
  }
}

val generatedDashboardSourcesDir = layout.buildDirectory.dir("generated/source/stoveVersion/kotlin")

// The root project resolves the published coordinate in CI.version: the release
// version, or `<snapshot>.<build>-SNAPSHOT` for snapshot builds. Report that
// exact version so a run and the matching server compare as the same build.
val stoveVersionValue = rootProject.version.toString()

val generateDashboardVersionSource = tasks.register<GenerateDashboardVersionSourceTask>("generateDashboardVersionSource") {
  description = "Generates a source file containing the exact published Stove version."
  stoveVersion.set(stoveVersionValue)
  outputDir.set(generatedDashboardSourcesDir)
}

extensions.configure<KotlinJvmProjectExtension> {
  sourceSets.getByName("main").kotlin.srcDir(generatedDashboardSourcesDir)
}

tasks.named("compileKotlin") {
  dependsOn(generateDashboardVersionSource)
}

tasks.named("sourcesJar") {
  dependsOn(generateDashboardVersionSource)
}

dependencies {
  compileOnly(libs.pyroscope.agent)
  testImplementation(libs.pyroscope.agent)
  api(projects.lib.stove)
  api(projects.lib.stoveDashboardApi)
  implementation(libs.io.grpc.netty)
  implementation(libs.kotlinx.core)
  implementation(libs.ktor.client.core)
  implementation(libs.ktor.client.cio)
  implementation(libs.visualvm.heap)

  testImplementation(projects.lib.stoveTracing)
}

tasks.named<Test>("test") {
  // HTTP ingestion tests exercise the 64 MiB boundary.
  environment("STOVE_HTTP_EVENT_LIMIT_MIB", "64")
}

val heapBenchmark by sourceSets.creating
kotlin.target.compilations.getByName(heapBenchmark.name).associateWith(kotlin.target.compilations.getByName("main"))
kover.currentProject.sources.excludedSourceSets.add(heapBenchmark.name)

dependencies {
  add(heapBenchmark.implementationConfigurationName, libs.spring.boot.three.webflux)
  add(heapBenchmark.implementationConfigurationName, libs.spring.boot.three.actuator)
}

tasks.register<JavaExec>("benchmarkHeapDiagnostics") {
  group = "verification"
  description = "Measures Stove.stop() with fresh, near-limit Spring Actuator heap dumps."
  classpath = heapBenchmark.runtimeClasspath
  mainClass.set("com.trendyol.stove.dashboard.HeapEndpointBenchmarkKt")
  args(layout.buildDirectory.file("reports/heap-benchmark/timings.csv").get().asFile.absolutePath)
  javaLauncher.set(javaToolchains.launcherFor { languageVersion.set(JavaLanguageVersion.of(25)) })
  maxHeapSize = "1536m"
  systemProperty("java.io.tmpdir", temporaryDir.absolutePath)
}
