package com.trendyol.stove.dashboard

import com.google.protobuf.CodedInputStream
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Location
import com.trendyol.stove.dashboard.internal.pprof.ProfileProto.Profile
import java.io.InputStream
import java.nio.file.Files
import java.nio.file.Path
import java.util.zip.GZIPInputStream

private const val MAX_INFLATED_BYTES = 32 * 1024 * 1024

internal fun goHeapHistogram(path: Path): HeapHistogram = Files.newInputStream(path).use { goHeapHistogram(it) }

internal fun goHeapHistogram(file: InputStream, maxInflatedBytes: Int = MAX_INFLATED_BYTES): HeapHistogram =
  GZIPInputStream(file).use { gzip ->
    val input = CodedInputStream.newInstance(gzip).apply { setSizeLimit(maxInflatedBytes) }
    val profile = Profile.parseFrom(input)
    // Protobuf also reports EOF at its size limit, even if the gzip stream has more fields.
    require(input.isAtEnd && gzip.read() == -1) { "Incomplete or oversized Go heap profile" }
    require(profile.durationNanos == 0L && profile.stringTableList.firstOrNull() == "") {
      "Expected a Go pprof heap snapshot"
    }
    profile.inUseHistogram()
  }

private fun Profile.inUseHistogram(): HeapHistogram {
  val types = sampleTypeList.map { profileString(it.type) to profileString(it.unit) }
  val space = metricIndex(types, "inuse_space", "bytes")
  val objects = metricIndex(types, "inuse_objects", "count")
  val functions = functionList.associate { it.id to profileString(it.name).ifBlank { profileString(it.systemName) } }
  require(functions.size == functionCount && 0L !in functions) { "Duplicate or zero pprof function ID" }
  val sites = locationList.associate { it.id to allocationSite(it, functions) }
  require(sites.size == locationCount && 0L !in sites) { "Duplicate or zero pprof location ID" }

  val histogram = HeapHistogram()
  for (sample in sampleList) {
    require(sample.valueCount == types.size) { "Invalid pprof sample dimensions" }
    val site = sample.locationIdList.firstOrNull()?.let(sites::getValue)
    histogram.add(site, sample.getValue(objects), sample.getValue(space))
  }
  return histogram
}

private fun Profile.profileString(index: Long): String {
  require(index in 0 until stringTableCount.toLong()) { "Invalid pprof string reference" }
  return getStringTable(index.toInt())
}

private fun metricIndex(types: List<Pair<String, String>>, name: String, unit: String): Int {
  val metric = name to unit
  require(types.count { it == metric } == 1) { "Missing or duplicate pprof metric: $name" }
  return types.indexOf(metric)
}

private fun allocationSite(location: Location, functions: Map<Long, String>): String? {
  val line = location.lineList.firstOrNull() ?: return null
  val name = functions.getValue(line.functionId).ifBlank { return null }
  return if (line.line > 0) "$name:${line.line}" else name
}
