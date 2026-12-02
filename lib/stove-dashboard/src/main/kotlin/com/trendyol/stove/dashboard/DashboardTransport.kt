@file:Suppress("TooGenericExceptionCaught")

package com.trendyol.stove.dashboard

import com.trendyol.stove.dashboard.api.DashboardEvent
import com.trendyol.stove.dashboard.api.DashboardEventServiceGrpcKt.DashboardEventServiceCoroutineStub
import com.trendyol.stove.dashboard.api.EventAck
import io.grpc.ManagedChannel
import io.grpc.ManagedChannelBuilder
import io.grpc.Status
import io.grpc.StatusException
import io.ktor.client.HttpClient
import io.ktor.client.engine.cio.CIO
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.request.accept
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsBytes
import io.ktor.http.ContentType
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentType
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.asFlow
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.URI
import java.util.concurrent.TimeUnit

internal abstract class DashboardTransport(val name: String) {
  var batchSize: Int = 1
    private set

  protected fun EventAck.outcomeFor(last: DashboardEvent, batch: Boolean, advertisedSize: Int): SendOutcome {
    val matchesLast = eventId == last.eventId && sequence == last.sequence
    if (!accepted || (batch && !matchesLast)) {
      return SendOutcome.Failed(IllegalStateException("Dashboard server did not commit event ${last.eventId}"))
    }
    batchSize = advertisedSize.coerceIn(1, MAX_BATCH_EVENTS)
    return SendOutcome.Accepted
  }

  abstract suspend fun sendBatch(events: List<DashboardEvent>): Boolean

  suspend fun send(event: DashboardEvent): SendOutcome = sendAttempt { sendSingle(event) }

  protected abstract suspend fun sendSingle(event: DashboardEvent): SendOutcome

  abstract fun close()
}

internal sealed interface SendOutcome {
  data object Accepted : SendOutcome

  data class Rejected(val reason: String) : SendOutcome

  data class Failed(val cause: Exception) : SendOutcome
}

private const val MAX_BATCH_EVENTS = 1024

private inline fun sendAttempt(request: () -> SendOutcome): SendOutcome = try {
  request()
} catch (cancelled: CancellationException) {
  throw cancelled
} catch (error: Exception) {
  SendOutcome.Failed(error)
}

// A timeout can hide a committed batch. Retry the same IDs in one round trip.
private inline fun retryAmbiguousBatch(submit: () -> SendOutcome): Boolean = when (sendAttempt(submit)) {
  SendOutcome.Accepted -> true
  is SendOutcome.Rejected -> false
  is SendOutcome.Failed -> sendAttempt(submit) == SendOutcome.Accepted
}

internal fun DashboardIngestion.createTransport(): DashboardTransport = when (this) {
  is DashboardIngestion.Grpc -> GrpcDashboardTransport(host, port)
  is DashboardIngestion.Http -> HttpDashboardTransport(eventsUri)
}

private class GrpcDashboardTransport(
  host: String,
  port: Int
) : DashboardTransport("gRPC") {
  private val channel: ManagedChannel = ManagedChannelBuilder
    .forAddress(host, port)
    .usePlaintext()
    .build()
  private val stub = DashboardEventServiceCoroutineStub(channel)

  override suspend fun sendSingle(event: DashboardEvent): SendOutcome = submit(event) { sendEvent(event) }

  override suspend fun sendBatch(events: List<DashboardEvent>): Boolean = retryAmbiguousBatch {
    submit(events.last(), batch = true) { sendEventBatch(events.asFlow()) }
  }

  private suspend fun submit(
    last: DashboardEvent,
    batch: Boolean = false,
    request: suspend DashboardEventServiceCoroutineStub.() -> EventAck
  ): SendOutcome = try {
    val ack = stub
      .withDeadlineAfter(REQUEST_TIMEOUT_SECONDS, TimeUnit.SECONDS)
      .request()
    ack.outcomeFor(last, batch, ack.maxBatchEvents)
  } catch (error: StatusException) {
    if (error.status.code == Status.Code.INVALID_ARGUMENT || (batch && error.status.code == Status.Code.UNIMPLEMENTED)) {
      SendOutcome.Rejected(error.status.description ?: "invalid event")
    } else {
      SendOutcome.Failed(error)
    }
  }

  override fun close() {
    channel.shutdown()
    try {
      channel.awaitTermination(SHUTDOWN_TIMEOUT_SECONDS, TimeUnit.SECONDS)
    } catch (_: InterruptedException) {
      Thread.currentThread().interrupt()
    }
    if (!channel.isTerminated) channel.shutdownNow()
  }

  private companion object {
    private const val REQUEST_TIMEOUT_SECONDS = 10L
    private const val SHUTDOWN_TIMEOUT_SECONDS = 5L
  }
}

private class HttpDashboardTransport(private val eventsUri: URI) : DashboardTransport("HTTP") {
  private val eventLimitMiB = System.getenv("STOVE_HTTP_EVENT_LIMIT_MIB")?.let {
    requireNotNull(it.toIntOrNull()?.takeIf { limit -> limit in 1..2047 }) {
      "STOVE_HTTP_EVENT_LIMIT_MIB must be between 1 and 2047"
    }
  } ?: DEFAULT_EVENT_LIMIT_MIB
  private val eventLimitBytes = eventLimitMiB * 1024 * 1024

  private val client = HttpClient(CIO) {
    expectSuccess = false
    install(HttpTimeout) {
      connectTimeoutMillis = CONNECT_TIMEOUT_MS
      requestTimeoutMillis = REQUEST_TIMEOUT_MS
    }
  }

  override suspend fun sendBatch(events: List<DashboardEvent>): Boolean {
    val bytes = ByteArrayOutputStream()
    events.forEach { it.writeDelimitedTo(bytes) }
    val body = bytes.toByteArray()
    return retryAmbiguousBatch { post(body, events.last(), batch = true) }
  }

  override suspend fun sendSingle(event: DashboardEvent): SendOutcome = if (event.serializedSize > eventLimitBytes) {
    SendOutcome.Rejected("event exceeds the configured $eventLimitMiB MiB HTTP limit")
  } else {
    post(event.toByteArray(), event)
  }

  private suspend fun post(bytes: ByteArray, last: DashboardEvent, batch: Boolean = false): SendOutcome {
    val response = client.post(if (batch) "$eventsUri/batch" else eventsUri.toString()) {
      contentType(PROTOBUF_CONTENT_TYPE)
      accept(PROTOBUF_CONTENT_TYPE)
      setBody(bytes)
    }
    val responseBody = response.bodyAsBytes()
    return when (response.status) {
      HttpStatusCode.OK -> EventAck.parseFrom(responseBody)
        .outcomeFor(last, batch, response.headers["stove-event-batch-size"]?.toIntOrNull() ?: 1)

      HttpStatusCode.BadRequest -> SendOutcome.Rejected(String(responseBody, Charsets.UTF_8))

      HttpStatusCode.PayloadTooLarge -> SendOutcome.Rejected("HTTP 413: event exceeds the request size limit")

      else -> SendOutcome.Failed(IOException("Dashboard server responded with HTTP ${response.status.value}"))
    }
  }

  override fun close() = client.close()

  private companion object {
    private const val DEFAULT_EVENT_LIMIT_MIB = 64
    private val PROTOBUF_CONTENT_TYPE = ContentType.parse("application/x-protobuf")
    private const val CONNECT_TIMEOUT_MS = 5_000L
    private const val REQUEST_TIMEOUT_MS = 10_000L
  }
}
