package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.HeapClassDelta
import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent
import com.trendyol.stove.dashboard.api.HeapSample
import java.time.Instant
import java.util.PriorityQueue
import kotlin.math.abs

internal data class HeapCaptureMetadata(val at: Instant, val captureMs: Long)
internal data class HeapCapture(val metadata: HeapCaptureMetadata, val histogram: String)

private const val MAX_CLASSES = 200
private const val MAX_CLASSES_KEPT_ALIVE = 5
private const val MAX_CLASS_NAME_BYTES = 512
private const val MAX_UTF8_BYTES_PER_CHAR = 3

private val row = Regex("""\s*\d+:\s+(\d+)\s+(\d+)\s+(\S+).*""")
private val total = Regex("""\s*Total\s+(\d+)\s+(\d+)\s*""")
private val byChange = compareByDescending<HeapClassDelta> { abs(it.deltaBytes) }
  .thenByDescending { abs(it.deltaInstances) }.thenBy { it.name }

internal fun compareHeap(baseline: HeapCapture, beforeStop: HeapCapture, runtime: String): HeapDiagnosticsEvent =
  compareHeap(parse(baseline.histogram), parse(beforeStop.histogram)).setRuntime(runtime)
    .withCaptureMetadata(baseline.metadata, beforeStop.metadata).build()

internal fun compareHeap(start: HeapHistogram, end: HeapHistogram): HeapDiagnosticsEvent.Builder {
  val largest = PriorityQueue(MAX_CLASSES, byChange.reversed())
  var truncated = start.hasUnattributedSamples || end.hasUnattributedSamples

  fun record(name: String, first: Footprint, last: Footprint) {
    if (first == last) return
    if (!validClassName(name)) {
      truncated = true
      return
    }
    val delta = classDelta(name, first, last)
    if (largest.size == MAX_CLASSES) {
      truncated = true
      if (byChange.compare(delta, largest.element()) >= 0) return
      largest.remove()
    }
    largest.add(delta)
  }

  for ((name, last) in end.classes) record(name, start.classes[name] ?: EMPTY, last)
  for ((name, first) in start.classes) {
    if (name !in end.classes) record(name, first, EMPTY)
  }

  return HeapDiagnosticsEvent.newBuilder()
    .setBaseline(start.sample())
    .setBeforeStop(end.sample())
    .addAllClasses(largest.sortedWith(byChange))
    .setClassesTruncated(truncated)
}

private fun validClassName(name: String): Boolean {
  if (name.isBlank() || name.any(Char::isISOControl)) return false
  return name.length <= MAX_CLASS_NAME_BYTES / MAX_UTF8_BYTES_PER_CHAR || name.toByteArray().size <= MAX_CLASS_NAME_BYTES
}

private fun classDelta(name: String, first: Footprint, last: Footprint): HeapClassDelta = HeapClassDelta.newBuilder()
  .setName(name)
  .setDeltaBytes(last.bytes - first.bytes)
  .setDeltaInstances(last.instances - first.instances)
  .build()

/** Growing classes that retained objects report on, largest growth first. */
internal fun HeapDiagnosticsEvent.growingClasses(): List<String> =
  classesList.filter { it.deltaBytes > 0 }.take(MAX_CLASSES_KEPT_ALIVE).map { it.name }

/**
 * Names a class the way a heap dump does. The HotSpot histogram writes array descriptors such as
 * `[Ljava.lang.String;`, while a heap dump names the same class `java.lang.String[]`.
 */
internal fun heapDumpClassName(histogramName: String): String {
  if (!histogramName.startsWith("[")) return histogramName
  val dimensions = histogramName.takeWhile { it == '[' }.length
  val element = histogramName.drop(dimensions)
  val base = when (element) {
    "B" -> "byte"
    "C" -> "char"
    "D" -> "double"
    "F" -> "float"
    "I" -> "int"
    "J" -> "long"
    "S" -> "short"
    "Z" -> "boolean"
    else -> element.removePrefix("L").removeSuffix(";").replace('/', '.')
  }
  return base + "[]".repeat(dimensions)
}

internal fun HeapDiagnosticsEvent.Builder.withCaptureMetadata(start: HeapCaptureMetadata, end: HeapCaptureMetadata) = apply {
  baselineBuilder.setCapturedAt(start.at.toTimestamp()).setCaptureMs(start.captureMs)
  beforeStopBuilder.setCapturedAt(end.at.toTimestamp()).setCaptureMs(end.captureMs)
}

internal data class Footprint(val instances: Long, val bytes: Long) {
  operator fun plus(other: Footprint) = Footprint(Math.addExact(instances, other.instances), Math.addExact(bytes, other.bytes))
}

private val EMPTY = Footprint(0, 0)

internal class HeapHistogram {
  private val footprints = HashMap<String, Footprint>()
  val classes: Map<String, Footprint> get() = footprints
  var total: Footprint = EMPTY
    private set
  var hasUnattributedSamples: Boolean = false
    private set

  fun add(name: String?, instances: Long, bytes: Long) {
    require(instances >= 0 && bytes >= 0) { "Heap counts and sizes must be nonnegative" }
    if (instances == 0L && bytes == 0L) return
    val footprint = Footprint(instances, bytes)
    if (name == null) hasUnattributedSamples = true else footprints.merge(name, footprint, Footprint::plus)
    total += footprint
  }

  fun sample(): HeapSample = HeapSample.newBuilder().setTotalBytes(total.bytes).setTotalInstances(total.instances).build()
}

private fun parse(histogram: String): HeapHistogram {
  val result = HeapHistogram()
  var expected: Footprint? = null
  for (line in histogram.lineSequence()) {
    val match = row.matchEntire(line)
    if (match != null) {
      val (instances, bytes, className) = match.destructured
      // Hidden classes have a run-specific VM address after their class name.
      result.add(className.substringBefore("/0x"), instances.toLong(), bytes.toLong())
    } else {
      val (instances, bytes) = total.matchEntire(line)?.destructured ?: continue
      expected = Footprint(instances.toLong(), bytes.toLong())
    }
  }
  check(expected == result.total) { "Incomplete HotSpot class histogram" }
  return result
}
