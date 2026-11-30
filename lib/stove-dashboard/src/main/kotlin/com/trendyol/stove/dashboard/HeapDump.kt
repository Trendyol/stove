package com.trendyol.stove.dashboard

import arrow.core.Either
import arrow.core.getOrElse
import com.google.protobuf.MessageLite
import com.sun.management.HotSpotDiagnosticMXBean
import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent
import com.trendyol.stove.dashboard.api.HeapRetention
import com.trendyol.stove.dashboard.api.HeapRetention.Status
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto
import org.graalvm.visualvm.lib.jfluid.heap.HeapFactory
import org.slf4j.LoggerFactory
import java.io.File
import java.lang.management.ManagementFactory
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.TimeUnit
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource

internal class HeapDump private constructor(private val path: Path, private val captureMs: Long, private val captured: Boolean) {
  fun analyze(): HeapRetention {
    if (!captured) {
      return HeapRetention.newBuilder().setCaptureMs(captureMs).setStatus(Status.CAPTURE_FAILED).build()
    }
    val started = TimeSource.Monotonic.markNow()
    val result = Either.catchOrThrow<Exception, _>(::analyzeDump)
      .getOrElse { failure ->
        logger.warn("Stove could not analyze the shutdown heap dump", failure)
        HeapRetention.newBuilder().setStatus(Status.ANALYSIS_FAILED)
      }
    return result.setCaptureMs(captureMs).setAnalysisMs(started.elapsedNow().inWholeMilliseconds).build()
  }

  private fun analyzeDump(): HeapRetention.Builder {
    val output = path.resolveSibling("retained.pb")
    val worker = startHeapWorker(path.parent, "retain", path.toString(), output.toString())
    val exit = worker.awaitHeapWorker(WORKER_TIMEOUT)
    if (exit == null) {
      logger.warn("Stove heap analysis exceeded 30 seconds")
      return HeapRetention.newBuilder().setStatus(Status.ANALYSIS_TIMED_OUT)
    }
    check(exit == 0) { "Heap analyzer exited with code $exit" }
    val retained = readRetention(output)
    return HeapRetention.newBuilder().setStatus(Status.COMPLETED).addAllObjects(retained.objectsList)
  }

  companion object {
    private val logger = LoggerFactory.getLogger(HeapDump::class.java)

    fun capture(path: Path): HeapDump {
      val started = TimeSource.Monotonic.markNow()
      val captured = Either.catchOrThrow<Exception, _> {
        ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean::class.java).dumpHeap(path.toString(), true)
      }.onLeft { logger.warn("Stove could not capture the shutdown heap dump", it) }.isRight()
      return HeapDump(path, started.elapsedNow().inWholeMilliseconds, captured)
    }
  }
}

internal fun compareEndpointHeap(
  format: HeapEndpointFormat,
  baseline: Path,
  beforeStop: Path,
  retain: Boolean,
  captureMs: Long
): HeapDiagnosticsEvent.Builder {
  val directory = beforeStop.parent
  val output = directory.resolve("comparison.pb")
  val retention = directory.resolve("retained.pb")
  val started = TimeSource.Monotonic.markNow()
  val args = mutableListOf(format.name, baseline.toString(), beforeStop.toString(), output.toString())
  if (retain) args.add(retention.toString())
  val worker = startHeapWorker(directory, *args.toTypedArray())
  val exit = worker.awaitHeapWorker(WORKER_TIMEOUT)
  check(Files.exists(output)) { if (exit == null) "Heap comparison timed out" else "Heap comparison failed" }
  check(Files.size(output) <= MAX_COMPARISON_BYTES) { "Heap comparison exceeded its size limit" }
  val report = HeapDiagnosticsEvent.parseFrom(Files.readAllBytes(output)).toBuilder()
  if (!retain) return report

  val evidence = if (exit == 0) {
    readRetention(retention).toBuilder().setStatus(Status.COMPLETED)
  } else {
    val status = if (exit == null) Status.ANALYSIS_TIMED_OUT else Status.ANALYSIS_FAILED
    HeapRetention.newBuilder().setStatus(status).setAnalysisMs(started.elapsedNow().inWholeMilliseconds)
  }
  return report.setRetention(evidence.setCaptureMs(captureMs))
}

private val WORKER_TIMEOUT = 30.seconds
private const val MAX_COMPARISON_BYTES = 128L * 1024
private const val MAX_RETENTION_BYTES = 64L * 1024

private fun readRetention(output: Path): HeapRetention {
  check(Files.size(output) <= MAX_RETENTION_BYTES) { "Heap analyzer result exceeded its size limit" }
  return HeapRetention.parseFrom(Files.readAllBytes(output))
}

private fun startHeapWorker(directory: Path, vararg args: String): Process {
  // Test launchers can put only a bootstrap JAR on java.class.path.
  val classpath = listOf(
    HeapDumpAnalyzer::class.java,
    HeapFactory::class.java,
    HeapRetention::class.java,
    ProfileProto::class.java,
    MessageLite::class.java,
    Unit::class.java
  )
    .map { Path.of(it.protectionDomain.codeSource.location.toURI()) }
    .distinct().joinToString(File.pathSeparator)
  val worker = ProcessBuilder(
    heapWorkerJava(),
    "-Xmx256m",
    "-XX:+UseSerialGC",
    "-Djava.io.tmpdir=$directory",
    "-cp",
    classpath,
    HeapDumpAnalyzer::class.java.name,
    *args
  ).directory(directory.toFile())
    .redirectOutput(ProcessBuilder.Redirect.DISCARD)
    .redirectError(ProcessBuilder.Redirect.DISCARD)
  worker.environment().keys.removeAll(listOf("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS"))
  return worker.start()
}

internal fun heapWorkerJava(): String {
  val executable = if (System.getProperty("os.name").startsWith("Windows")) "java.exe" else "java"
  return Path.of(System.getProperty("java.home"), "bin", executable).toString()
}

internal fun Process.awaitHeapWorker(timeout: Duration): Int? = try {
  if (waitFor(timeout.inWholeMilliseconds, TimeUnit.MILLISECONDS)) exitValue() else null
} finally {
  if (isAlive) destroyForcibly().waitFor(2, TimeUnit.SECONDS)
}
