package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent
import com.trendyol.stove.dashboard.api.HeapRetainedObject
import com.trendyol.stove.dashboard.api.HeapRetainingReference
import com.trendyol.stove.dashboard.api.HeapRetention
import org.graalvm.visualvm.lib.jfluid.heap.Heap
import org.graalvm.visualvm.lib.jfluid.heap.HeapFactory
import org.graalvm.visualvm.lib.jfluid.heap.Instance
import org.graalvm.visualvm.lib.jfluid.heap.ObjectFieldValue
import java.nio.file.Files
import java.nio.file.Path
import kotlin.time.TimeSource

internal object HeapDumpAnalyzer {
  private const val MAX_OBJECTS = 5
  private const val MAX_HOPS = 8
  private const val MAX_LABEL_CHARS = 160
  private val control = Regex("\\p{Cc}")

  @JvmStatic
  fun main(args: Array<String>) {
    val paths = args.drop(1).map { Path.of(it) }.iterator()
    when (args.first()) {
      "retain" -> writeRetention(HeapFactory.createHeap(paths.next().toFile()), paths.next())

      HeapEndpointFormat.HPROF.name -> {
        val baseline = HeapFactory.createHeap(paths.next().toFile()).histogram()
        val beforeStop = HeapFactory.createHeap(paths.next().toFile())
        val report = compareHeap(baseline, beforeStop.histogram()).build()
        writeComparison(report, paths.next())
        if (paths.hasNext()) writeRetention(beforeStop, paths.next())
      }

      HeapEndpointFormat.GO_PPROF.name -> {
        val baseline = goHeapHistogram(paths.next())
        val beforeStop = goHeapHistogram(paths.next())
        val report = compareHeap(baseline, beforeStop).build()
        writeComparison(report, paths.next())
      }

      else -> error("Unsupported heap analysis command")
    }
  }

  private fun writeComparison(report: HeapDiagnosticsEvent, output: Path) {
    val staging = output.resolveSibling("comparison.tmp")
    Files.newOutputStream(staging).use(report::writeTo)
    // Preserve a complete comparison if retention analysis gets interrupted.
    Files.move(staging, output)
  }

  private fun Heap.histogram(): HeapHistogram {
    val classes = allClasses
    check(classes.isNotEmpty()) { "No classes in HPROF snapshot" }
    val histogram = HeapHistogram()
    for (cls in classes) {
      histogram.add(cls.name.substringBefore("/0x"), cls.instancesCount.toLong(), cls.allInstancesSize)
    }
    return histogram
  }

  private fun writeRetention(heap: Heap, output: Path) {
    val started = TimeSource.Monotonic.markNow()
    val objects = heap.getBiggestObjectsByRetainedSize(MAX_OBJECTS).filterNotNull().map { describe(heap, it) }
    val result = HeapRetention.newBuilder()
      .addAllObjects(objects)
      .setAnalysisMs(started.elapsedNow().inWholeMilliseconds)
      .build()
    Files.newOutputStream(output).use(result::writeTo)
  }

  private fun describe(heap: Heap, instance: Instance): HeapRetainedObject {
    val result = HeapRetainedObject.newBuilder().setClassName(label(className(heap, instance)))
      .setShallowBytes(instance.size).setRetainedBytes(instance.retainedSize)
    var current = instance
    while (!current.isGCRoot && result.pathToRootCount < MAX_HOPS) {
      val parent = current.nearestGCRootPointer ?: break
      result.addPathToRoot(reference(heap, parent, current.instanceId))
      current = parent
    }
    heap.getGCRoots(current).firstOrNull()?.let { result.rootKind = label(it.kind) }
    return result.build()
  }

  private fun reference(heap: Heap, owner: Instance, targetId: Long): HeapRetainingReference {
    val staticOwner = heap.getJavaClassByID(owner.instanceId)
    val result = HeapRetainingReference.newBuilder().setClassName(label(staticOwner?.name ?: owner.javaClass.name))
    // shortcut: show the array class without scanning its elements, add indexes if a diagnosis needs them.
    val values = staticOwner?.staticFieldValues ?: owner.fieldValues
    val name = values.firstNotNullOfOrNull { (it as? ObjectFieldValue)?.referenceName(targetId) }
    if (name != null) result.fieldName = label(name)
    return result.build()
  }

  private fun ObjectFieldValue.referenceName(targetId: Long): String? {
    val referenceField = field
    val name = referenceField.name ?: return null
    // VisualVM excludes weak, soft, final and phantom referents from these paths.
    if (name == "referent" && referenceField.declaringClass.name == "java.lang.ref.Reference") return null
    return name.takeIf { instance?.instanceId == targetId }
  }

  private fun className(heap: Heap, instance: Instance): String =
    heap.getJavaClassByID(instance.instanceId)?.let { "java.lang.Class<${it.name}>" } ?: instance.javaClass.name

  private fun label(value: String): String {
    val prefix = value.take(MAX_LABEL_CHARS).replace(control, "?")
    if (value.length <= MAX_LABEL_CHARS) return prefix
    val trimmed = if (prefix.last().isHighSurrogate()) prefix.dropLast(1) else prefix
    return "$trimmed…"
  }
}
