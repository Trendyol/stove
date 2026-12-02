package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.DashboardEvent
import com.trendyol.stove.system.Stove.Companion.DEFAULT_GRACEFUL_TERMINATION_WAIT
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.slf4j.LoggerFactory
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

private const val DEFAULT_MAX_FAILURES = 5
private const val MAX_BACKOFF_DOUBLINGS = 5

/**
 * Queues dashboard events and sends them using the selected [ingestion] transport.
 *
 * Events are buffered in a coroutine channel and drained by a background coroutine.
 * On connection failure, retries with auto-disable after [maxFailures] consecutive failures.
 *
 * Thread-safe: [tryEmit] can be called from any thread.
 */
class DashboardEmitter(
  ingestion: DashboardIngestion = DashboardIngestion.Grpc(),
  private val maxFailures: Int = DEFAULT_MAX_FAILURES
) {
  init {
    require(maxFailures > 0) { "maxFailures must be greater than zero: $maxFailures" }
  }

  private val transport = ingestion.createTransport()
  private val logger = LoggerFactory.getLogger(DashboardEmitter::class.java)
  private val eventQueue = Channel<DashboardEvent>(Channel.UNLIMITED)
  private val scope = CoroutineScope(Dispatchers.IO + SupervisorJob())
  private val disabled = AtomicBoolean(false)
  private val closed = AtomicBoolean(false)
  private var rejectionLogged = false
  private val emitLock = ReentrantLock()
  private val drainProgress = Channel<Unit>(Channel.CONFLATED)
  private val drainJob: Job = scope.launch { drainLoop() }.also {
    it.invokeOnCompletion { drainProgress.close() }
  }

  /** Non-blocking emit. Drops the event only if the emitter is disabled or closed. */
  fun tryEmit(event: DashboardEvent): Unit = emitLock.withLock {
    if (disabled.get() || closed.get()) return@withLock
    val result = eventQueue.trySend(event)
    if (result.isFailure && !disabled.get()) {
      logger.debug("Dropping dashboard event because emitter queue is closed")
    }
  }

  /** Closes the transport after draining, or after Stove's default wait without progress. */
  fun close() = close(DEFAULT_GRACEFUL_TERMINATION_WAIT)

  internal fun close(inactivityTimeout: Duration) {
    emitLock.withLock {
      if (!closed.compareAndSet(false, true)) return
      eventQueue.close()
    }
    val drained = runBlocking { awaitDrain(inactivityTimeout) }
    if (!drained) logger.warn("Dashboard flush made no progress for $inactivityTimeout; some queued observations were not delivered")
    scope.cancel()
    eventQueue.cancel()
    transport.close()
  }

  private suspend fun awaitDrain(inactivityTimeout: Duration): Boolean {
    while (true) {
      val progress = withTimeoutOrNull(inactivityTimeout) { drainProgress.receiveCatching() }
        ?: return false
      if (progress.isClosed) return true
    }
  }

  private suspend fun drainLoop() {
    val sequenceByRun = mutableMapOf<String, Long>()
    var pending: DashboardEvent? = null
    while (scope.isActive && !disabled.get()) {
      val first = pending ?: eventQueue.receiveCatching().getOrNull() ?: break
      val sequence = sequenceByRun.getOrDefault(first.runId, 0L) + 1
      val batch = mutableListOf(first.identified(sequence))
      pending = fillFromBacklog(batch)
      sequenceByRun[first.runId] = deliver(batch)
    }
  }

  /** Returns the first queued event that belongs in the following request. */
  private fun fillFromBacklog(batch: MutableList<DashboardEvent>): DashboardEvent? {
    if (transport.batchSize == 1) return null
    val first = batch.first()
    var bytes = first.framedSize
    while (batch.size < transport.batchSize && bytes < MAX_BATCH_BYTES) {
      val next = eventQueue.tryReceive().getOrNull() ?: break
      if (next.runId != first.runId) return next
      val identified = next.identified(batch.last().sequence + 1)
      bytes += identified.framedSize
      if (bytes > MAX_BATCH_BYTES) return next
      batch += identified
    }
    return null
  }

  private suspend fun deliver(batch: List<DashboardEvent>): Long {
    if (batch.size > 1 && transport.sendBatch(batch)) {
      drainProgress.trySend(Unit)
      return batch.last().sequence
    }
    // A failed batch may have a committed prefix. Replay its IDs; only a rejected
    // event releases its sequence number for the next event.
    var sequence = batch.first().sequence - 1
    for (event in batch) {
      if (disabled.get() || !scope.isActive) break
      val next = if (event.sequence == sequence + 1) event else event.toBuilder().setSequence(sequence + 1).build()
      if (sendUntilAcknowledged(next)) sequence++
      drainProgress.trySend(Unit)
    }
    return sequence
  }

  private val DashboardEvent.framedSize: Long get() = serializedSize.toLong() + FRAME_BYTES

  private fun DashboardEvent.identified(sequence: Long): DashboardEvent = toBuilder()
    .setEventId(UUID.randomUUID().toString())
    .setSequence(sequence)
    .build()

  private suspend fun sendUntilAcknowledged(event: DashboardEvent): Boolean {
    for (attempt in 1..maxFailures) {
      if (!scope.isActive) return false
      when (val outcome = transport.send(event)) {
        SendOutcome.Accepted -> return true

        is SendOutcome.Rejected -> {
          handleRejection(outcome.reason)
          return false
        }

        is SendOutcome.Failed -> handleFailure(outcome.cause, attempt)
      }
      if (attempt < maxFailures) delay((RETRY_BASE_DELAY_MS shl (attempt.coerceAtMost(MAX_BACKOFF_DOUBLINGS) - 1)).milliseconds)
    }
    return false
  }

  private fun handleRejection(reason: String) {
    if (rejectionLogged) return
    rejectionLogged = true
    logger.warn("Dashboard server rejected an event: $reason. Such events are dropped; tests continue normally.")
  }

  private fun handleFailure(error: Exception, consecutiveFailures: Int) {
    if (consecutiveFailures == 1) {
      logger.warn(
        "Dashboard server ${transport.name} error: ${error.message}. " +
          "Events will be dropped after $maxFailures consecutive failures."
      )
    }
    if (consecutiveFailures >= maxFailures) {
      disabled.set(true)
      eventQueue.cancel()
      logger.info(
        "Dashboard emitter disabled after $consecutiveFailures consecutive failures. Tests will continue normally."
      )
    }
  }

  private companion object {
    private const val MAX_BATCH_BYTES = 1024 * 1024
    private const val FRAME_BYTES = 5 // gRPC frame header; also bounds an HTTP protobuf length prefix.
    private const val RETRY_BASE_DELAY_MS = 100L
  }
}
