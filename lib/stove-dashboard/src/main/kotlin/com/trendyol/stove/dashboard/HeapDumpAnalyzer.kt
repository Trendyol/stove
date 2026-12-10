package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.HeapDiagnosticsEvent
import com.trendyol.stove.dashboard.api.HeapRetainedClass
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

  // References to follow toward a GC root before giving up on finding a retained object on the path.
  private const val MAX_SEARCH_HOPS = 128

  // Keeps the walk inside the worker's time and memory budget for classes with very many instances.
  private const val MAX_EXAMINED_INSTANCES = 100_000
  private const val MAX_CACHED_PATH_OBJECTS = 250_000
  private val control = Regex("\\p{Cc}")

  @JvmStatic
  fun main(args: Array<String>) {
    val paths = args.drop(1).map { Path.of(it) }.iterator()
    when (args.first()) {
      "retain" -> {
        val heap = HeapFactory.createHeap(paths.next().toFile())
        val output = paths.next()
        val growing = if (paths.hasNext()) Files.readAllLines(paths.next()) else emptyList()
        writeRetention(heap, output, growing)
      }

      HeapEndpointFormat.HPROF.name -> {
        val baseline = HeapFactory.createHeap(paths.next().toFile()).histogram()
        val beforeStop = HeapFactory.createHeap(paths.next().toFile())
        val report = compareHeap(baseline, beforeStop.histogram()).build()
        writeComparison(report, paths.next())
        if (paths.hasNext()) writeRetention(beforeStop, paths.next(), report.growingClasses())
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

  private fun writeRetention(heap: Heap, output: Path, growing: List<String>) {
    val started = TimeSource.Monotonic.markNow()
    val retained = heap.getBiggestObjectsByRetainedSize(MAX_OBJECTS).filterNotNull()
    val retainedClasses = retainedClasses(heap, retained, growing)
    val objects = retained.indices.map { index ->
      describe(heap, retained[index]).toBuilder().addAllRetainedClasses(retainedClasses[index]).build()
    }
    val result = HeapRetention.newBuilder()
      .addAllObjects(objects)
      .setAnalysisMs(started.elapsedNow().inWholeMilliseconds)
      .build()
    Files.newOutputStream(output).use(result::writeTo)
  }

  /**
   * The growing classes that each retained object keeps alive. A retained object is on every path
   * from a GC root to the instances it dominates, so it is found by following the references
   * from an instance toward its nearest GC root.
   */
  private fun retainedClasses(
    heap: Heap,
    retained: List<Instance>,
    growing: List<String>
  ): List<List<HeapRetainedClass>> {
    if (growing.isEmpty()) return retained.map { emptyList() }
    val paths = PathsToRoots(retained)
    val totals = retained.map { HashMap<String, LongArray>() }
    val complete = growing.filter { name -> countInstances(heap, name, paths, totals) }
    return totals.map { classes ->
      classes.entries
        .sortedByDescending { it.value[1] }
        .take(MAX_OBJECTS)
        .map { (name, total) -> retainedClass(name, total, complete = name in complete) }
    }
  }

  /** Counts the instances of one growing class that each retained object keeps alive. Returns false when the class has more. */
  private fun countInstances(
    heap: Heap,
    name: String,
    paths: PathsToRoots,
    totals: List<HashMap<String, LongArray>>
  ): Boolean {
    // Report the histogram's spelling so the class can be matched to its reported growth.
    val instances = heap.getJavaClassByName(heapDumpClassName(name))?.instancesIterator ?: return true
    var examined = 0
    while (instances.hasNext()) {
      if (examined == MAX_EXAMINED_INSTANCES) return false
      val instance = instances.next()
      val dominator = paths.dominatorOf(instance)
      if (dominator >= 0) {
        val total = totals[dominator].getOrPut(name) { LongArray(2) }
        total[0]++
        total[1] += instance.size
      }
      examined++
    }
    return true
  }

  private fun retainedClass(name: String, total: LongArray, complete: Boolean): HeapRetainedClass =
    HeapRetainedClass.newBuilder()
      .setClassName(label(name))
      .setBytes(total[1])
      .setInstances(total[0])
      .setPartial(!complete)
      .build()

  /** Finds the retained objects on the paths from instances to their GC roots. */
  private class PathsToRoots(retained: List<Instance>) {
    private val positions = retained.withIndex().associate { (index, instance) -> instance.instanceId to index }

    // Instances of one class share most of their path, so each object on a path is resolved once.
    private val resolved = HashMap<Long, Int>()

    /** The position of the retained object on the path from the instance to its GC root, or -1 when none is on it. */
    fun dominatorOf(instance: Instance): Int {
      val path = ArrayList<Long>()
      var current: Instance? = instance
      while (current != null && path.size < MAX_SEARCH_HOPS) {
        val cached = resolved[current.instanceId]
        if (cached != null) return remember(path, cached)
        val position = positions[current.instanceId]
        if (position != null) return remember(path, position)
        path += current.instanceId
        current = current.nearestGCRootPointer
      }
      return remember(path, -1)
    }

    private fun remember(path: List<Long>, dominator: Int): Int {
      if (resolved.size < MAX_CACHED_PATH_OBJECTS) path.forEach { resolved[it] = dominator }
      return dominator
    }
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
