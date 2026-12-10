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
  /** [growing] names the classes that grew most; the analysis reports which retained objects keep them alive. */
  fun analyze(growing: List<String>): HeapRetention {
    if (!captured) {
      return HeapRetention.newBuilder().setCaptureMs(captureMs).setStatus(Status.CAPTURE_FAILED).build()
    }
    val started = TimeSource.Monotonic.markNow()
    val result = Either.catchOrThrow<Exception, _> { analyzeDump(growing) }
      .getOrElse { failure ->
        logger.warn("Stove could not analyze the shutdown heap dump", failure)
        HeapRetention.newBuilder().setStatus(Status.ANALYSIS_FAILED)
      }
    return result.setCaptureMs(captureMs).setAnalysisMs(started.elapsedNow().inWholeMilliseconds).build()
  }

  private fun analyzeDump(growing: List<String>): HeapRetention.Builder {
    val output = path.resolveSibling("retained.pb")
    val classes = path.resolveSibling("growing-classes.txt")
    Files.write(classes, growing)
    val dumpBytes = Files.size(path)
    val timeout = heapWorkerTimeout(dumpBytes)
    val worker = startHeapWorker(
      path.parent,
      dumpBytes,
      "retain",
      path.toString(),
      output.toString(),
      classes.toString()
    )
    val exit = worker.awaitHeapWorker(timeout)
    if (exit == null) {
      logger.warn("Stove heap analysis exceeded {}", timeout)
      return HeapRetention.newBuilder().setStatus(Status.ANALYSIS_TIMED_OUT)
    }
    check(exit == 0) { "Heap analyzer exited with code $exit: ${workerLog(path.parent)}" }
    val retained = readRetention(output)
    return HeapRetention.newBuilder().setStatus(Status.COMPLETED).addAllObjects(retained.objectsList)
  }

  companion object {
    private val logger = LoggerFactory.getLogger(HeapDump::class.java)

    fun capture(path: Path): HeapDump {
      val started = TimeSource.Monotonic.markNow()
      val captured = Either.catchOrThrow<Exception, _> {
        // A live dump is at most the used heap; fail as CAPTURE_FAILED rather than fill the disk.
        val used = ManagementFactory.getMemoryMXBean().heapMemoryUsage.used
        check(Files.getFileStore(path.parent).usableSpace > used) { "Not enough disk space for a $used byte heap dump" }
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
  val dumpBytes = Files.size(baseline) + Files.size(beforeStop)
  val timeout = heapWorkerTimeout(dumpBytes)
  val worker = startHeapWorker(directory, dumpBytes, *args.toTypedArray())
  val exit = worker.awaitHeapWorker(timeout)
  check(Files.exists(output)) {
    if (exit == null) "Heap comparison exceeded $timeout" else "Heap comparison failed: ${workerLog(directory)}"
  }
  check(Files.size(output) <= MAX_COMPARISON_BYTES) { "Heap comparison exceeded its size limit" }
  val report = HeapDiagnosticsEvent.parseFrom(Files.readAllBytes(output)).toBuilder()
  if (!retain) return report

  val evidence = if (exit == 0) {
    readRetention(retention).toBuilder().setStatus(Status.COMPLETED)
  } else {
    workerLogger.warn("Stove retained-object analysis did not complete (exit {}): {}", exit, workerLog(directory))
    val status = if (exit == null) Status.ANALYSIS_TIMED_OUT else Status.ANALYSIS_FAILED
    HeapRetention.newBuilder().setStatus(status).setAnalysisMs(started.elapsedNow().inWholeMilliseconds)
  }
  return report.setRetention(evidence.setCaptureMs(captureMs))
}

private val workerLogger = LoggerFactory.getLogger(HeapDump::class.java)
private const val WORKER_LOG = "heap-worker.log"

// shortcut: linear guesses from dump size; retune if large heaps still time out or run out of memory.
internal fun heapWorkerMemoryMb(dumpBytes: Long): Long =
  (WORKER_BASE_MEMORY_MB + dumpBytes / DUMP_BYTES_PER_WORKER_MB).coerceAtMost(WORKER_MAX_MEMORY_MB)

internal fun heapWorkerTimeout(dumpBytes: Long): Duration =
  (WORKER_BASE_TIMEOUT_SECONDS + dumpBytes / DUMP_BYTES_PER_TIMEOUT_SECOND).coerceAtMost(WORKER_MAX_TIMEOUT_SECONDS).seconds

private const val WORKER_BASE_MEMORY_MB = 256L
private const val WORKER_MAX_MEMORY_MB = 2048L
private const val DUMP_BYTES_PER_WORKER_MB = 4L shl 20
private const val WORKER_BASE_TIMEOUT_SECONDS = 30L
private const val WORKER_MAX_TIMEOUT_SECONDS = 600L
private const val DUMP_BYTES_PER_TIMEOUT_SECOND = 16L shl 20
private const val WORKER_LOG_TAIL_CHARS = 2000

private fun workerLog(directory: Path): String {
  val log = directory.resolve(WORKER_LOG)
  return if (Files.exists(log)) Files.readString(log).takeLast(WORKER_LOG_TAIL_CHARS).trim() else ""
}

private const val MAX_COMPARISON_BYTES = 128L * 1024
private const val MAX_RETENTION_BYTES = 64L * 1024

private fun readRetention(output: Path): HeapRetention {
  check(Files.size(output) <= MAX_RETENTION_BYTES) { "Heap analyzer result exceeded its size limit" }
  return HeapRetention.parseFrom(Files.readAllBytes(output))
}

private fun startHeapWorker(directory: Path, dumpBytes: Long, vararg args: String): Process {
  // Test launchers can put only a bootstrap JAR on java.class.path.
  val classpath = listOf(
    HeapDumpAnalyzer::class.java,
    HeapFactory::class.java,
    HeapRetention::class.java,
    ProfileProto::class.java,
    MessageLite::class.java,
    Unit::class.java
  )
    .mapNotNull { it.protectionDomain.codeSource?.location?.toURI()?.let(Path::of)?.toString() }
    .plus(System.getProperty("java.class.path"))
    .distinct().joinToString(File.pathSeparator)
  val worker = ProcessBuilder(
    heapWorkerJava(),
    "-Xmx${heapWorkerMemoryMb(dumpBytes)}m",
    "-XX:+UseSerialGC",
    "-Djava.io.tmpdir=$directory",
    "-cp",
    classpath,
    HeapDumpAnalyzer::class.java.name,
    *args
  ).directory(directory.toFile())
    .redirectErrorStream(true)
    .redirectOutput(directory.resolve(WORKER_LOG).toFile())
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
