package com.trendyol.stove.dashboard

import com.sun.net.httpserver.HttpServer
import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent.Source
import com.trendyol.stove.dashboard.api.HeapRetention
import com.trendyol.stove.dashboard.api.HeapRetention.Status
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Function
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Line
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Location
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Profile
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Sample
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.ValueType
import com.trendyol.stove.events.RunFinished
import com.trendyol.stove.events.StoveEvent
import com.trendyol.stove.system.Stove
import com.trendyol.stove.system.abstractions.ApplicationUnderTest
import io.kotest.assertions.throwables.shouldThrow
import io.kotest.core.spec.style.FunSpec
import io.kotest.matchers.shouldBe
import io.kotest.matchers.shouldNotBe
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import org.graalvm.visualvm.lib.jfluid.heap.Heap
import org.graalvm.visualvm.lib.jfluid.heap.Instance
import org.graalvm.visualvm.lib.jfluid.heap.JavaClass
import java.io.ByteArrayOutputStream
import java.io.File
import java.lang.reflect.Proxy
import java.net.InetSocketAddress
import java.nio.file.Files
import java.nio.file.Path
import java.time.Instant
import java.util.zip.GZIPOutputStream
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

class HeapDiagnosticsTest : FunSpec({
  test("compares complete live histograms before selecting changed classes") {
    val baseline = histogram("1: 1 32 app.Cache (cache@1)\n2: 2 32 app.Cache\n3: 1 80 app.Freed", "4 144")
    val steady = (1..205).joinToString("\n") { "${it + 1}: 1 16 app.Row$it" }
    val end = histogram("1: 8 256 app.Cache\n$steady", "213 3536")
    val report = compareHeap(baseline, end, "test VM")
    report.baseline.totalBytes shouldBe 144L
    report.beforeStop.totalInstances shouldBe 213L
    report.classesCount shouldBe 200
    report.classesTruncated shouldBe true
    report.classesList.take(2).map { Triple(it.name, it.deltaBytes, it.deltaInstances) } shouldBe
      listOf(Triple("app.Cache", 192L, 5L), Triple("app.Freed", -80L, -1L))
    report.classesList.drop(2).map { it.name } shouldBe (1..205).map { "app.Row$it" }.sorted().take(198)
  }

  test("rejects partial histograms instead of treating missing rows as freed") {
    val sample = histogram("1: 1 16 app.Row", "2 32")
    shouldThrow<IllegalStateException> { compareHeap(sample, sample, "test VM") }
  }

  test("heap dump class names match the classes a histogram reports") {
    heapDumpClassName("com.checkout.Order") shouldBe "com.checkout.Order"
    heapDumpClassName("[Ljava.lang.String;") shouldBe "java.lang.String[]"
    heapDumpClassName("[I") shouldBe "int[]"
    heapDumpClassName("[[Lcom/checkout/Order;") shouldBe "com.checkout.Order[][]"
  }

  test("counts nested retained objects and class definitions from every loader") {
    val root = heapInstance(1, null)
    val retained = heapInstance(2, root)
    val nested = heapInstance(3, retained)
    val first = heapInstance(4, nested)
    val second = heapInstance(5, retained)
    val name = "app." + "LongName".repeat(25)
    val classes = listOf(first, second).map { instance ->
      heapStub<JavaClass> { method ->
        when (method) {
          "getName" -> name
          "getInstancesIterator" -> listOf(instance).iterator()
          else -> error(method)
        }
      }
    }
    val heap = heapStub<Heap> { method ->
      check(method == "getAllClasses")
      classes
    }
    val results = HeapDumpAnalyzer.retainedClasses(heap, listOf(retained, nested), listOf(name))
    results.map { it.single().className } shouldBe listOf(name, name)
    results.map { it.single().instances } shouldBe listOf(2L, 1L)
    results.map { it.single().bytes } shouldBe listOf(32L, 16L)
    results.map { it.single().partial } shouldBe listOf(false, false)
  }

  test("path budget exhaustion cannot hide holders in shorter walks or extend a cached walk") {
    val root = heapInstance(1, null)
    val retained = heapInstance(2, root)
    val near = heapInstance(3, retained)
    val closeToLimit = (4L..129L).fold(near) { parent, id -> heapInstance(id, parent) }
    val far = heapInstance(130, closeToLimit)
    val paths = HeapDumpAnalyzer.PathsToRoots(listOf(retained))
    paths.holdersOf(far) shouldBe HeapDumpAnalyzer.PathsToRoots.PathHolders(0, 0)
    paths.holdersOf(near) shouldBe HeapDumpAnalyzer.PathsToRoots.PathHolders(1, 3)
    paths.holdersOf(closeToLimit) shouldBe HeapDumpAnalyzer.PathsToRoots.PathHolders(1, 0)
  }

  test("a histogram can be reused after comparing it") {
    val baseline = HeapHistogram().apply { add("app.Cache", 1, 16) }
    val end = HeapHistogram().apply { add("app.Cache", 2, 32) }
    val original = compareHeap(baseline, end).build()
    compareHeap(baseline, end).build() shouldBe original
  }

  test("captures twice while the runner is alive and publishes before run finish") {
    val events = mutableListOf<StoveEvent>()
    val application = HeapTestApplication()
    var captures = 0
    Stove { events { observe<StoveEvent> { events += it } } }.use { stove ->
      stove.applicationUnderTest(application)
      stove.getOrRegister(
        HeapDiagnosticsSystem(stove) {
          check(application.running)
          val instances = ++captures
          "1: $instances ${16 * instances} app.Cache\nTotal $instances ${16 * instances}"
        }
      )
      stove.run()
      captures shouldBe 1
    }
    application.running shouldBe false
    captures shouldBe 2
    events.filter { it is HeapDiagnosticsRecorded || it is RunFinished }.map { it::class } shouldBe
      listOf(HeapDiagnosticsRecorded::class, RunFinished::class)
    events.filterIsInstance<HeapDiagnosticsRecorded>().single().report.classesList.single().deltaBytes shouldBe 16L
  }

  test("a capture failure does not fail startup or stop") {
    val events = mutableListOf<StoveEvent>()
    val application = HeapTestApplication()
    Stove { events { observe<StoveEvent> { events += it } } }.use { stove ->
      stove.applicationUnderTest(application)
      stove.getOrRegister(HeapDiagnosticsSystem(stove) { error("histogram unavailable") })
      stove.run()
      application.running shouldBe true
    }
    application.running shouldBe false
    events.filterIsInstance<HeapDiagnosticsRecorded>().size shouldBe 0
    events.filterIsInstance<RunFinished>().single().failure.isNone() shouldBe true
  }

  test("a cancelled baseline rolls back startup and removes its capture directory") {
    val application = HeapTestApplication()
    val workingDirs = heapTempDirectories()
    Stove().applicationUnderTest(application).use { stove ->
      stove.getOrRegister(HeapDiagnosticsSystem(stove) { throw CancellationException("baseline cancelled") })
      shouldThrow<CancellationException> { stove.run() }
    }
    application.running shouldBe false
    heapTempDirectories() shouldBe workingDirs
  }

  test("captures the real test JVM with the public DSL") {
    val reports = mutableListOf<HeapDiagnosticsRecorded>()
    Stove { events { observe<HeapDiagnosticsRecorded> { reports += it } } }
      .with { heapDiagnostics() }.applicationUnderTest(HeapTestApplication()).use { it.run() }
    val report = reports.single().report
    report.baseline.totalBytes shouldNotBe 0L
    report.beforeStop.totalBytes shouldNotBe 0L
    report.hasRetention() shouldBe false
  }

  test("analyzes a shutdown snapshot after the runner releases a retained graph") {
    val reports = mutableListOf<HeapDiagnosticsRecorded>()
    val application = HeapTestApplication { RetainedGraph.root = null }
    val priorDirs = heapTempDirectories()
    val workingDir = Stove { events { observe<HeapDiagnosticsRecorded> { reports += it } } }
      .with { heapDiagnostics(retainedObjects = true) }.applicationUnderTest(application).use {
        it.run()
        RetainedGraph.root = RetainedGraph()
        (heapTempDirectories() - priorDirs).single()
      }
    application.running shouldBe false
    RetainedGraph.root shouldBe null
    Files.exists(workingDir) shouldBe false
    val report = reports.single().report
    val retention = report.retention
    retention.status shouldBe Status.COMPLETED
    val retained = retention.fixtureGraph()
    (retained.retainedBytes >= GRAPH_BYTES) shouldBe true
    retained.pathToRootList.first().className shouldBe RetainedGraph::class.java.name
    retained.pathToRootList.first().fieldName shouldBe "root"
    retained.hasRootKind() shouldBe true
    // The root path links the retained object to the growing class, using the histogram's array name.
    retained.retainedClassesList.single { it.className == "[L${RetainedGraph::class.java.name};" }.instances shouldBe 1L
    println(
      "Live heap ${report.beforeStop.totalBytes} bytes; histogram ${report.baseline.captureMs}/${report.beforeStop.captureMs} ms; " +
        "HPROF capture ${retention.captureMs} ms; analysis ${retention.analysisMs} ms"
    )
  }

  test("a dump capture failure preserves the histogram comparison and removes local files") {
    val reports = mutableListOf<HeapDiagnosticsRecorded>()
    val priorDirs = heapTempDirectories()
    val workingDir = Stove { events { observe<HeapDiagnosticsRecorded> { reports += it } } }
      .with { heapDiagnostics(retainedObjects = true) }.applicationUnderTest(HeapTestApplication()).use {
        it.run()
        (heapTempDirectories() - priorDirs).single().also { dir ->
          Files.createFile(dir.resolve("before-stop.hprof"))
        }
      }
    Files.exists(workingDir) shouldBe false
    val report = reports.single().report
    report.beforeStop.totalBytes shouldNotBe 0L
    report.retention.status shouldBe Status.CAPTURE_FAILED
    report.retention.objectsCount shouldBe 0
  }

  test("compares two application HPROF snapshots while the runner stops and publishes after stop") {
    val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
    val reports = mutableListOf<HeapDiagnosticsRecorded>()
    val workingDirs = heapTempDirectories()
    val fixture = Files.createTempDirectory("stove-endpoint-fixture-")
    val stove = Stove { events { observe<HeapDiagnosticsRecorded> { reports += it } } }.with {
      heapDiagnostics(
        endpoint = "http://127.0.0.1:${server.address.port}/actuator/heapdump",
        retainedObjects = true,
        headers = mapOf("Authorization" to "Bearer example"),
        runtime = "checkout JVM"
      )
    }
    var calls = 0
    var reportsDuringStop: Int? = null
    val app = HeapTestApplication(onStart = server::start) {
      try {
        val workingDir = (heapTempDirectories() - workingDirs).single()
        reportsDuringStop = withTimeoutOrNull(20.seconds) {
          while (!Files.exists(workingDir.resolve("comparison.pb"))) delay(10.milliseconds)
          stove.events.flush()
          reports.size
        }
      } finally {
        server.stop(0)
        RetainedGraph.root = null
      }
    }
    server.createContext("/actuator/heapdump") { exchange ->
      exchange.use {
        check(app.running)
        check(exchange.requestHeaders.getFirst("Authorization") == "Bearer example")
        val snapshot = fixture.resolve("${++calls}.hprof")
        try {
          HeapDump.capture(snapshot)
          exchange.sendResponseHeaders(200, Files.size(snapshot))
          Files.copy(snapshot, exchange.responseBody)
        } finally {
          Files.deleteIfExists(snapshot)
        }
      }
    }
    try {
      stove.applicationUnderTest(app).use {
        it.run()
        calls shouldBe 1
        RetainedGraph.root = RetainedGraph()
      }
    } finally {
      Files.delete(fixture)
    }
    calls shouldBe 2
    reportsDuringStop shouldBe 0
    app.running shouldBe false
    RetainedGraph.root shouldBe null
    (heapTempDirectories() - workingDirs) shouldBe emptySet<Path>()
    val report = reports.single().report
    report.source shouldBe Source.APPLICATION_HPROF
    report.runtime shouldBe "checkout JVM"
    val graphClass = RetainedGraph::class.java.name
    val marker = report.classesList.single { it.name == "$graphClass[]" }
    marker.deltaInstances shouldBe 1L
    (marker.deltaBytes >= 256 * 1024L) shouldBe true
    report.retention.status shouldBe Status.COMPLETED
    // The root path links the retained object to the growing array class.
    val kept = report.retention.fixtureGraph().retainedClassesList.single { it.className == "$graphClass[]" }
    kept.className shouldBe "$graphClass[]"
    kept.instances shouldBe 1L
    (kept.bytes >= 256 * 1024L) shouldBe true
    println("Endpoint HPROF captures ${report.baseline.captureMs}/${report.beforeStop.captureMs} ms; retention ${report.retention.analysisMs} ms")
  }

  test("compares Go in-use samples by allocation site without counting cumulative allocations") {
    val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
    val reports = mutableListOf<HeapDiagnosticsRecorded>()
    val app = HeapTestApplication(onStart = server::start) { server.stop(0) }
    var requests = 0
    server.createContext("/debug/pprof/heap") { exchange ->
      exchange.use {
        check(app.running && exchange.requestURI.query == "gc=1")
        val body = goProfile(++requests * 10L).gzip()
        // Go may stream the gzip body using chunked encoding.
        exchange.sendResponseHeaders(200, 0)
        exchange.responseBody.write(body)
      }
    }
    Stove { events { observe<HeapDiagnosticsRecorded> { reports += it } } }.with {
      heapDiagnostics(
        endpoint = "http://127.0.0.1:${server.address.port}/debug/pprof/heap?gc=1",
        format = HeapEndpointFormat.GO_PPROF
      )
    }.applicationUnderTest(app).use { it.run() }
    requests shouldBe 2
    app.running shouldBe false
    val report = reports.single().report
    report.source shouldBe Source.GO_PPROF
    report.baseline.totalBytes shouldBe 10240L
    report.beforeStop.totalBytes shouldBe 20480L
    report.classesList.single().let {
      it.name shouldBe "checkout.cachePrice:42"
      it.deltaBytes shouldBe 10240L
      it.deltaInstances shouldBe 10L
    }
    report.hasRetention() shouldBe false
  }

  test("rejects a Go delta profile instead of comparing it as a live snapshot") {
    val profile = goProfile(10, durationNanos = 1_000_000_000)
    shouldThrow<IllegalArgumentException> { goHeapHistogram(profile.gzip().inputStream()) }
  }

  test("accepts a Go snapshot exactly at the size limit but never a valid prefix of a larger profile") {
    val snapshot = goProfile(10)
    val limit = snapshot.serializedSize
    goHeapHistogram(snapshot.gzip().inputStream(), limit).total.instances shouldBe 10L

    val longer = snapshot.toBuilder().setDurationNanos(1).build()
    shouldThrow<IllegalArgumentException> { goHeapHistogram(longer.gzip().inputStream(), limit) }
  }

  test("keeps unsymbolized Go samples in totals without attributing them to one allocation site") {
    val profile = goProfile(10) {
      setFunction(0, Function.newBuilder().setId(1).setSystemName(6))
      addLocation(Location.newBuilder().setId(3).setAddress(128))
      addSample(Sample.newBuilder().addLocationId(3).addAllValue(listOf(1L, 1024L, 256L)))
    }
    val report = compareHeap(HeapHistogram(), goHeapHistogram(profile.gzip().inputStream())).build()
    report.beforeStop.totalBytes shouldBe 10_496L
    report.beforeStop.totalInstances shouldBe 11L
    report.classesList.map { it.name to it.deltaBytes } shouldBe listOf("checkout.cachePrice:42" to 10_240L)
    report.classesTruncated shouldBe true
  }

  test("an endpoint redirect is not followed and does not fail the run") {
    val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
    val events = mutableListOf<StoveEvent>()
    var redirects = 0
    server.createContext("/heap") { exchange ->
      exchange.use {
        exchange.responseHeaders.add("Location", "/redirected")
        exchange.sendResponseHeaders(302, -1)
      }
    }
    server.createContext("/redirected") { exchange ->
      redirects++
      exchange.close()
    }
    Stove { events { observe<StoveEvent> { events += it } } }
      .with { heapDiagnostics(endpoint = "http://127.0.0.1:${server.address.port}/heap") }
      .applicationUnderTest(HeapTestApplication(onStart = server::start) { server.stop(0) })
      .use { it.run() }
    redirects shouldBe 0
    events.filterIsInstance<HeapDiagnosticsRecorded>().isEmpty() shouldBe true
    events.filterIsInstance<RunFinished>().single().failure.isNone() shouldBe true
  }

  test("allows a heap endpoint to take more than 15 seconds to produce the snapshot") {
    val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
    server.createContext("/heap") { exchange ->
      exchange.use {
        Thread.sleep(16_000)
        exchange.sendResponseHeaders(200, 1)
        exchange.responseBody.write(42)
      }
    }
    val snapshot = Files.createTempFile("stove-slow-endpoint-", ".snapshot")
    server.start()
    try {
      val endpoint = HeapEndpoint("http://127.0.0.1:${server.address.port}/heap", HeapEndpointFormat.HPROF, "test", emptyMap())
      endpoint.use { it.download(snapshot) }
      Files.readAllBytes(snapshot).single() shouldBe 42.toByte()
    } finally {
      server.stop(0)
      Files.delete(snapshot)
    }
  }

  test("scales the analyzer budget with the dump size and caps it") {
    heapWorkerMemoryMb(0) shouldBe 256
    heapWorkerTimeout(0) shouldBe 30.seconds
    heapWorkerMemoryMb(512L shl 20) shouldBe 384
    heapWorkerTimeout(512L shl 20) shouldBe 62.seconds
    heapWorkerMemoryMb(Long.MAX_VALUE / 2) shouldBe 2048
    heapWorkerTimeout(Long.MAX_VALUE / 2) shouldBe 600.seconds
  }

  test("kills an analyzer that exceeds its allotted time") {
    val sleeper = SleepingHeapWorker::class.java
    val classpath = listOf(sleeper, Unit::class.java).joinToString(File.pathSeparator) {
      Path.of(it.protectionDomain.codeSource.location.toURI()).toString()
    }
    val process = ProcessBuilder(heapWorkerJava(), "-cp", classpath, sleeper.name, "10000").start()
    process.awaitHeapWorker(200.milliseconds) shouldBe null
    process.isAlive shouldBe false
  }
})

