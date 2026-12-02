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
    for (event in eventQueue) {
      if (!scope.isActive || disabled.get()) break
      val sequence = sequenceByRun.getOrDefault(event.runId, 0L) + 1
      val identifiedEvent = event.toBuilder()
        .setEventId(UUID.randomUUID().toString())
        .setSequence(sequence)
        .build()
      // A rejected event never reaches the inbox, so it must not leave a sequence gap.
      if (sendUntilAcknowledged(identifiedEvent)) sequenceByRun[event.runId] = sequence
      drainProgress.trySend(Unit)
    }
  }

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
    private const val RETRY_BASE_DELAY_MS = 100L
  }
}
