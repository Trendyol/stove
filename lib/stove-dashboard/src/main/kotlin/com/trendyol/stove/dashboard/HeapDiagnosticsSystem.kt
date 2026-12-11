package com.trendyol.stove.dashboard

import arrow.core.Either
import arrow.core.getOrElse
import com.sun.management.HotSpotDiagnosticMXBean
import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent
import com.trendyol.stove.events.StoveEvent
import com.trendyol.stove.system.Stove
import com.trendyol.stove.system.WithDsl
import com.trendyol.stove.system.abstractions.AfterRunAware
import com.trendyol.stove.system.abstractions.ApplicationResource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor
import org.slf4j.LoggerFactory
import java.lang.management.ManagementFactory
import java.nio.file.Files
import java.nio.file.Path
import java.time.Instant
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CompletionException
import javax.management.ObjectName
import kotlin.io.path.ExperimentalPathApi
import kotlin.io.path.deleteRecursively
import kotlin.time.TimeSource

/**
 * Compares live test JVM histograms between application startup and shutdown.
 * Enable [retainedObjects] to also analyze a temporary heap dump locally at shutdown.
 */
fun WithDsl.heapDiagnostics(retainedObjects: Boolean = false): Stove = stove.apply {
  getOrRegister(HeapDiagnosticsSystem(this, retainedObjects))
}

/** Compares snapshots downloaded from an application endpoint at startup and before shutdown. */
fun WithDsl.heapDiagnostics(
  endpoint: String,
  format: HeapEndpointFormat = HeapEndpointFormat.HPROF,
  retainedObjects: Boolean = false,
  headers: Map<String, String> = emptyMap(),
  runtime: String = format.runtimeLabel
): Stove = stove.apply {
  require(!retainedObjects || format == HeapEndpointFormat.HPROF) { "Retained objects require an HPROF endpoint" }
  val source = HeapEndpoint(endpoint, format, runtime, headers.toMap())
  getOrRegister(HeapDiagnosticsSystem(this, retainedObjects, source))
}

internal class HeapDiagnosticsSystem(
  override val stove: Stove,
  private val retainedObjects: Boolean = false,
  private val endpoint: HeapEndpoint? = null,
  private val capture: () -> String = ::liveHistogram
) : AfterRunAware, ApplicationResource {
  private val logger = LoggerFactory.getLogger(javaClass)
  private val directory = lazy { Files.createTempDirectory("stove-heap-") }

  @Volatile
  private var captures: Captures? = null

  override suspend fun afterRun() {
    captures = bestEffort("capture baseline") {
      Captures.Baseline(captureSnapshot(directory.value.resolve(BASELINE)))
    }
  }

  override suspend fun beforeApplicationStop() {
    val start = (captures as? Captures.Baseline)?.metadata ?: return
    val workingDir = directory.value
    val end = bestEffort("capture heap before stop") {
      captureSnapshot(workingDir.resolve(BEFORE_STOP))
    } ?: return
    val heapDump = if (retainedObjects && endpoint == null) {
      HeapDump.capture(workingDir.resolve("before-stop.hprof"))
    } else {
      null
    }

    captures = bestEffort("start heap comparison") {
      val comparison = CompletableFuture.supplyAsync(
        { compareCaptures(workingDir, start, end, heapDump) },
        heapComparisonExecutor
      )
      Captures.Comparing(comparison)
    }
  }

  override fun close() {
    val pending = (captures as? Captures.Comparing)?.report
    captures = null
    bestEffort("finish heap diagnostics") {
      AutoCloseable(::deleteCaptures).use {
        endpoint.use { pending?.let(::publishComparison) }
      }
    }
  }

  private fun publishComparison(pending: CompletableFuture<HeapDiagnosticsEvent>) {
    // Let the comparison finish before deleting the files it may still be reading.
    val report = Either.catchOrThrow<CompletionException, _>(pending::join).getOrElse { throw it.cause ?: it }
    stove.publish(HeapDiagnosticsRecorded(report))
  }

  @OptIn(ExperimentalPathApi::class)
  private fun deleteCaptures() {
    if (directory.isInitialized()) directory.value.deleteRecursively()
  }

  private fun compareCaptures(
    workingDir: Path,
    start: HeapCaptureMetadata,
    end: HeapCaptureMetadata,
    heapDump: HeapDump?
  ): HeapDiagnosticsEvent {
    val baselinePath = workingDir.resolve(BASELINE)
    val beforeStopPath = workingDir.resolve(BEFORE_STOP)
    if (endpoint != null) {
      return compareEndpointHeap(endpoint.format, baselinePath, beforeStopPath, retainedObjects, end.captureMs)
        .setSource(endpoint.format.source)
        .setRuntime(endpoint.runtime)
        .withCaptureMetadata(start, end)
        .build()
    }

    val first = HeapCapture(start, Files.readString(baselinePath))
    val last = HeapCapture(end, Files.readString(beforeStopPath))
    val report = compareHeap(first, last, runtime())
    if (heapDump == null) return report
    return report.toBuilder().setRetention(heapDump.analyze(report.growingClasses())).build()
  }

  private suspend fun captureSnapshot(path: Path): HeapCaptureMetadata {
    val capturedAt = Instant.now()
    val started = TimeSource.Monotonic.markNow()
    // Keeping the baseline on heap would show up as growth in the second local capture.
    if (endpoint == null) {
      Files.writeString(path, capture())
    } else {
      endpoint.download(path)
    }
    return HeapCaptureMetadata(capturedAt, started.elapsedNow().inWholeMilliseconds)
  }

  private inline fun <T> bestEffort(action: String, operation: () -> T): T? =
    Either.catchOrThrow<Exception, T>(operation).onLeft { logFailure(action, it) }.getOrNull()

  private fun logFailure(action: String, failure: Exception) {
    if (endpoint != null) {
      logger.warn("Stove heap diagnostics could not {} ({})", action, failure.javaClass.simpleName)
      return
    }
    logger.warn("Stove heap diagnostics could not {}", action, failure)
  }
}

private sealed interface Captures {
  data class Baseline(val metadata: HeapCaptureMetadata) : Captures
  data class Comparing(val report: CompletableFuture<HeapDiagnosticsEvent>) : Captures
}

// Teardown can occupy a regular IO slot while waiting for the comparison.
private val heapComparisonExecutor = Dispatchers.IO.limitedParallelism(1).asExecutor()
private const val BASELINE = "baseline.snapshot"
private const val BEFORE_STOP = "before-stop.snapshot"

internal class HeapDiagnosticsRecorded(val report: HeapDiagnosticsEvent) : StoveEvent

private fun liveHistogram(): String = ManagementFactory.getPlatformMBeanServer().invoke(
  ObjectName("com.sun.management:type=DiagnosticCommand"),
  "gcClassHistogram",
  arrayOf(emptyArray<String>()),
  arrayOf(Array<String>::class.java.name)
) as String

private fun runtime(): String {
  val bean = ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean::class.java)
  val layout = listOf("UseCompressedOops", "UseCompressedClassPointers", "ObjectAlignmentInBytes", "UseCompactObjectHeaders")
    .joinToString(",") { flag -> Either.catchOrThrow<IllegalArgumentException, _> { bean.getVMOption(flag).value }.getOrElse { "?" } }
  return "${System.getProperty("java.vm.name")} ${System.getProperty("java.vm.version")} (${System.getProperty("os.arch")}; $layout)"
}