private fun histogram(rows: String, total: String) = HeapCapture(HeapCaptureMetadata(Instant.EPOCH, 1), "$rows\nTotal $total")

private fun goProfile(objects: Long, durationNanos: Long = 0, configure: Profile.Builder.() -> Unit = {}): Profile =
  Profile.newBuilder()
    .addAllStringTable(listOf("", "inuse_objects", "count", "alloc_space", "bytes", "inuse_space", "checkout.cachePrice"))
    .addSampleType(ValueType.newBuilder().setType(1).setUnit(2))
    .addSampleType(ValueType.newBuilder().setType(3).setUnit(4))
    .addSampleType(ValueType.newBuilder().setType(5).setUnit(4))
    .addFunction(Function.newBuilder().setId(1).setName(6))
    .addLocation(Location.newBuilder().setId(2).addLine(Line.newBuilder().setFunctionId(1).setLine(42)))
    .addSample(Sample.newBuilder().addLocationId(2).addAllValue(listOf(objects, 9_000_000L, objects * 1024)))
    .setDurationNanos(durationNanos)
    .apply(configure)
    .build()

private fun Profile.gzip(): ByteArray = ByteArrayOutputStream().also { GZIPOutputStream(it).use(::writeTo) }.toByteArray()

private class HeapTestApplication(private val onStart: () -> Unit = {}, private val onStop: suspend () -> Unit = {}) : ApplicationUnderTest<Unit> {
  var running = false
  override suspend fun start(configurations: List<String>) {
    running = true
    onStart()
  }
  override suspend fun stop() {
    running = false
    onStop()
  }
}

