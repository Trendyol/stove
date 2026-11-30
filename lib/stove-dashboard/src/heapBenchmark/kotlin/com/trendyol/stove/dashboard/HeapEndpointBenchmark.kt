package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent
import com.trendyol.stove.events.ComponentRole
import com.trendyol.stove.events.PhaseName
import com.trendyol.stove.events.PhaseStatus
import com.trendyol.stove.system.PortFinder
import com.trendyol.stove.system.Stove
import com.trendyol.stove.system.abstractions.ApplicationUnderTest
import org.springframework.boot.Banner
import org.springframework.boot.SpringBootConfiguration
import org.springframework.boot.autoconfigure.EnableAutoConfiguration
import org.springframework.boot.builder.SpringApplicationBuilder
import org.springframework.context.ConfigurableApplicationContext
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardOpenOption.APPEND
import kotlin.time.measureTime

private const val MIB = 1024 * 1024
private val tmp = Path.of(System.getProperty("java.io.tmpdir"))
private enum class Shape { ARRAYS, GRAPH, LINKED_CACHE }
private enum class Mode { OFF, COMPARE, RETAIN }

internal suspend fun main(args: Array<String>) {
  val csv = Path.of(args.single())
  Files.createDirectories(tmp)
  checkNoCapturesLeft()
  Files.createDirectories(csv.parent)
  Files.writeString(
    csv,
    "round,shape,mode,baseline_bytes,shutdown_bytes,stop_ms,app_stop_ms,baseline_ms,capture_ms," +
      "instances,report_bytes,retention,retention_ms,retained_count\n"
  )
  println("Heap benchmark: ${System.getProperty("java.vendor")} ${Runtime.version()}; timings in $csv")
  for (shape in Shape.entries) {
    val paddingMiB = calibrate(shape)
    for (round in 0..3) {
      for (index in Mode.entries.indices) {
        val mode = Mode.entries[(index + round) % Mode.entries.size]
        val sample = runCase(shape, mode, paddingMiB)
        val row = "$round,$shape,$mode,${sample.csv()}"
        println(row)
        Files.writeString(csv, "$row\n", APPEND)
        if (mode != Mode.OFF) {
          val nearLimit = 490L * MIB..HeapEndpointFormat.HPROF.maxBytes
          check(sample.startBytes in nearLimit && sample.endBytes in nearLimit) { "Captures outside benchmark size range" }
        }
      }
    }
  }
}

private suspend fun calibrate(shape: Shape): Int {
  // HPROF includes a record for each object; live heap bytes alone cannot size the download.
  val sample = runCase(shape, Mode.COMPARE, paddingMiB = 0)
  check(sample.startBytes > 0 && sample.endBytes > 0) { "Calibration needs two complete downloads" }
  val paddingMiB = ((502L * MIB - maxOf(sample.startBytes, sample.endBytes)) / MIB).toInt()
  check(paddingMiB > 0) { "Unpadded heap is already above target" }
  return paddingMiB
}

private suspend fun runCase(shape: Shape, mode: Mode, paddingMiB: Int): Sample {
  val app = SpringHeap(shape, paddingMiB)
  val reports = mutableListOf<HeapDiagnosticsEvent>()
  val stove = Stove { events { observe<HeapDiagnosticsRecorded> { reports += it.report } } }
    .applicationUnderTest(app)
  if (mode != Mode.OFF) {
    stove.with { heapDiagnostics(endpoint = "http://127.0.0.1:${app.port}/actuator/heapdump", retainedObjects = mode == Mode.RETAIN) }
  }
  val stopMs = stove.use {
    it.run()
    app.grow()
    measureTime { Stove.stop() }.inWholeMilliseconds
  }
  val shutdown = stove.events.environment.value.single { it.role == ComponentRole.APPLICATION }.phases.single { it.name == PhaseName.STOP }
  check(shutdown.status == PhaseStatus.SUCCEEDED && !app.context.isActive)
  checkNoCapturesLeft()
  check(reports.size <= 1)
  val report = reports.firstOrNull()
  if (mode == Mode.OFF) check(report == null && app.startBytes == 0L && app.endBytes == 0L)
  if (report != null) {
    check(report.source == HeapDiagnosticsEvent.Source.APPLICATION_HPROF && report.hasRetention() == (mode == Mode.RETAIN))
    check(report.classesList.any { it.name == "${Growth::class.java.name}[]" && it.deltaInstances == 1L })
  }
  return Sample(app.startBytes, app.endBytes, stopMs, shutdown.durationMs, report)
}

private fun checkNoCapturesLeft() {
  Files.newDirectoryStream(tmp) { it.fileName.toString().startsWith("stove-heap-") || it.toString().endsWith(".hprof") }.use {
    check(it.none()) { "A capture was left in the benchmark temp directory: $tmp" }
  }
}

private data class Sample(
  val startBytes: Long,
  val endBytes: Long,
  val stopMs: Long,
  val appStopMs: Long,
  val report: HeapDiagnosticsEvent?
) {
  fun csv(): String {
    val retention = report?.takeIf { it.hasRetention() }?.retention
    return listOf(
      startBytes, endBytes, stopMs, appStopMs, report?.baseline?.captureMs, report?.beforeStop?.captureMs,
      report?.beforeStop?.totalInstances, report?.serializedSize ?: 0, retention?.status, retention?.analysisMs, retention?.objectsCount
    ).joinToString(",") { it?.toString().orEmpty() }
  }
}

@SpringBootConfiguration(proxyBeanMethods = false)
@EnableAutoConfiguration
internal class BenchmarkSpringConfiguration

private class Cell(val payload: ByteArray)
private class Growth
private class Link(val next: Link?, val shared: ByteArray)

private fun linkedCache() = Array(125_000) {
  val shared = ByteArray(256)
  var head: Link? = null
  repeat(64) { head = Link(head, shared) }
  head
}

private class SpringHeap(private val shape: Shape, private val paddingMiB: Int) : ApplicationUnderTest<Unit> {
  val port = PortFinder.findAvailablePort()
  lateinit var context: ConfigurableApplicationContext
  var startBytes = 0L
  var endBytes = 0L

  override suspend fun start(configurations: List<String>) {
    context = SpringApplicationBuilder(BenchmarkSpringConfiguration::class.java)
      .bannerMode(Banner.Mode.OFF).logStartupInfo(false).registerShutdownHook(false)
      .run(
        "--server.address=127.0.0.1",
        "--server.port=$port",
        "--logging.level.root=WARN",
        "--management.endpoints.web.exposure.include=heapdump",
        "--management.endpoint.heapdump.access=read-only"
      )
    context.beanFactory.registerSingleton("padding", Array(paddingMiB) { ByteArray(MIB) })
    when (shape) {
      Shape.ARRAYS -> Unit
      Shape.GRAPH -> context.beanFactory.registerSingleton("graph", Array(2_000_000) { Cell(ByteArray(128)) })
      Shape.LINKED_CACHE -> context.beanFactory.registerSingleton("buckets", linkedCache())
    }
  }

  fun grow() = context.beanFactory.registerSingleton("growth", arrayOfNulls<Growth>(MIB / 2))

  override suspend fun stop() {
    context.use {
      // Both downloaded files still exist here, before Stove closes the diagnostics system.
      val dir = Files.newDirectoryStream(tmp, "stove-heap-*").use { dirs -> dirs.singleOrNull() } ?: return
      startBytes = Files.size(dir.resolve("baseline.snapshot"))
      endBytes = Files.size(dir.resolve("before-stop.snapshot"))
    }
  }
}
