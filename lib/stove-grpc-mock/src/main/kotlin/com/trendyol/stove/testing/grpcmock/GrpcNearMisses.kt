package com.trendyol.stove.testing.grpcmock

import com.google.protobuf.Message
import com.trendyol.stove.scoping.TestScopedJournal
import io.grpc.Metadata
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * A journaled request together with the reasons each candidate stub rejected it,
 * captured at request time so diagnostics survive stub removal.
 */
internal data class JournaledRequest(
  val request: ReceivedRequest,
  val nearMisses: List<String> = emptyList(),
  val stream: StreamPayloads? = null
) {
  fun messages(ends: Map<StreamPayloads, Int>?): List<ByteArray> =
    stream?.snapshot(request.stubKey.fullMethodName, ends?.get(stream)) ?: listOf(request.requestBytes)
}

internal fun TestScopedJournal<JournaledRequest>.closeStreamWindow(testId: String): Map<StreamPayloads, Int> {
  endTest(testId)
  return entriesWithinTest(testId).mapNotNull { it.stream }.associateWith { it.position() }
}

/** Retain bounded verification evidence independently of transport flow control. */
internal class StreamPayloads {
  private val lock = ReentrantLock()
  private val messages = mutableListOf<ByteArray>()
  private var remaining = MAX_BYTES

  fun record(bytes: ByteArray): Unit = lock.withLock {
    if (messages.size >= MAX_MESSAGES || bytes.size > remaining) {
      remaining = -1
      return@withLock
    }
    remaining -= bytes.size
    messages += bytes
  }

  // Messages are append-only. A closed test needs just the prefix length, including overflow.
  private val count: Int get() = if (remaining < 0) -1 else messages.size

  fun position(): Int = lock.withLock { count }

  fun snapshot(method: String, end: Int? = null): List<ByteArray> = lock.withLock {
    val limit = end ?: count
    if (limit < 0) throw AssertionError("Cannot verify $method: stream exceeded 1024 messages or 4 MiB of captured requests")
    messages.take(limit)
  }

  private companion object {
    const val MAX_MESSAGES = 1024
    const val MAX_BYTES = 4 * 1024 * 1024
  }
}

/** Explains why each candidate stub rejected an unmatched request. */
internal fun List<RegisteredStub>.diagnoseRejections(
  requestBytes: ByteArray,
  metadata: Metadata
): List<String> {
  if (isEmpty()) return listOf("no stubs registered for this method")
  return map { registered ->
    val definition = registered.definition
    val requestEvaluation = definition.requestMatcher.evaluate(requestBytes)
    val requestOk = requestEvaluation.matched
    val metadataOk = definition.metadataMatcher.matches(metadata)
    val reason = when {
      !requestOk && !metadataOk ->
        "request matcher rejected (${requestEvaluation.rejection}) " +
          "and metadata matcher rejected (${definition.metadataMatcher.describe()})"

      !requestOk -> "request matcher rejected: ${requestEvaluation.rejection}"

      !metadataOk -> "metadata matcher rejected: ${definition.metadataMatcher.describe()}"

      else -> "matches now, but was consumed or overridden when the request arrived"
    }
    "${registered.typeName} stub: $reason"
  }
}

private fun MetadataMatcher.describe(): String = when (this) {
  is MetadataMatcher.Any -> "matches any metadata"
  is MetadataMatcher.HasHeader -> "requires header '$key'"
  is MetadataMatcher.BearerToken -> "requires a specific Bearer token"
  is MetadataMatcher.RequiresAuth -> "requires an authorization header"
  is MetadataMatcher.Custom -> "custom metadata matcher returned false"
  is MetadataMatcher.All -> matchers.joinToString(" and ") { it.describe() }
}