// The coverage agent alone can retain 14 MiB; the fixture must reach the top five.
private const val GRAPH_BYTES = 32 * 1024 * 1024

private fun HeapRetention.fixtureGraph() = objectsList.singleOrNull { it.className == RetainedGraph::class.java.name }
  ?: error("Fixture was absent from largest retained objects: ${objectsList.map { it.className to it.retainedBytes }}")

private class RetainedGraph {
  @Suppress("unused")
  private val payload = ByteArray(GRAPH_BYTES)

  // Give the fixture a distinct class large enough to appear in the bounded comparison.
  @Suppress("unused")
  private val marker = arrayOfNulls<RetainedGraph>(64 * 1024)

  companion object {
    @JvmField var root: RetainedGraph? = null
  }
}

private fun heapTempDirectories(): Set<Path> = Files
  .newDirectoryStream(Path.of(System.getProperty("java.io.tmpdir")), "stove-heap-*").use { it.toSet() }

private object SleepingHeapWorker {
  @JvmStatic
  fun main(args: Array<String>) = Thread.sleep(args.single().toLong())
}

private inline fun <reified T> heapStub(crossinline value: (String) -> Any?): T =
  Proxy.newProxyInstance(T::class.java.classLoader, arrayOf(T::class.java)) { _, method, _ ->
    value(method.name)
  } as T

private fun heapInstance(id: Long, parent: Instance?): Instance = heapStub { method ->
  when (method) {
    "getInstanceId" -> id
    "isGCRoot" -> parent == null
    "getNearestGCRootPointer" -> parent
    "getSize" -> 16L
    else -> error(method)
  }
}
